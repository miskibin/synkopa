//! The editor window: [`ui`] is the page, this file puts it in the host's window through
//! `IPlugView`, with [`window`] as the native child window.
//!
//! The page never talks to the host itself. It queues its edits in [`Link`], and the host's UI
//! thread passes them on ([`Link::flush`]): at once on Windows and macOS, where the window runs on
//! that thread; from a timer of the host's `IRunLoop` on Linux, where it has a thread of its own.

mod stone;
mod text;
pub mod ui;
mod window;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait};
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper};

use crate::dsp::{N, PARAMS};
use ui::Edit;

/// What the controller and its window share.
pub struct Link {
    /// Normalized values by id, as the controller has them.
    values: [AtomicU64; N],
    /// Counts changes, so the window knows when to redraw.
    version: AtomicU32,
    edits: Mutex<Vec<Edit>>,
    /// The host's side of the edits. Host UI thread only.
    handler: Mutex<Option<Handler>>,
    /// The processor's meter, once the host has connected the two.
    meter: Mutex<Weak<Meter>>,
}

/// The loudest sample the processor made since the window last looked (f32 bits).
#[derive(Default)]
pub struct Meter(AtomicU32);
impl Meter {
    /// Audio thread. Positive floats order like their bits.
    pub fn hear(&self, peak: f32) {
        self.0.fetch_max(peak.abs().to_bits(), Ordering::Relaxed);
    }

    fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }
}

/// The meters of this module's processors by the address of their `IConnectionPoint`. A host
/// that connects processor and controller directly hands the controller that address; one that
/// puts a proxy between them leaves the stone unlit, and nothing else.
static METERS: Mutex<Vec<(usize, Weak<Meter>)>> = Mutex::new(vec![]);

pub fn announce(at: usize, meter: &Arc<Meter>) {
    let mut meters = lock(&METERS);
    meters.retain(|(a, m)| *a != at && m.strong_count() > 0);
    meters.push((at, Arc::downgrade(meter)));
}

struct Handler(ComPtr<IComponentHandler>);
// SAFETY: VST3 calls `setComponentHandler`, and `flush` calls the handler, on the host's UI thread
// only; the mutex merely holds the pointer.
unsafe impl Send for Handler {}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub fn new(values: [f64; N]) -> Arc<Self> {
        Arc::new(Self {
            values: values.map(|v| AtomicU64::new(v.to_bits())),
            version: AtomicU32::new(0),
            edits: Mutex::new(vec![]),
            handler: Mutex::new(None),
            meter: Mutex::new(Weak::new()),
        })
    }

    pub fn get(&self, id: u32) -> Option<f64> {
        self.values.get(id as usize).map(|v| f64::from_bits(v.load(Ordering::Acquire)))
    }

    pub fn all(&self) -> [f64; N] {
        std::array::from_fn(|i| f64::from_bits(self.values[i].load(Ordering::Acquire)))
    }

    pub fn set(&self, id: u32, v: f64) -> bool {
        let Some(slot) = self.values.get(id as usize) else { return false };
        slot.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Release);
        self.version.fetch_add(1, Ordering::AcqRel);
        true
    }

    pub fn version(&self) -> u32 {
        self.version.load(Ordering::Acquire)
    }

    /// # Safety
    /// `handler` is null or a live `IComponentHandler`; host UI thread.
    pub unsafe fn set_handler(&self, handler: *mut IComponentHandler) {
        *lock(&self.handler) = ComRef::from_raw(handler).map(|h| Handler(h.to_com_ptr()));
    }

    /// The host connected the processor behind this `IConnectionPoint` address (0: none).
    pub fn listen(&self, at: usize) {
        let meter = lock(&METERS).iter().find(|(a, _)| *a == at).map(|(_, m)| m.clone());
        *lock(&self.meter) = meter.unwrap_or_default();
    }

    pub fn peak(&self) -> f32 {
        lock(&self.meter).upgrade().map_or(0.0, |m| m.take())
    }

    /// The page changed these: they show at once and wait for [`flush`](Self::flush).
    fn edit(&self, edits: Vec<Edit>) {
        for e in &edits {
            if let Edit::Set(id, v) = *e {
                self.set(id, v);
            }
        }
        lock(&self.edits).extend(edits);
    }

    /// Passes the queued edits to the host, in order. Host UI thread.
    pub fn flush(&self) {
        let edits = std::mem::take(&mut *lock(&self.edits));
        if edits.is_empty() {
            return;
        }
        // not under the lock: the host may call back into the controller
        let Some(handler) = lock(&self.handler).as_ref().map(|h| h.0.clone()) else { return };
        for e in edits {
            // SAFETY: a live handler on the host's UI thread.
            unsafe {
                match e {
                    Edit::Begin(id) => handler.beginEdit(id),
                    Edit::Set(id, v) => handler.performEdit(id, v),
                    Edit::End(id) => handler.endEdit(id),
                };
            }
        }
    }
}

/// The timer that flushes the edits on Linux.
#[cfg(target_os = "linux")]
struct Flusher(Arc<Link>);
#[cfg(target_os = "linux")]
impl Class for Flusher {
    type Interfaces = (Linux::ITimerHandler,);
}
#[cfg(target_os = "linux")]
impl Linux::ITimerHandlerTrait for Flusher {
    unsafe fn onTimer(&self) {
        self.0.flush();
    }
}

#[cfg(windows)]
const PLATFORM: FIDString = kPlatformTypeHWND;
#[cfg(target_os = "macos")]
const PLATFORM: FIDString = kPlatformTypeNSView;
#[cfg(not(any(windows, target_os = "macos")))]
const PLATFORM: FIDString = kPlatformTypeX11EmbedWindowID;

