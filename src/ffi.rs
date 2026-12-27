//! Safe wrappers for the functions in the shim's API table.
//!
//! The table has many functions but few kinds of them. There is one wrapper
//! here for each kind, and the rest of the crate calls the shim only through
//! these. The exception is `runtime_impl`, which starts and stops pylon.
//!
//! To audit the calls into the shim, check that every wrapper here is right for
//! all functions of the type it accepts, by the rules that are described in
//! `libpylon-cabi/include/libpylon-cabi.h`. That the declarations in
//! [`crate::shim_api`] match the header is checked by a test.
//!
//! The shim gives out only objects that depend on no other object, so a
//! [`Handle`] can be dropped at any time. A node is not an object here but a
//! [`Node`], which is a name and a borrow of the owner of the node map.

use std::ffi::{CStr, c_char};
use std::marker::{PhantomData, PhantomPinned};
use std::ops::Deref;
use std::ptr::{NonNull, null, null_mut};
use std::sync::{Mutex, TryLockError};

use crate::error::ErrorKind;
use crate::shim_api::{ErrorOut, Status};
use crate::shim_loader::{shim, shim_or_err};
use crate::{GrabStrategy, PylonError, PylonResult, SfncVersion, TimeoutHandling};

/// A function of the shim with its name, which is used in errors.
/// Made by [`op!`].
pub(crate) struct Op<F> {
    pub(crate) name: &'static str,
    pub(crate) func: F,
}

/// Looks up a function in the shim's API table by name.
macro_rules! op {
    ($func:ident) => {
        $crate::ffi::Op {
            name: stringify!($func),
            func: $crate::shim_loader::shim().$func,
        }
    };
}
pub(crate) use op;

// =========================================================================
// Results
// =========================================================================

/// Calls the shim function `name`, which `f` does with the pointer it gets.
///
/// # Safety
///
/// `f` must pass the pointer on as the `error` argument, and return the status.
pub(crate) unsafe fn check(
    name: &'static str,
    f: impl FnOnce(ErrorOut) -> Status,
) -> PylonResult<()> {
    let mut message = null_mut();
    let status = f(&mut message);
    if status == 0 {
        return Ok(());
    }
    Err(PylonError::ShimCallFailed {
        op: name,
        kind: ErrorKind::from_status(status),
        err_str: match NonNull::new(message) {
            // SAFETY: a message is a string that is ours to free.
            Some(message) => unsafe { take_str(message) },
            None => "no message".to_string(),
        },
    })
}

/// As [`check`], for a function that writes a number.
///
/// # Safety
///
/// As for [`check`]. The first pointer must be passed on as the `out` argument.
unsafe fn read_number<V: Scalar>(
    name: &'static str,
    f: impl FnOnce(*mut V, ErrorOut) -> Status,
) -> PylonResult<V> {
    let mut out = V::default();
    // SAFETY: promised by the caller.
    unsafe { check(name, |error| f(&mut out, error)) }?;
    Ok(out)
}

/// As [`check`], for a function that gives a string.
///
/// # Safety
///
/// As for [`check`]. The first pointer must be passed on as the `out` argument.
unsafe fn read_string(
    name: &'static str,
    f: impl FnOnce(*mut *mut c_char, ErrorOut) -> Status,
) -> PylonResult<String> {
    let mut out = null_mut();
    // SAFETY: promised by the caller. On success, `out` is ours to free.
    unsafe {
        check(name, |error| f(&mut out, error))?;
        Ok(take_str(not_null(name, out)?))
    }
}

/// As [`check`], for a function that gives a list of strings.
///
/// # Safety
///
/// As for [`check`]. The first two pointers must be passed on as the `out` and
/// `out_len` arguments.
unsafe fn read_strings(
    name: &'static str,
    f: impl FnOnce(*mut *mut *mut c_char, *mut usize, ErrorOut) -> Status,
) -> PylonResult<Vec<String>> {
    let mut array = null_mut();
    let mut len = 0;
    // SAFETY: the array has len entries and each non-null entry is a C string.
    // The shim owns the elements and frees them together with the array.
    unsafe {
        check(name, |error| f(&mut array, &mut len, error))?;
        not_null(name, array)?;
        let strings = (0..len)
            .map(|i| {
                let ptr = not_null(name, *array.add(i))?;
                Ok(CStr::from_ptr(ptr.as_ptr()).to_string_lossy().into_owned())
            })
            .collect();
        // Even a malformed list must be freed before returning an error.
        (shim().free_strings)(array, len);
        strings
    }
}

