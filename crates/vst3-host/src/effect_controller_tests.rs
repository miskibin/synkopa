//! [`attach_controller`] against in-process stand-ins for the two plugin shapes.

#![allow(non_snake_case)] // the VST3 interface methods

use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::rc::Rc;

use vst3::Steinberg::Vst::{
    BusDirection, BusInfo, IComponentHandler, IComponentTrait, IEditController, IEditControllerTrait, IoMode, MediaType, ParamID,
    ParameterInfo, RoutingInfo, String128, TChar,
};
use vst3::Steinberg::{
    kNoInterface, kNotImplemented, kResultOk, FIDString, FUnknown, IBStream, IPlugView, IPluginBaseTrait, IPluginFactory,
    IPluginFactoryTrait, PClassInfo, PFactoryInfo, TBool, TUID,
};
use vst3::{uid, Class, ComWrapper};

use super::{attach_controller, AttachedController, ClassId, IComponent};

const COMPONENT_CID: TUID = uid(0x11111111, 0x22222222, 0x33333333, 0x44444444);
const CONTROLLER_CID: TUID = uid(0x55555555, 0x66666666, 0x77777777, 0x88888888);

/// A component; `params` is `Some` when it is also its own controller (DPF's shape).
struct Component {
    params: Option<i32>,
}

impl Class for Component {
    type Interfaces = (IComponent, IEditController);
}

impl IPluginBaseTrait for Component {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> i32 {
        kResultOk
    }
    unsafe fn terminate(&self) -> i32 {
        kResultOk
    }
}

impl IComponentTrait for Component {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> i32 {
        // Both shapes name a separate class, as DPF does even when it will not create it.
        *class_id = CONTROLLER_CID;
        kResultOk
    }
    unsafe fn setIoMode(&self, _mode: IoMode) -> i32 {
        kResultOk
    }
    unsafe fn getBusCount(&self, _media_type: MediaType, _dir: BusDirection) -> i32 {
        0
    }
    unsafe fn getBusInfo(&self, _media_type: MediaType, _dir: BusDirection, _index: i32, _bus: *mut BusInfo) -> i32 {
        kNotImplemented
    }
    unsafe fn getRoutingInfo(&self, _in_info: *mut RoutingInfo, _out_info: *mut RoutingInfo) -> i32 {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _media_type: MediaType, _dir: BusDirection, _index: i32, _state: TBool) -> i32 {
        kResultOk
    }
    unsafe fn setActive(&self, _state: TBool) -> i32 {
        kResultOk
    }
    unsafe fn setState(&self, _state: *mut IBStream) -> i32 {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> i32 {
        kResultOk
    }
}

/// The parameter count tells the tests which object answered.
struct Controller {
    params: i32,
}

impl Class for Controller {
    type Interfaces = (IEditController,);
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> i32 {
        kResultOk
    }
    unsafe fn terminate(&self) -> i32 {
        kResultOk
    }
}

macro_rules! edit_controller {
    ($ty:ty, $count:expr) => {
        impl IEditControllerTrait for $ty {
            unsafe fn setComponentState(&self, _state: *mut IBStream) -> i32 {
                kResultOk
            }
            unsafe fn setState(&self, _state: *mut IBStream) -> i32 {
                kResultOk
            }
            unsafe fn getState(&self, _state: *mut IBStream) -> i32 {
                kResultOk
            }
            unsafe fn getParameterCount(&self) -> i32 {
                #[allow(clippy::redundant_closure_call)]
                ($count)(self)
            }
            unsafe fn getParameterInfo(&self, _index: i32, _info: *mut ParameterInfo) -> i32 {
                kNotImplemented
            }
            unsafe fn getParamStringByValue(&self, _id: u32, _value: f64, _string: *mut String128) -> i32 {
                kNotImplemented
            }
            unsafe fn getParamValueByString(&self, _id: u32, _string: *mut TChar, _value: *mut f64) -> i32 {
                kNotImplemented
            }
            unsafe fn normalizedParamToPlain(&self, _id: u32, value: f64) -> f64 {
                value
            }
            unsafe fn plainParamToNormalized(&self, _id: u32, plain: f64) -> f64 {
                plain
            }
            unsafe fn getParamNormalized(&self, _id: ParamID) -> f64 {
                0.0
            }
            unsafe fn setParamNormalized(&self, _id: ParamID, _value: f64) -> i32 {
                kResultOk
            }
            unsafe fn setComponentHandler(&self, _handler: *mut IComponentHandler) -> i32 {
                kResultOk
            }
            unsafe fn createView(&self, _name: *const c_char) -> *mut IPlugView {
                std::ptr::null_mut()
            }
        }
    };
}

edit_controller!(Component, |c: &Component| c.params.unwrap_or(0));
edit_controller!(Controller, |c: &Controller| c.params);

/// Creates the separate controller only when `creates_controller`; counts the attempts.
struct Factory {
    creates_controller: bool,
    attempts: Rc<Cell<u32>>,
}

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, _info: *mut PFactoryInfo) -> i32 {
        kNotImplemented
    }
    unsafe fn countClasses(&self) -> i32 {
        0
    }
    unsafe fn getClassInfo(&self, _index: i32, _info: *mut PClassInfo) -> i32 {
        kNotImplemented
    }
    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> i32 {
        self.attempts.set(self.attempts.get() + 1);
        if !self.creates_controller || *(cid as *const TUID) != CONTROLLER_CID {
            return kNoInterface;
        }
        let instance = ComWrapper::new(Controller { params: 7 }).to_com_ptr::<FUnknown>().expect("FUnknown");
        let ptr = instance.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
    }
}