/// The host's handle on the editor. UI thread only, as VST3 has it.
pub struct View {
    link: Arc<Link>,
    window: RefCell<Option<window::Window>>,
    frame: RefCell<Option<ComPtr<IPlugFrame>>>,
    #[cfg(target_os = "linux")]
    timer: RefCell<Option<(ComPtr<Linux::IRunLoop>, ComPtr<Linux::ITimerHandler>)>>,
    scale: Cell<f32>,
}

impl Class for View {
    type Interfaces = (IPlugView, IPlugViewContentScaleSupport);
}

impl View {
    /// An addRef'ed view for `createView`.
    pub fn create(link: &Arc<Link>) -> *mut IPlugView {
        let view = Self {
            link: Arc::clone(link),
            window: RefCell::new(None),
            frame: RefCell::new(None),
            #[cfg(target_os = "linux")]
            timer: RefCell::new(None),
            scale: Cell::new(1.0),
        };
        ComWrapper::new(view).to_com_ptr::<IPlugView>().map_or(std::ptr::null_mut(), ComPtr::into_raw)
    }

    /// The window's size as the host counts it: pixels, or points on macOS.
    fn size(&self) -> (i32, i32) {
        ((ui::WIDTH * self.scale.get()).round() as i32, (ui::HEIGHT * self.scale.get()).round() as i32)
    }

    /// Edits reach the host from its own loop. `false`: it lends none.
    #[cfg(target_os = "linux")]
    unsafe fn start_timer(&self) -> bool {
        let Some(run_loop) = self.frame.borrow().as_ref().and_then(|f| f.cast::<Linux::IRunLoop>()) else { return false };
        let Some(timer) = ComWrapper::new(Flusher(Arc::clone(&self.link))).to_com_ptr::<Linux::ITimerHandler>() else { return false };
        use Linux::IRunLoopTrait;
        if run_loop.registerTimer(timer.as_ptr(), 16) != kResultOk {
            return false;
        }
        *self.timer.borrow_mut() = Some((run_loop, timer));
        true
    }

    fn close(&self) {
        // the window first: it lets go of a held knob on its way out
        drop(self.window.borrow_mut().take());
        #[cfg(target_os = "linux")]
        if let Some((run_loop, timer)) = self.timer.borrow_mut().take() {
            use Linux::IRunLoopTrait;
            // SAFETY: both were kept alive by this pair.
            unsafe { run_loop.unregisterTimer(timer.as_ptr()) };
        }
        self.link.flush();
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.close();
    }
}

impl IPlugViewTrait for View {
    unsafe fn isPlatformTypeSupported(&self, r#type: FIDString) -> tresult {
        if !r#type.is_null() && std::ffi::CStr::from_ptr(r#type) == std::ffi::CStr::from_ptr(PLATFORM) {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn attached(&self, parent: *mut c_void, r#type: FIDString) -> tresult {
        if parent.is_null() || self.isPlatformTypeSupported(r#type) != kResultTrue || self.window.borrow().is_some() {
            return kInvalidArgument;
        }
        #[cfg(target_os = "linux")]
        let direct = !self.start_timer();
        #[cfg(not(target_os = "linux"))]
        let direct = true;
        match window::Window::open(parent, Arc::clone(&self.link), self.scale.get(), direct) {
            Some(window) => {
                *self.window.borrow_mut() = Some(window);
                kResultOk
            }
            None => {
                self.close();
                kResultFalse
            }
        }
    }

    unsafe fn removed(&self) -> tresult {
        self.close();
        kResultOk
    }

    unsafe fn onWheel(&self, _distance: f32) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyDown(&self, _key: char16, _key_code: int16, _modifiers: int16) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyUp(&self, _key: char16, _key_code: int16, _modifiers: int16) -> tresult {
        kResultFalse
    }

    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        let Some(size) = size.as_mut() else { return kInvalidArgument };
        let (w, h) = self.size();
        *size = ViewRect { left: 0, top: 0, right: w, bottom: h };
        kResultOk
    }

    unsafe fn onSize(&self, _new_size: *mut ViewRect) -> tresult {
        kResultOk
    }

    unsafe fn onFocus(&self, _state: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setFrame(&self, frame: *mut IPlugFrame) -> tresult {
        *self.frame.borrow_mut() = ComRef::from_raw(frame).map(|f| f.to_com_ptr());
        kResultOk
    }

    unsafe fn canResize(&self) -> tresult {
        kResultFalse
    }

    unsafe fn checkSizeConstraint(&self, rect: *mut ViewRect) -> tresult {
        let Some(rect) = rect.as_mut() else { return kInvalidArgument };
        let (w, h) = self.size();
        (rect.right, rect.bottom) = (rect.left + w, rect.top + h);
        kResultTrue
    }
}

impl IPlugViewContentScaleSupportTrait for View {
    unsafe fn setContentScaleFactor(&self, factor: f32) -> tresult {
        // points on macOS: the window reads the Retina scale itself
        if cfg!(target_os = "macos") || !(0.5..=4.0).contains(&factor) {
            return kResultFalse;
        }
        if (factor - self.scale.replace(factor)).abs() > f32::EPSILON {
            if let Some(window) = &*self.window.borrow() {
                window.rescale(factor);
                let frame = self.frame.borrow().clone();
                let view = self as *const Self;
                if let Some(frame) = frame {
                    let (w, h) = (*view).size();
                    let mut rect = ViewRect { left: 0, top: 0, right: w, bottom: h };
                    frame.resizeView(std::ptr::null_mut(), &mut rect);
                }
            }
        }
        kResultTrue
    }
}

/// The parameters' defaults, or a preset's values, as the plugin starts.
pub fn first_values() -> [f64; N] {
    crate::dsp::PRESETS.first().map_or_else(|| std::array::from_fn(|i| PARAMS[i].def), |p| p.values())
}