/// As [`check`], for a function that gives an object.
///
/// # Safety
///
/// As for [`check`]. The first pointer must be passed on as the `out` argument.
unsafe fn read_object<T: Object>(
    name: &'static str,
    f: impl FnOnce(*mut *mut T, ErrorOut) -> Status,
) -> PylonResult<Handle<T>> {
    let mut out = null_mut();
    // SAFETY: promised by the caller. On success, `out` is ours to destroy.
    unsafe {
        check(name, |error| f(&mut out, error))?;
        Ok(Handle(not_null(name, out)?))
    }
}

/// Checks a pointer that the shim function `name` returned.
fn not_null<T>(name: &'static str, ptr: *mut T) -> PylonResult<NonNull<T>> {
    NonNull::new(ptr).ok_or_else(|| PylonError::InvalidShimOutput {
        op: name,
        detail: "the returned pointer was null".to_string(),
    })
}

/// Copies a string returned by the shim, and frees it.
///
/// # Safety
///
/// `ptr` must be a NUL-terminated string from the shim that was not freed yet.
unsafe fn take_str(ptr: NonNull<c_char>) -> String {
    // SAFETY: promised by the caller.
    unsafe {
        let s = CStr::from_ptr(ptr.as_ptr()).to_string_lossy().into_owned();
        (shim().free_string)(ptr.as_ptr());
        s
    }
}

/// A number that C can take as an argument and write as a result.
pub(crate) trait Scalar: Copy + Default {}
impl Scalar for i32 {}
impl Scalar for u32 {}
impl Scalar for i64 {}
impl Scalar for u64 {}
impl Scalar for usize {}
impl Scalar for f64 {}

// =========================================================================
// Objects
// =========================================================================

/// An object of the shim, which is only ever used behind a pointer.
///
/// A reference to one always comes from a [`Handle`]. The types are distinct, so
/// that the compiler refuses to pass an object to a function meant for another
/// kind.
pub(crate) trait Object: Sized {
    /// The function that destroys an object of this type.
    fn destroy() -> unsafe extern "C" fn(*mut Self);

    fn as_ptr(&self) -> *mut Self {
        std::ptr::from_ref(self).cast_mut()
    }

    /// Calls a function without arguments.
    fn call(&self, op: Op<unsafe extern "C" fn(*mut Self, ErrorOut) -> Status>) -> PylonResult<()> {
        // SAFETY: `self` is a valid object.
        unsafe { check(op.name, |error| (op.func)(self.as_ptr(), error)) }
    }

    /// Reads a number.
    fn get<V: Scalar>(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut V, ErrorOut) -> Status>,
    ) -> PylonResult<V> {
        // SAFETY: `self` is a valid object.
        unsafe { read_number(op.name, |out, error| (op.func)(self, out, error)) }
    }

    /// Reads a string.
    fn get_string(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut *mut c_char, ErrorOut) -> Status>,
    ) -> PylonResult<String> {
        // SAFETY: `self` is a valid object.
        unsafe { read_string(op.name, |out, error| (op.func)(self, out, error)) }
    }

    /// Gets a new object.
    fn get_object<U: Object>(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut *mut U, ErrorOut) -> Status>,
    ) -> PylonResult<Handle<U>> {
        // SAFETY: `self` is a valid object.
        unsafe { read_object(op.name, |out, error| (op.func)(self, out, error)) }
    }
}

/// Owns an object of the shim, and destroys it when dropped.
pub(crate) struct Handle<T: Object>(NonNull<T>);

impl<T: Object> Deref for Handle<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the object is valid until the handle is dropped.
        unsafe { self.0.as_ref() }
    }
}

impl<T: Object> Drop for Handle<T> {
    fn drop(&mut self) {
        // SAFETY: the handle owns the object, and nothing can borrow from the
        // handle any more.
        unsafe { T::destroy()(self.0.as_ptr()) }
    }
}

