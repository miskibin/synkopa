//! A test-only VST3 effect shaped like plugins Synkopa's host must cope with (issue #631).
//!
//! **DPF's shape.** DPF (the framework the NULL JSFX collection is built on), in its default
//! build with direct access, makes the component its own edit controller: the component
//! answers `queryInterface(IEditController)`, yet `getControllerClassId` names a second class
//! that the factory lists as "Component Controller Class" and then refuses to create. This
//! fixture does exactly that. A host that asks the factory first gets no parameters.
//!
//! **A shell's factory.** Like Waves' WaveShell, the factory lists its plugins only once the
//! host has called `IPluginFactory3::setHostContext` (JUCE notes shells re-enumerate their
//! classes then). Before that, `countClasses` is 0.
//!
//! **A module that dies while the process exits.** With `WAVE_VST3_FIXTURE_CRASH_AT_EXIT=1` in
//! the environment, `GetPluginFactory` plants code that aborts during process teardown, after
//! every VST3 call has returned: a fiber-local-storage callback on Windows (it runs inside
//! `ExitProcess`, as a DLL's `DLL_PROCESS_DETACH` does), `atexit` elsewhere. This is how
//! Waves' WaveShell VST3 and JS_Inflator behave in a scan worker.
//!
//! The effect: stereo in, stereo out, one "Gain" parameter (normalised value = gain, default
//! 1). Never shipped; `crates/vst3-host/tests/fixture_shapes.rs` builds and loads it.

#![allow(non_snake_case)] // the VST3 interface methods
#![allow(clippy::unnecessary_cast)] // enum constants are c_int on Windows, c_uint elsewhere
#![allow(clippy::missing_safety_doc)]

use std::ffi::{c_char, c_void};
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{uid, Class, ComRef, ComWrapper};

const NAME: &str = "Fixture DPF Gain";
const COMPONENT_CID: TUID = uid(0x46495854, 0x44504647, 0x41494E00, 0x00000001);
/// Named by the component, listed by the factory, never created: DPF's single-component build.
const CONTROLLER_CID: TUID = uid(0x46495854, 0x44504647, 0x41494E00, 0x00000002);
const GAIN: ParamID = 0;

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let n = src.len().min(dst.len().saturating_sub(1));
    for (d, s) in dst.iter_mut().zip(src.bytes().take(n)) {
        *d = s as c_char;
    }
    if let Some(end) = dst.get_mut(n) {
        *end = 0;
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    let room = dst.len().saturating_sub(1);
    for (d, s) in dst.iter_mut().zip(src.encode_utf16()).take(room) {
        *d = s as TChar;
        n += 1;
    }
    if let Some(end) = dst.get_mut(n) {
        *end = 0;
    }
}

struct Component {
    gain: AtomicU64,
}