fn factory(creates_controller: bool) -> (vst3::ComPtr<IPluginFactory>, Rc<Cell<u32>>) {
    let attempts = Rc::new(Cell::new(0));
    let factory = ComWrapper::new(Factory { creates_controller, attempts: Rc::clone(&attempts) }).to_com_ptr::<IPluginFactory>().unwrap();
    (factory, attempts)
}

fn component(params: Option<i32>) -> vst3::ComPtr<IComponent> {
    let wrapper = ComWrapper::new(Component { params });
    wrapper.to_com_ptr::<IComponent>().unwrap()
}

/// A component that hides `IEditController`, i.e. one with a genuinely separate controller.
fn plain_component() -> vst3::ComPtr<IComponent> {
    struct Plain(Component);
    impl Class for Plain {
        type Interfaces = (IComponent,);
    }
    impl IPluginBaseTrait for Plain {
        unsafe fn initialize(&self, context: *mut FUnknown) -> i32 {
            self.0.initialize(context)
        }
        unsafe fn terminate(&self) -> i32 {
            self.0.terminate()
        }
    }
    impl IComponentTrait for Plain {
        unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> i32 {
            self.0.getControllerClassId(class_id)
        }
        unsafe fn setIoMode(&self, mode: IoMode) -> i32 {
            self.0.setIoMode(mode)
        }
        unsafe fn getBusCount(&self, media_type: MediaType, dir: BusDirection) -> i32 {
            self.0.getBusCount(media_type, dir)
        }
        unsafe fn getBusInfo(&self, media_type: MediaType, dir: BusDirection, index: i32, bus: *mut BusInfo) -> i32 {
            self.0.getBusInfo(media_type, dir, index, bus)
        }
        unsafe fn getRoutingInfo(&self, in_info: *mut RoutingInfo, out_info: *mut RoutingInfo) -> i32 {
            self.0.getRoutingInfo(in_info, out_info)
        }
        unsafe fn activateBus(&self, media_type: MediaType, dir: BusDirection, index: i32, state: TBool) -> i32 {
            self.0.activateBus(media_type, dir, index, state)
        }
        unsafe fn setActive(&self, state: TBool) -> i32 {
            self.0.setActive(state)
        }
        unsafe fn setState(&self, state: *mut IBStream) -> i32 {
            IComponentTrait::setState(&self.0, state)
        }
        unsafe fn getState(&self, state: *mut IBStream) -> i32 {
            IComponentTrait::getState(&self.0, state)
        }
    }
    ComWrapper::new(Plain(Component { params: None })).to_com_ptr::<IComponent>().unwrap()
}

fn cid() -> ClassId {
    ClassId::from_tuid(&COMPONENT_CID)
}

#[test]
fn a_component_that_is_its_own_controller_is_used_even_when_it_names_another_class() {
    // NULL JSFX (DPF): the component answers IEditController and names a controller class
    // its factory refuses. It used to get no parameters and no editor (issue #631).
    let (factory, attempts) = factory(false);
    let component = component(Some(3));
    match unsafe { attach_controller(&component, &factory, std::ptr::null_mut(), cid()) } {
        AttachedController::Single(controller) => assert_eq!(unsafe { controller.getParameterCount() }, 3),
        _ => panic!("the component's own controller must be used"),
    }
    assert_eq!(attempts.get(), 0, "the factory is not asked for a controller the component already is");
}

#[test]
fn a_separate_controller_class_is_created_and_initialised() {
    let (factory, attempts) = factory(true);
    match unsafe { attach_controller(&plain_component(), &factory, std::ptr::null_mut(), cid()) } {
        AttachedController::Separate { controller, initialized } => {
            assert!(initialized);
            assert_eq!(unsafe { controller.getParameterCount() }, 7);
        }
        _ => panic!("the separate controller must be created"),
    }
    assert_eq!(attempts.get(), 1);
}

#[test]
fn no_controller_at_all_is_reported_rather_than_guessed() {
    let (factory, _) = factory(false);
    assert!(matches!(unsafe { attach_controller(&plain_component(), &factory, std::ptr::null_mut(), cid()) }, AttachedController::None));
}