macro_rules! objects {
    ($($name:ident: $destroy:ident;)*) => {$(
        #[repr(C)]
        pub(crate) struct $name {
            _opaque: [u8; 0],
            // Not `Send`, `Sync` or `Unpin`, as nothing is known here about the
            // C++ object.
            _marker: PhantomData<(*mut u8, PhantomPinned)>,
        }

        impl Object for $name {
            fn destroy() -> unsafe extern "C" fn(*mut Self) {
                shim().$destroy
            }
        }
    )*};
}

objects! {
    Camera: camera_destroy;
    DeviceInfo: device_info_destroy;
    GrabResult: grab_result_destroy;
    WaitObject: wait_object_destroy;
}

// SAFETY: these objects are not tied to the thread that made them. pylon says of a
// grab result that it "can be used from any thread context". A camera has its own
// lock, and a device info and a wait object are values of their own. Handles are
// not `Sync`, so only one thread at a time uses an object through them.
unsafe impl Send for Handle<Camera> {}
unsafe impl Send for Handle<DeviceInfo> {}
unsafe impl Send for Handle<GrabResult> {}
unsafe impl Send for Handle<WaitObject> {}

/// Creates an object that does not come from another one.
pub(crate) fn create<T: Object>(
    op: Op<unsafe extern "C" fn(*mut *mut T, ErrorOut) -> Status>,
) -> PylonResult<Handle<T>> {
    // SAFETY: the function has no other arguments.
    unsafe { read_object(op.name, |out, error| (op.func)(out, error)) }
}

pub(crate) fn create_device_by_ip(ip: std::net::Ipv4Addr) -> PylonResult<Handle<Camera>> {
    let op = op!(create_device_by_ip);
    let ip = ip.to_string();
    // SAFETY: `ip` is valid for its length during the call. On success, the
    // object is ours to destroy.
    unsafe {
        read_object(op.name, |out, error| {
            (op.func)(ip.as_ptr().cast(), ip.len(), out, error)
        })
    }
}

// The numeric values belong to libpylon-cabi.h, independently of the order
// and representation of the public Rust enums.
impl GrabStrategy {
    fn shim_code(self) -> i32 {
        match self {
            Self::OneByOne => 0,
            Self::LatestImageOnly => 1,
            Self::LatestImages => 2,
            Self::UpcomingImage => 3,
        }
    }
}

impl SfncVersion {
    fn shim_code(self) -> i32 {
        match self {
            Self::Pre2_0 => 0,
            Self::V2_0 => 1,
        }
    }
}

impl TimeoutHandling {
    fn fail_on_timeout(self) -> i32 {
        match self {
            Self::Return => 0,
            Self::ThrowException => 1,
        }
    }
}

pub(crate) fn name_by_pixel_type(
    pixel_type: u32,
    sfnc_version: SfncVersion,
) -> PylonResult<String> {
    let shim = shim_or_err()?;
    // SAFETY: the function takes no other pointers.
    unsafe {
        read_string("get_name_by_pixel_type", |out, error| {
            (shim.get_name_by_pixel_type)(pixel_type, sfnc_version.shim_code(), out, error)
        })
    }
}

pub(crate) fn enumerate_devices() -> PylonResult<Vec<Handle<DeviceInfo>>> {
    let op = op!(enumerate_devices);
    let mut list = null_mut();
    let mut len = 0;
    // SAFETY: on success, `list` has `len` objects that are ours to destroy, and
    // is itself ours to free.
    unsafe {
        check(op.name, |error| (op.func)(&mut list, &mut len, error))?;
        not_null(op.name, list)?;
        // Take all elements before an error can return, so that none is leaked.
        let devices: Vec<_> = (0..len)
            .map(|i| not_null(op.name, *list.add(i)).map(Handle))
            .collect();
        (shim().free_device_list)(list);
        devices.into_iter().collect()
    }
}

impl DeviceInfo {
    pub(crate) fn property_names(&self) -> PylonResult<Vec<String>> {
        let op = op!(device_info_get_property_names);
        // SAFETY: `self` is a valid object.
        unsafe { read_strings(op.name, |out, len, error| (op.func)(self, out, len, error)) }
    }

