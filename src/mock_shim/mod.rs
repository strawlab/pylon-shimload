//! An in-process shim for testing the Rust wrappers without pylon.
//! Only the C functions below know about the registry. Tests use the public API.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use crate::ffi::{Camera, DeviceInfo, GrabResult};
use crate::shim_api::{ErrorOut, ShimApi, Status};

mod concurrency;
mod memory;
#[cfg(feature = "stream")]
mod stream;
mod tests;

#[derive(Default)]
enum Image {
    #[default]
    Normal,
    Failed,
    Empty,
    Null,
    Oversized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Camera,
    DeviceInfo,
    GrabResult,
    #[cfg(feature = "stream")]
    WaitObject,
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
    image: Option<Image>,
    camera: concurrency::Acquisition,
    #[cfg(feature = "stream")]
    signal: Option<Arc<stream::Signal>>,
}

#[derive(Default)]
struct State {
    initialized: bool,
    objects: Vec<Object>,
    events: Vec<Event>,
    violations: Vec<String>,
    fail_next: Option<Event>,
    allocations: Vec<memory::Allocation>,
    list: memory::List,
    property: memory::Property,
    next_image: Image,
    pause_retrieval: Option<concurrency::Pause>,
    pause_property: Option<concurrency::Pause>,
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
            image: None,
            camera: Default::default(),
            #[cfg(feature = "stream")]
            signal: None,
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
            #[cfg(feature = "stream")]
            {
                object.signal = None;
                object.camera.feed = None;
            }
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
    if !s.allocations.is_empty() {
        s.violations
            .push("terminated with outstanding allocations".into());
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

unsafe extern "C" fn grab_result_grab_succeeded(
    result: *const GrabResult,
    out: *mut i32,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(result, Kind::GrabResult) else {
        return 1;
    };
    let Some(image) = &object.image else { return 1 };
    // SAFETY: the caller provided a writable result.
    unsafe { out.write(i32::from(!matches!(image, Image::Failed))) };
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
    // The normal image lives as long as the result. The malformed cases
    // must be rejected before Rust constructs a slice.
    let (ptr, size) = match object.image {
        None | Some(Image::Failed) => return 1,
        Some(Image::Normal) => (object.storage.as_ptr(), object.storage.len()),
        Some(Image::Empty) => (std::ptr::null(), 0),
        Some(Image::Null) => (std::ptr::null(), 1),
        Some(Image::Oversized) => (object.storage.as_ptr(), isize::MAX as usize + 1),
    };
    unsafe {
        out.write(ptr);
        len.write(size);
    }
    0
}

fn api() -> ShimApi {
    ShimApi {
        free_string: memory::free_string,
        free_strings: memory::free_strings,
        free_device_list: memory::free_device_list,
        enumerate_devices: memory::enumerate_devices,
        device_info_get_property_names: memory::device_info_get_property_names,
        device_info_get_property_value: memory::device_info_get_property_value,
        runtime_initialize: initialize,
        runtime_terminate: terminate,
        create_first_device,
        create_device,
        camera_get_device_info,
        camera_destroy,
        device_info_destroy,
        grab_result_new,
        grab_result_destroy,
        grab_result_grab_succeeded,
        camera_start_grabbing: concurrency::start,
        camera_stop_grabbing: concurrency::stop,
        camera_is_grabbing: concurrency::is_grabbing,
        camera_retrieve_result: concurrency::retrieve,
        float_node_set_value: concurrency::set_exposure,
        float_node_get_value: concurrency::exposure,
        grab_result_buffer,
        #[cfg(feature = "stream")]
        camera_get_wait_object: stream::get,
        #[cfg(feature = "stream")]
        wait_object_destroy: stream::destroy,
        #[cfg(all(feature = "stream", unix))]
        wait_object_dup_fd: Some(stream::dup_fd),
        #[cfg(all(feature = "stream", windows))]
        wait_object_wait: stream::wait,
        ..ShimApi::mock()
    }
}