impl Component {
    fn gain(&self) -> f64 {
        f64::from_bits(self.gain.load(Ordering::Acquire))
    }
    fn set_gain(&self, value: f64) {
        self.gain.store(value.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    }
}

impl Class for Component {
    type Interfaces = (IComponent, IAudioProcessor, IEditController);
}

impl IPluginBaseTrait for Component {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for Component {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> tresult {
        let Some(class_id) = class_id.as_mut() else { return kInvalidArgument };
        *class_id = CONTROLLER_CID;
        kResultOk
    }
    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, media_type: MediaType, _dir: BusDirection) -> i32 {
        i32::from(media_type as MediaTypes == MediaTypes_::kAudio)
    }
    unsafe fn getBusInfo(&self, media_type: MediaType, dir: BusDirection, index: i32, bus: *mut BusInfo) -> tresult {
        let Some(bus) = bus.as_mut() else { return kInvalidArgument };
        if index != 0 || media_type as MediaTypes != MediaTypes_::kAudio {
            return kInvalidArgument;
        }
        bus.mediaType = media_type;
        bus.direction = dir;
        bus.channelCount = 2;
        copy_wstring(if dir as BusDirections == BusDirections_::kInput { "Input" } else { "Output" }, &mut bus.name);
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _in_info: *mut RoutingInfo, _out_info: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _media_type: MediaType, _dir: BusDirection, _index: i32, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        let Some(stream) = ComRef::from_raw(state) else { return kInvalidArgument };
        let mut bytes = [0u8; 8];
        let mut read = 0;
        if stream.read(bytes.as_mut_ptr().cast(), 8, &mut read) != kResultOk || read != 8 {
            return kResultFalse;
        }
        self.set_gain(f64::from_le_bytes(bytes));
        kResultOk
    }
    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(stream) = ComRef::from_raw(state) else { return kInvalidArgument };
        let bytes = self.gain().to_le_bytes();
        let mut written = 0;
        if stream.write(bytes.as_ptr() as *mut c_void, 8, &mut written) == kResultOk && written == 8 {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

impl IAudioProcessorTrait for Component {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        num_ins: i32,
        outputs: *mut SpeakerArrangement,
        num_outs: i32,
    ) -> tresult {
        let stereo = |arr: *mut SpeakerArrangement| !arr.is_null() && *arr == SpeakerArr::kStereo;
        if num_ins == 1 && num_outs == 1 && stereo(inputs) && stereo(outputs) {
            kResultTrue
        } else {
            kResultFalse
        }
    }
    unsafe fn getBusArrangement(&self, _dir: BusDirection, index: i32, arr: *mut SpeakerArrangement) -> tresult {
        match arr.as_mut() {
            Some(arr) if index == 0 => {
                *arr = SpeakerArr::kStereo;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 {
            kResultOk
        } else {
            kNotImplemented
        }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        0
    }
    unsafe fn setupProcessing(&self, _setup: *mut ProcessSetup) -> tresult {
        kResultOk
    }
    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let Some(data) = data.as_ref() else { return kInvalidArgument };
        if let Some(changes) = ComRef::from_raw(data.inputParameterChanges) {
            for q in 0..changes.getParameterCount() {
                let Some(queue) = ComRef::from_raw(changes.getParameterData(q)) else { continue };
                let points = queue.getPointCount();
                let (mut offset, mut value) = (0, 0.0);
                if queue.getParameterId() == GAIN && points > 0 && queue.getPoint(points - 1, &mut offset, &mut value) == kResultOk {
                    self.set_gain(value);
                }
            }
        }
        if data.numInputs < 1 || data.numOutputs < 1 || data.inputs.is_null() || data.outputs.is_null() {
            return kResultOk;
        }
        let (input, output) = (&*data.inputs, &*data.outputs);
        let frames = data.numSamples.max(0) as usize;
        let gain = self.gain() as f32;
        let channels = input.numChannels.min(output.numChannels).max(0) as usize;
        let ins = slice::from_raw_parts(input.__field0.channelBuffers32, channels);
        let outs = slice::from_raw_parts(output.__field0.channelBuffers32, channels);
        for (&from, &to) in ins.iter().zip(outs) {
            let from = slice::from_raw_parts(from, frames);
            let to = slice::from_raw_parts_mut(to, frames);
            for (o, i) in to.iter_mut().zip(from) {
                *o = i * gain;
            }
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

impl IEditControllerTrait for Component {
    unsafe fn setComponentState(&self, _state: *mut IBStream) -> tresult {
        // One object: the component's state is already the controller's.
        kResultOk
    }
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        1
    }
    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        let Some(info) = info.as_mut() else { return kInvalidArgument };
        if index != 0 {
            return kInvalidArgument;
        }
        info.id = GAIN;
        copy_wstring("Gain", &mut info.title);
        copy_wstring("Gain", &mut info.shortTitle);
        copy_wstring("", &mut info.units);
        info.stepCount = 0;
        info.defaultNormalizedValue = 1.0;
        info.unitId = 0;
        info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;
        kResultOk
    }
    unsafe fn getParamStringByValue(&self, _id: ParamID, value: f64, string: *mut String128) -> tresult {
        let Some(string) = string.as_mut() else { return kInvalidArgument };
        copy_wstring(&format!("{value:.2}"), string);
        kResultOk
    }
    unsafe fn getParamValueByString(&self, _id: ParamID, _string: *mut TChar, _value: *mut f64) -> tresult {
        kNotImplemented
    }
    unsafe fn normalizedParamToPlain(&self, _id: ParamID, value: f64) -> f64 {
        value
    }
    unsafe fn plainParamToNormalized(&self, _id: ParamID, plain: f64) -> f64 {
        plain
    }
    unsafe fn getParamNormalized(&self, id: ParamID) -> f64 {
        if id == GAIN {
            self.gain()
        } else {
            0.0
        }
    }
    unsafe fn setParamNormalized(&self, id: ParamID, value: f64) -> tresult {
        if id != GAIN {
            return kInvalidArgument;
        }
        self.set_gain(value);
        kResultOk
    }
    unsafe fn setComponentHandler(&self, _handler: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, _name: *const c_char) -> *mut IPlugView {
        std::ptr::null_mut()
    }
}

struct Factory {
    /// `setHostContext` has been called with a host: the classes exist.
    hosted: AtomicBool,
}

impl Class for Factory {
    type Interfaces = (IPluginFactory3,);
}

impl Factory {
    fn class(index: i32) -> Option<(TUID, &'static str)> {
        match index {
            0 => Some((COMPONENT_CID, "Audio Module Class")),
            1 => Some((CONTROLLER_CID, "Component Controller Class")),
            _ => None,
        }
    }
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let Some(info) = info.as_mut() else { return kInvalidArgument };
        copy_cstring("Synkopa Fixtures", &mut info.vendor);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        if self.hosted.load(Ordering::Acquire) {
            2
        } else {
            0
        }
    }
    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let (Some((cid, category)), Some(info)) = (Self::class(index), info.as_mut()) else { return kInvalidArgument };
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(category, &mut info.category);
        copy_cstring(NAME, &mut info.name);
        kResultOk
    }
    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> tresult {
        if cid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        // Like DPF: only the component; the controller class it names is refused.
        if *(cid as *const TUID) != COMPONENT_CID {
            return kNoInterface;
        }
        let Some(instance) = ComWrapper::new(Component { gain: AtomicU64::new(1.0f64.to_bits()) }).to_com_ptr::<FUnknown>() else {
            return kNoInterface;
        };
        let ptr = instance.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        let (Some((cid, category)), Some(info)) = (Self::class(index), info.as_mut()) else { return kInvalidArgument };
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(category, &mut info.category);
        copy_cstring(NAME, &mut info.name);
        copy_cstring(if index == 0 { "Fx" } else { "" }, &mut info.subCategories);
        copy_cstring("Synkopa Fixtures", &mut info.vendor);
        copy_cstring("1.0.0", &mut info.version);
        copy_cstring("VST 3.7", &mut info.sdkVersion);
        kResultOk
    }
}

impl IPluginFactory3Trait for Factory {
    unsafe fn getClassInfoUnicode(&self, index: i32, info: *mut PClassInfoW) -> tresult {
        let (Some((cid, category)), Some(info)) = (Self::class(index), info.as_mut()) else { return kInvalidArgument };
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(category, &mut info.category);
        copy_wstring(NAME, &mut info.name);
        copy_cstring(if index == 0 { "Fx" } else { "" }, &mut info.subCategories);
        copy_wstring("Synkopa Fixtures", &mut info.vendor);
        copy_wstring("1.0.0", &mut info.version);
        copy_wstring("VST 3.7", &mut info.sdkVersion);
        kResultOk
    }
    unsafe fn setHostContext(&self, context: *mut FUnknown) -> tresult {
        self.hosted.store(!context.is_null(), Ordering::Release);
        kResultOk
    }
}

/// Abort while the process exits, after the scan has been answered.
fn crash_at_exit() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn FlsAlloc(callback: extern "system" fn(*mut c_void)) -> u32;
            fn FlsSetValue(index: u32, value: *mut c_void) -> i32;
        }
        extern "system" fn boom(_: *mut c_void) {
            std::process::abort();
        }
        // SAFETY: a valid callback; the value is an opaque non-null token.
        unsafe {
            let index = FlsAlloc(boom);
            if index != u32::MAX {
                FlsSetValue(index, std::ptr::NonNull::<u8>::dangling().as_ptr().cast());
            }
        }
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn atexit(callback: extern "C" fn()) -> i32;
        }
        extern "C" fn boom() {
            std::process::abort();
        }
        // SAFETY: a valid `extern "C"` function with no arguments.
        unsafe {
            atexit(boom);
        }
    }
}

#[no_mangle]
pub extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    if std::env::var_os("WAVE_VST3_FIXTURE_CRASH_AT_EXIT").is_some_and(|v| v == "1") {
        crash_at_exit();
    }
    ComWrapper::new(Factory { hosted: AtomicBool::new(false) })
        .to_com_ptr::<IPluginFactory>()
        .map_or(std::ptr::null_mut(), |factory| factory.into_raw())
}

#[cfg(windows)]
#[no_mangle]
extern "system" fn InitDll() -> bool {
    true
}

#[cfg(windows)]
#[no_mangle]
extern "system" fn ExitDll() -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleEntry(_library_handle: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleExit() -> bool {
    true
}