    pub(crate) fn property_value(&self, name: &str) -> PylonResult<String> {
        let op = op!(device_info_get_property_value);
        // SAFETY: `self` is a valid object, pointer and length are of a `str`.
        unsafe {
            read_string(op.name, |out, error| {
                (op.func)(self, name.as_ptr().cast(), name.len(), out, error)
            })
        }
    }
}

impl Camera {
    pub(crate) fn is_grabbing(&self) -> bool {
        // SAFETY: `self` is a valid object.
        unsafe { (shim().camera_is_grabbing)(self) != 0 }
    }

    /// Starts grabbing. There is no limit if `max_images` is negative.
    pub(crate) fn start_grabbing(
        &self,
        max_images: i64,
        strategy: GrabStrategy,
    ) -> PylonResult<()> {
        let op = op!(camera_start_grabbing);
        // SAFETY: `self` is a valid object.
        unsafe {
            check(op.name, |error| {
                (op.func)(self.as_ptr(), max_images, strategy.shim_code(), error)
            })
        }
    }

    #[cfg(any(unix, feature = "stream"))]
    pub(crate) fn wait_object(&self, what: WaitFor) -> PylonResult<Handle<WaitObject>> {
        let op = op!(camera_get_wait_object);
        // SAFETY: `self` is a valid object.
        unsafe {
            read_object(op.name, |out, error| {
                (op.func)(self, what as i32, out, error)
            })
        }
    }
}

/// What a wait object of a camera is signaled for, `PYLON_WAIT_*`.
#[cfg(any(unix, feature = "stream"))]
#[derive(Clone, Copy)]
pub(crate) enum WaitFor {
    /// A grab result is available.
    GrabResult = 0,
    /// The camera is not grabbing.
    #[cfg(all(unix, feature = "stream"))]
    GrabStop = 1,
}

/// Owns a camera, and lets only one thread at a time retrieve results from it.
pub(crate) struct CameraHandle {
    camera: Handle<Camera>,
    retrieving: Mutex<()>,
}

// SAFETY: pylon says of nearly every method of `CInstantCamera` that it "is
// synchronized using the lock provided by GetLock()", and that access to
// parameters "can be protected using the lock provided by GetLock()". The shim
// holds this lock in every function that takes a camera or one of its nodes. Of
// `RetrieveResult()`, pylon says that it is synchronized "while not waiting", and
// requires that no other thread waits for a result. `retrieving` sees to that. The
// camera is destroyed only when nothing borrows the handle.
unsafe impl Sync for CameraHandle {}

impl From<Handle<Camera>> for CameraHandle {
    fn from(camera: Handle<Camera>) -> Self {
        CameraHandle {
            camera,
            retrieving: Mutex::new(()),
        }
    }
}

impl Deref for CameraHandle {
    type Target = Camera;

    fn deref(&self) -> &Camera {
        &self.camera
    }
}

impl CameraHandle {
    /// Reserve the native call before releasing the camera's stream state lock.
    pub(crate) fn try_retrieval(&self) -> PylonResult<Retrieval<'_>> {
        let guard = match self.retrieving.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(err)) => err.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(PylonError::RetrieveInProgress),
        };
        Ok(Retrieval {
            camera: self,
            _guard: guard,
        })
    }
}

/// One caller may enter RetrieveResult. The guard stays here, even when
/// waiting synchronously, so the stream state need not be locked while waiting.
pub(crate) struct Retrieval<'a> {
    camera: &'a Camera,
    _guard: std::sync::MutexGuard<'a, ()>,
}

impl Retrieval<'_> {
    /// Returns whether there was a result.
    ///
    /// The shim releases the old content of `result`, so nothing may borrow from it.
    /// This is why it is a `&mut`.
    pub(crate) fn retrieve_result(
        self,
        timeout_ms: u32,
        result: &mut Handle<GrabResult>,
        timeout_handling: TimeoutHandling,
    ) -> PylonResult<bool> {
        let op = op!(camera_retrieve_result);
        // SAFETY: the camera and `result` are valid objects. No other thread is in
        // this function for this camera, because of the lock.
        let grabbed = unsafe {
            read_number(op.name, |out, error| {
                (op.func)(
                    self.camera.as_ptr(),
                    result.as_ptr(),
                    timeout_ms,
                    timeout_handling.fail_on_timeout(),
                    out,
                    error,
                )
            })
        }?;
        Ok(grabbed != 0)
    }
}

