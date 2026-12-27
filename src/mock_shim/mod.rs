//! An in-process shim for testing the Rust wrappers without pylon.
//! Only the C functions below know about the registry. Tests use the public API.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use crate::ffi::{Camera, DeviceInfo, GrabResult};
use crate::shim_api::{ErrorOut, ShimApi, Status};

mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Camera,
    DeviceInfo,
    GrabResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Initialize,
    Create(Kind),
    Destroy(Kind),
    Terminate,
}

// Each opaque handle points at a distinct allocation. Keep even the dead
// objects until teardown so an address cannot be reused during a test.
struct Object {
    storage: Arc<[u8; 4]>,
    kind: Kind,
    live: bool,
    has_image: bool,
}

#[derive(Default)]
struct State {
    initialized: bool,
    objects: Vec<Object>,
    events: Vec<Event>,
    violations: Vec<String>,
    fail_next: Option<Event>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// Record failures here and assert in Rust, never across an extern "C" boundary.
pub(crate) fn unexpected(name: &str) {
    state()
        .violations
        .push(format!("unexpected call to {name}"));
}

impl State {
    fn attempt(&mut self, event: Event) -> bool {
        self.events.push(event);
        if self.fail_next == Some(event) {
            self.fail_next = None;
            false
        } else {
            true
        }
    }

    fn create<T>(&mut self, kind: Kind) -> Option<*mut T> {
        if !self.initialized {
            self.violations
                .push(format!("created {kind:?} without runtime"));
            return None;
        }
        if !self.attempt(Event::Create(kind)) {
            return None;
        }
        let storage = Arc::new([1, 2, 3, 4]);
        let ptr = Arc::as_ptr(&storage).cast_mut().cast();
        self.objects.push(Object {
            storage,
            kind,
            live: true,
            has_image: false,
        });
        Some(ptr)
    }

    fn lookup<T>(&mut self, ptr: *const T, kind: Kind) -> Option<&mut Object> {
        if !self.initialized {
            self.violations
                .push(format!("used {kind:?} without runtime"));
            return None;
        }
        match self
            .objects
            .iter_mut()
            .find(|o| Arc::as_ptr(&o.storage).cast() == ptr)
        {
            Some(o) if o.live && o.kind == kind => Some(o),
            Some(o) => {
                self.violations
                    .push(format!("used {:?} (live={}) as {kind:?}", o.kind, o.live));
                None
            }
            None => {
                self.violations.push(format!("unknown {kind:?}"));
                None
            }
        }
    }

    fn destroy<T>(&mut self, ptr: *mut T, kind: Kind) {
        if let Some(object) = self.lookup(ptr, kind) {
            object.live = false;
            self.events.push(Event::Destroy(kind));
        }
    }
}

unsafe extern "C" fn initialize(_: ErrorOut) -> Status {
    let mut s = state();
    if s.initialized {
        s.violations.push("initialized twice".into());
        return 1;
    }
    if !s.attempt(Event::Initialize) {
        return 2; // PYLON_SHIM_OUT_OF_MEMORY, with no error string
    }
    s.initialized = true;
    0
}

unsafe extern "C" fn terminate() {
    let mut s = state();
    if !s.initialized {
        s.violations
            .push("terminated without initialization".into());
    }
    if s.objects.iter().any(|o| o.live) {
        s.violations.push("terminated with live objects".into());
    }
    s.initialized = false;
    s.events.push(Event::Terminate);
}

// As in the C header, the caller provides writable output pointers. On
// failure leave them untouched and report a status without an error string.
unsafe fn give<T>(s: &mut State, kind: Kind, out: *mut *mut T) -> Status {
    let Some(ptr) = s.create(kind) else { return 2 };
    unsafe { out.write(ptr) };
    0
}

unsafe extern "C" fn create_first_device(out: *mut *mut Camera, _: ErrorOut) -> Status {
    unsafe { give(&mut state(), Kind::Camera, out) }
}

unsafe extern "C" fn create_device(
    info: *const DeviceInfo,
    out: *mut *mut Camera,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    if s.lookup(info, Kind::DeviceInfo).is_none() {
        return 1;
    }
    unsafe { give(&mut s, Kind::Camera, out) }
}

unsafe extern "C" fn camera_get_device_info(
    camera: *const Camera,
    out: *mut *mut DeviceInfo,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    if s.lookup(camera, Kind::Camera).is_none() {
        return 1;
    }
    unsafe { give(&mut s, Kind::DeviceInfo, out) }
}

unsafe extern "C" fn grab_result_new(out: *mut *mut GrabResult, _: ErrorOut) -> Status {
    unsafe { give(&mut state(), Kind::GrabResult, out) }
}

unsafe extern "C" fn camera_destroy(camera: *mut Camera) {
    state().destroy(camera, Kind::Camera);
}

unsafe extern "C" fn device_info_destroy(info: *mut DeviceInfo) {
    state().destroy(info, Kind::DeviceInfo);
}

unsafe extern "C" fn grab_result_destroy(result: *mut GrabResult) {
    state().destroy(result, Kind::GrabResult);
}

unsafe extern "C" fn camera_start_grabbing(
    camera: *mut Camera,
    _: i64,
    _: i32,
    _: ErrorOut,
) -> Status {
    i32::from(state().lookup(camera, Kind::Camera).is_none())
}

unsafe extern "C" fn camera_retrieve_result(
    camera: *mut Camera,
    result: *mut GrabResult,
    _: u32,
    _: i32,
    out: *mut i32,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    if s.lookup(camera, Kind::Camera).is_none() {
        return 1;
    }
    let Some(object) = s.lookup(result, Kind::GrabResult) else {
        return 1;
    };
    object.has_image = true;
    unsafe { out.write(1) };
    0
}

unsafe extern "C" fn grab_result_buffer(
    result: *const GrabResult,
    out: *mut *const u8,
    len: *mut usize,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(result, Kind::GrabResult) else {
        return 1;
    };
    if !object.has_image {
        return 1;
    }
    // The immutable allocation stays alive for the lifetime of the result.
    unsafe {
        out.write(object.storage.as_ptr());
        len.write(object.storage.len());
    }
    0
}

fn api() -> ShimApi {
    ShimApi {
        runtime_initialize: initialize,
        runtime_terminate: terminate,
        create_first_device,
        create_device,
        camera_get_device_info,
        camera_destroy,
        device_info_destroy,
        grab_result_new,
        grab_result_destroy,
        camera_start_grabbing,
        camera_retrieve_result,
        grab_result_buffer,
        ..ShimApi::mock()
    }
}