impl WaitObject {
    /// Returns whether the object was signaled before the timeout.
    #[cfg(all(windows, feature = "stream"))]
    pub(crate) fn wait(&self, timeout_ms: u32) -> PylonResult<bool> {
        let op = op!(wait_object_wait);
        // SAFETY: `self` is a valid object.
        let signaled = unsafe {
            read_number(op.name, |out, error| {
                (op.func)(self, timeout_ms, out, error)
            })
        }?;
        Ok(signaled != 0)
    }

    /// Returns a new file descriptor that is readable while the object is
    /// signaled.
    #[cfg(unix)]
    pub(crate) fn dup_fd(&self) -> PylonResult<std::os::fd::OwnedFd> {
        use std::os::fd::FromRawFd;

        let Some(func) = shim().wait_object_dup_fd else {
            return Err(crate::ShimError::MissingFunction {
                path: shim().path.clone(),
                function: "wait_object_dup_fd",
            }
            .into());
        };
        // SAFETY: `self` is a valid object. On success, the file descriptor is
        // ours to close.
        unsafe {
            let fd = read_number("wait_object_dup_fd", |out, error| func(self, out, error))?;
            Ok(std::os::fd::OwnedFd::from_raw_fd(fd))
        }
    }
}

/// Lets the current tokio runtime watch when `fd` is readable.
#[cfg(all(unix, feature = "stream"))]
pub(crate) fn watch(
    fd: std::os::fd::OwnedFd,
) -> PylonResult<tokio::io::unix::AsyncFd<std::os::fd::OwnedFd>> {
    use tokio::io::{Interest, unix::AsyncFd};

    // SAFETY: an `OwnedFd` is always the same file descriptor and keeps it open
    // until it is dropped.
    let watched = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE) };
    Ok(watched.map_err(std::io::Error::from)?)
}

impl GrabResult {
    pub(crate) fn buffer(&self) -> PylonResult<&[u8]> {
        let op = op!(grab_result_buffer);
        let mut data = null();
        let mut len = 0;
        // SAFETY: the result is valid and both output pointers are writable.
        unsafe {
            check(op.name, |error| (op.func)(self, &mut data, &mut len, error))?;
        }
        check_image_slice(data, len)?;
        if len == 0 {
            return Ok(&[]);
        }
        // SAFETY: grab_result_buffer guarantees a single initialized image
        // allocation, including row padding. Destruction and reuse both need
        // the borrow of this result to have ended.
        Ok(unsafe { std::slice::from_raw_parts(data, len) })
    }
}

fn check_image_slice(data: *const u8, len: usize) -> PylonResult<()> {
    if len != 0 {
        not_null("grab_result_buffer", data.cast_mut())?;
    }
    if len > isize::MAX as usize {
        return Err(PylonError::InvalidShimOutput {
            op: "grab_result_buffer",
            detail: "image too large for a Rust slice".into(),
        });
    }
    Ok(())
}

// =========================================================================
// Node maps and nodes
// =========================================================================

/// Names a node map in a call to the shim, see `struct pylon_node_map`.
#[repr(C)]
pub(crate) struct NodeMap {
    pub(crate) camera: *const Camera,
    grab_result: *const GrabResult,
    which: i32,
}

/// The node maps of a camera, `PYLON_NODE_MAP_*`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum CameraNodeMap {
    Device = 0,
    TransportLayer = 1,
    StreamGrabber = 2,
    EventGrabber = 3,
    InstantCamera = 4,
}

/// A node map, which borrows the object that it belongs to.
#[derive(Clone, Copy)]
pub(crate) enum NodeMapRef<'a> {
    Camera(&'a Camera, CameraNodeMap),
    ChunkData(&'a GrabResult),
}

impl<'a> NodeMapRef<'a> {
    fn raw(&self) -> NodeMap {
        match *self {
            NodeMapRef::Camera(camera, which) => NodeMap {
                camera,
                grab_result: null(),
                which: which as i32,
            },
            NodeMapRef::ChunkData(grab_result) => NodeMap {
                camera: null(),
                grab_result,
                which: 0,
            },
        }
    }

    pub(crate) fn node(&self, name: &str) -> Node<'a> {
        Node {
            map: *self,
            name: name.to_string(),
        }
    }

    /// Calls `node_map_load` or `node_map_load_from_string`.
    pub(crate) fn load(
        &self,
        op: Op<unsafe extern "C" fn(*const NodeMap, *const c_char, usize, i32, ErrorOut) -> Status>,
        arg: &str,
        validate: bool,
    ) -> PylonResult<()> {
        // SAFETY: the node map is one of a valid object, pointer and length are
        // of a `str`.
        unsafe {
            check(op.name, |error| {
                (op.func)(
                    &self.raw(),
                    arg.as_ptr().cast(),
                    arg.len(),
                    validate.into(),
                    error,
                )
            })
        }
    }

    pub(crate) fn save(&self, filename: &str) -> PylonResult<()> {
        let op = op!(node_map_save);
        // SAFETY: as in `load`.
        unsafe {
            check(op.name, |error| {
                (op.func)(&self.raw(), filename.as_ptr().cast(), filename.len(), error)
            })
        }
    }

    pub(crate) fn save_to_string(&self) -> PylonResult<String> {
        let op = op!(node_map_save_to_string);
        // SAFETY: the node map is one of a valid object.
        unsafe { read_string(op.name, |out, error| (op.func)(&self.raw(), out, error)) }
    }
}

/// The types of nodes, `PYLON_NODE_*`.
#[derive(Clone, Copy)]
pub(crate) enum NodeType {
    Boolean = 0,
    Integer = 1,
    Float = 2,
    Enum = 3,
    Command = 4,
    String = 5,
}

/// A node, by its name. It need not exist, as pylon looks it up in every call.
#[derive(Clone)]
pub(crate) struct Node<'a> {
    map: NodeMapRef<'a>,
    pub(crate) name: String,
}

impl Node<'_> {
    /// Calls `f` with the arguments that name this node. They are valid until
    /// `f` returns.
    fn with_raw<R>(&self, f: impl FnOnce(*const NodeMap, *const c_char, usize) -> R) -> R {
        f(&self.map.raw(), self.name.as_ptr().cast(), self.name.len())
    }

    /// Reads a number.
    pub(crate) fn get<V: Scalar>(
        &self,
        op: Op<
            unsafe extern "C" fn(*const NodeMap, *const c_char, usize, *mut V, ErrorOut) -> Status,
        >,
    ) -> PylonResult<V> {
        self.with_raw(|map, name, len| {
            // SAFETY: the first three arguments name a node.
            unsafe { read_number(op.name, |out, error| (op.func)(map, name, len, out, error)) }
        })
    }

    /// Reads a string.
    pub(crate) fn get_string(
        &self,
        op: Op<
            unsafe extern "C" fn(
                *const NodeMap,
                *const c_char,
                usize,
                *mut *mut c_char,
                ErrorOut,
            ) -> Status,
        >,
    ) -> PylonResult<String> {
        self.with_raw(|map, name, len| {
            // SAFETY: the first three arguments name a node.
            unsafe { read_string(op.name, |out, error| (op.func)(map, name, len, out, error)) }
        })
    }

    /// Calls a function with a number, which most write to the node.
    pub(crate) fn set<V: Scalar>(
        &self,
        op: Op<unsafe extern "C" fn(*const NodeMap, *const c_char, usize, V, ErrorOut) -> Status>,
        value: V,
    ) -> PylonResult<()> {
        self.with_raw(|map, name, len| {
            // SAFETY: the first three arguments name a node.
            unsafe { check(op.name, |error| (op.func)(map, name, len, value, error)) }
        })
    }

    /// Writes a string.
    pub(crate) fn set_string(
        &self,
        op: Op<
            unsafe extern "C" fn(
                *const NodeMap,
                *const c_char,
                usize,
                *const c_char,
                usize,
                ErrorOut,
            ) -> Status,
        >,
        value: &str,
    ) -> PylonResult<()> {
        self.with_raw(|map, name, len| {
            // SAFETY: the first three arguments name a node, pointer and length
            // are of a `str`.
            unsafe {
                check(op.name, |error| {
                    (op.func)(map, name, len, value.as_ptr().cast(), value.len(), error)
                })
            }
        })
    }

    pub(crate) fn settable_values(&self) -> PylonResult<Vec<String>> {
        let op = op!(enum_node_get_settable_values);
        self.with_raw(|map, name, len| {
            // SAFETY: the first three arguments name a node.
            unsafe {
                read_strings(op.name, |out, out_len, error| {
                    (op.func)(map, name, len, out, out_len, error)
                })
            }
        })
    }

    /// Returns whether the node is readable and whether it is writable.
    pub(crate) fn access(&self, node_type: NodeType) -> PylonResult<(bool, bool)> {
        let op = op!(node_get_access);
        let bits = self.with_raw(|map, name, len| {
            // SAFETY: the first three arguments name a node.
            unsafe {
                read_number(op.name, |out, error| {
                    (op.func)(map, name, len, node_type as i32, out, error)
                })
            }
        })?;
        Ok((bits & 1 != 0, bits & 2 != 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_2_node_map_layout() {
        use std::mem::offset_of;

        let pointer = size_of::<*const Camera>();
        assert_eq!(offset_of!(NodeMap, camera), 0);
        assert_eq!(offset_of!(NodeMap, grab_result), pointer);
        assert_eq!(offset_of!(NodeMap, which), 2 * pointer);
        assert_eq!(align_of::<NodeMap>(), align_of::<*const Camera>());
        assert_eq!(
            size_of::<NodeMap>(),
            (2 * pointer + 4).next_multiple_of(align_of::<NodeMap>())
        );
    }

    #[test]
    fn public_enums_match_shim_constants() {
        let header = include_str!("../libpylon-cabi/include/libpylon-cabi.h");
        for (name, code) in [
            ("PYLON_GRAB_ONE_BY_ONE", GrabStrategy::OneByOne.shim_code()),
            (
                "PYLON_GRAB_LATEST_IMAGE_ONLY",
                GrabStrategy::LatestImageOnly.shim_code(),
            ),
            (
                "PYLON_GRAB_LATEST_IMAGES",
                GrabStrategy::LatestImages.shim_code(),
            ),
            (
                "PYLON_GRAB_UPCOMING_IMAGE",
                GrabStrategy::UpcomingImage.shim_code(),
            ),
            ("PYLON_SFNC_VERSION_PRE2_0", SfncVersion::Pre2_0.shim_code()),
            ("PYLON_SFNC_VERSION_2_0", SfncVersion::V2_0.shim_code()),
        ] {
            let definition = format!("#define {name} {code}");
            assert!(
                header
                    .lines()
                    .any(|line| line.split_whitespace().eq(definition.split_whitespace())),
                "missing {definition}"
            );
        }
        // The shim takes a boolean flag for timeout handling.
        assert_eq!(TimeoutHandling::Return.fail_on_timeout(), 0);
        assert_eq!(TimeoutHandling::ThrowException.fail_on_timeout(), 1);
    }

    #[test]
    fn image_slice_checks_pointer_and_length() {
        let bytes = [1, 2, 3];
        check_image_slice(bytes.as_ptr(), bytes.len()).unwrap();
        check_image_slice(null(), 0).unwrap();
        check_image_slice(null(), 1).unwrap_err();
        check_image_slice(bytes.as_ptr(), isize::MAX as usize + 1).unwrap_err();
    }

    /// A null pointer from a shim that reports success is an error.
    #[test]
    fn null_output_is_an_error() {
        // SAFETY: nothing is called.
        let errors = unsafe {
            [
                read_string("test_op", |_, _| 0).err(),
                read_strings("test_op", |_, _, _| 0).err(),
                read_object::<DeviceInfo>("test_op", |_, _| 0).err(),
            ]
        };
        for err in errors {
            assert!(
                matches!(
                    err,
                    Some(PylonError::InvalidShimOutput { op: "test_op", .. })
                ),
                "{err:?}"
            );
        }
    }

    /// The shim gives no message if there is no memory for it. The status alone
    /// says that it is an error.
    #[test]
    fn error_without_a_message_is_an_error() {
        // SAFETY: nothing is called.
        let err = unsafe { check("test_op", |_| 2) }.unwrap_err();
        assert_eq!(err.kind(), Some(ErrorKind::OutOfMemory));
    }
}
