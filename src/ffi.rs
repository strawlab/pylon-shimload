//! Safe wrappers for the functions in the shim's API table.
//!
//! The table has many functions but few kinds of them. There is one wrapper
//! here for each kind, and the rest of the crate calls the shim only through
//! these. The exception is `runtime_impl`, which starts and stops pylon.
//!
//! To audit the calls into the shim, check that
//!
//! - the declarations in [`ShimApi`](crate::shim_loader::ShimApi) match
//!   `libpylon-cabi/include/libpylon-cabi.h`, including which C++ object each
//!   `void *` stands for;
//! - every wrapper here is right for all functions of the type it accepts.
//!
//! The wrappers rely on these conventions of the shim, which hold for every
//! function in the table:
//!
//! - A returned `const char *` is null on success and otherwise an error
//!   message that the caller must free.
//! - Output pointers are written only on success. The pointers passed in are not
//!   kept after the call.
//! - A string passed in is a pointer and a length, and need not end in NUL.
//! - A `char **` output gives a NUL-terminated string that the caller must free.
//! - A `void **` output gives a new object that the caller must destroy. A
//!   `const void **` output gives an object that belongs to the one asked.
//!
//! One thing is not enforced here: a parameter refers to a node in its node
//! map, but does not borrow from it. The rest of the crate must tie every
//! parameter to the owner of its node map with [`crate::stale`], which makes
//! the parameter unusable when the node map is gone. Giving the parameter a
//! lifetime changes the public API, see `docs/breaking-changes.md`.

use std::ffi::{CStr, CString, c_char, c_int};
use std::marker::{PhantomData, PhantomPinned};
use std::ops::Deref;
use std::panic::Location;
use std::ptr::{NonNull, null, null_mut};

use crate::shim_loader::shim;
use crate::{PylonError, PylonResult, ShimError};

/// What most shim functions return: null, or an error message to be freed.
pub(crate) type CError = *const c_char;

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
// C++ objects
// =========================================================================

/// A C++ object that is only ever used behind a pointer.
///
/// A reference to one always comes from the shim, and is valid for its
/// lifetime. The types are distinct, so that the compiler refuses to pass an
/// object to a function meant for another kind.
pub(crate) trait Object: Sized {
    fn as_ptr(&self) -> *mut Self {
        std::ptr::from_ref(self).cast_mut()
    }

    /// Calls a function without arguments.
    #[track_caller]
    fn call(&self, op: Op<unsafe extern "C" fn(*mut Self) -> CError>) -> PylonResult<()> {
        // SAFETY: `self` is a valid object.
        unsafe { check(op.name, (op.func)(self.as_ptr())) }
    }

    /// Calls a function with one argument.
    #[track_caller]
    fn call_with<A: Scalar>(
        &self,
        op: Op<unsafe extern "C" fn(*mut Self, A) -> CError>,
        arg: A,
    ) -> PylonResult<()> {
        // SAFETY: `self` is a valid object and `arg` is a plain number.
        unsafe { check(op.name, (op.func)(self.as_ptr(), arg)) }
    }

    /// Calls a function with two arguments.
    #[track_caller]
    fn call_with2<A: Scalar, B: Scalar>(
        &self,
        op: Op<unsafe extern "C" fn(*mut Self, A, B) -> CError>,
        a: A,
        b: B,
    ) -> PylonResult<()> {
        // SAFETY: `self` is a valid object, `a` and `b` are plain numbers.
        unsafe { check(op.name, (op.func)(self.as_ptr(), a, b)) }
    }

    /// Calls a function with a string argument.
    #[track_caller]
    fn call_with_str(
        &self,
        op: Op<unsafe extern "C" fn(*mut Self, *const c_char, usize) -> CError>,
        arg: &str,
    ) -> PylonResult<()> {
        // SAFETY: `self` is a valid object, pointer and length are of a `str`.
        unsafe {
            check(
                op.name,
                (op.func)(self.as_ptr(), arg.as_ptr().cast(), arg.len()),
            )
        }
    }

    /// Reads a number.
    #[track_caller]
    fn get<V: Scalar>(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut V) -> CError>,
    ) -> PylonResult<V> {
        let mut out = V::default();
        // SAFETY: `self` is a valid object and `out` can be written to.
        unsafe { check(op.name, (op.func)(self, &mut out)) }?;
        Ok(out)
    }

    /// Reads a string.
    #[track_caller]
    fn get_string(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut *mut c_char) -> CError>,
    ) -> PylonResult<String> {
        let mut out = null_mut();
        // SAFETY: `self` is a valid object and `out` can be written to. On
        // success, `out` is a string that is ours to free.
        unsafe {
            check(op.name, (op.func)(self, &mut out))?;
            Ok(take_str(not_null(op.name, out)?))
        }
    }

    /// Reads the string with the given name.
    #[track_caller]
    fn get_string_by_name(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *const c_char, usize, *mut *mut c_char) -> CError>,
        name: &str,
    ) -> PylonResult<String> {
        let mut out = null_mut();
        // SAFETY: as in `get_string`; pointer and length are of a `str`.
        unsafe {
            check(
                op.name,
                (op.func)(self, name.as_ptr().cast(), name.len(), &mut out),
            )?;
            Ok(take_str(not_null(op.name, out)?))
        }
    }

    /// Reads a list of strings. `free` must be the function that frees the
    /// lists returned by `op`.
    #[track_caller]
    fn get_strings(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut *mut *mut c_char, *mut usize) -> CError>,
        free: Op<unsafe extern "C" fn(*mut *mut c_char, usize)>,
    ) -> PylonResult<Vec<String>> {
        let mut array = null_mut();
        let mut len = 0;
        // SAFETY: `self` is a valid object, `array` and `len` can be written to.
        // On success, `array` has `len` strings and is ours to free. It may be
        // null if `len` is 0.
        unsafe {
            check(op.name, (op.func)(self, &mut array, &mut len))?;
            if len > 0 {
                not_null(op.name, array)?;
            }
            let strings = (0..len)
                .map(|i| CStr::from_ptr(*array.add(i)).to_string_lossy().into_owned())
                .collect();
            (free.func)(array, len);
            Ok(strings)
        }
    }

    /// Gets a new object.
    #[track_caller]
    fn get_object<U: Owned>(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut *mut U) -> CError>,
    ) -> PylonResult<Handle<U>> {
        let mut out = null_mut();
        // SAFETY: `self` is a valid object and `out` can be written to. On
        // success, `out` is an object that is ours to destroy.
        unsafe {
            check(op.name, (op.func)(self, &mut out))?;
            Ok(Handle(not_null(op.name, out)?))
        }
    }

    /// Gets a new object for the given name.
    #[track_caller]
    fn get_object_by_name<U: Owned>(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *const c_char, usize, *mut *mut U) -> CError>,
        name: &str,
    ) -> PylonResult<Handle<U>> {
        let mut out = null_mut();
        // SAFETY: as in `get_object`; pointer and length are of a `str`.
        unsafe {
            check(
                op.name,
                (op.func)(self, name.as_ptr().cast(), name.len(), &mut out),
            )?;
            Ok(Handle(not_null(op.name, out)?))
        }
    }

    /// Gets an object that belongs to this one.
    #[track_caller]
    fn get_ref<U: Object>(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *mut *const U) -> CError>,
    ) -> PylonResult<&U> {
        let mut out = null();
        // SAFETY: `self` is a valid object and `out` can be written to. On
        // success, `out` is valid as long as `self`, whose lifetime it gets.
        unsafe {
            check(op.name, (op.func)(self, &mut out))?;
            Ok(not_null(op.name, out.cast_mut())?.as_ref())
        }
    }
}

/// An [`Object`] that the caller of the shim owns and must destroy.
pub(crate) trait Owned: Object {
    /// The function that destroys an object of this type.
    fn destroy() -> unsafe extern "C" fn(*mut Self);
}

/// Owns a C++ object, and destroys it when dropped.
pub(crate) struct Handle<T: Owned>(NonNull<T>);

impl<T: Owned> Deref for Handle<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the object is valid until the handle is dropped.
        unsafe { self.0.as_ref() }
    }
}

impl<T: Owned> Drop for Handle<T> {
    fn drop(&mut self) {
        // SAFETY: the handle owns the object, and nothing can borrow from the
        // handle any more.
        unsafe { T::destroy()(self.0.as_ptr()) }
    }
}

macro_rules! objects {
    ($($name:ident $(: $destroy:ident)?;)*) => {$(
        #[repr(C)]
        pub(crate) struct $name {
            _opaque: [u8; 0],
            // Not `Send`, `Sync` or `Unpin`, as nothing is known here about the
            // C++ object.
            _marker: PhantomData<(*mut u8, PhantomPinned)>,
        }

        impl Object for $name {}

        $(
            impl Owned for $name {
                fn destroy() -> unsafe extern "C" fn(*mut Self) {
                    shim().$destroy
                }
            }
        )?
    )*};
}

// The C++ types and the functions that destroy them. A node map always belongs
// to another object.
objects! {
    Camera: instant_camera_destroy;
    DeviceInfo: device_info_destroy;
    GrabResult: grab_result_ptr_destroy;
    NodeMap;
    BooleanParameter: boolean_parameter_destroy;
    IntegerParameter: integer_parameter_destroy;
    FloatParameter: float_parameter_destroy;
    EnumParameter: enum_parameter_destroy;
    CommandParameter: command_parameter_destroy;
}
#[cfg(target_os = "windows")]
objects! {
    WaitObject: wait_object_destroy;
}

// SAFETY: these objects are not bound to the thread that created them. Handles
// are not `Sync`, so only one thread at a time uses an object through them.
unsafe impl Send for Handle<Camera> {}
unsafe impl Send for Handle<DeviceInfo> {}
unsafe impl Send for Handle<GrabResult> {}
#[cfg(target_os = "windows")]
unsafe impl Send for Handle<WaitObject> {}

/// A number that C can take as an argument and write as a result.
pub(crate) trait Scalar: Copy + Default {}
impl Scalar for c_int {}
impl Scalar for u32 {}
impl Scalar for i64 {}
impl Scalar for u64 {}
impl Scalar for usize {}
impl Scalar for f64 {}

// =========================================================================
// Functions that are the only one of their kind
// =========================================================================

/// Creates an object that does not come from another one.
#[track_caller]
pub(crate) fn create<T: Owned>(
    op: Op<unsafe extern "C" fn(*mut *mut T) -> CError>,
) -> PylonResult<Handle<T>> {
    let mut out = null_mut();
    // SAFETY: `out` can be written to. On success, it is an object that is ours
    // to destroy.
    unsafe {
        check(op.name, (op.func)(&mut out))?;
        Ok(Handle(not_null(op.name, out)?))
    }
}

#[track_caller]
pub(crate) fn create_device_by_ip(ip: std::net::Ipv4Addr) -> PylonResult<Handle<Camera>> {
    let symbol = "pylon_cabi_create_device_by_ip";
    let Some(func) = shim().create_device_by_ip else {
        return Err(PylonError::ShimError(ShimError::SymbolLoadFailed {
            path: shim().path.clone(),
            symbol: symbol.to_string(),
            err_str: "this shim is too old to create a camera by its IP address".to_string(),
        }));
    };
    let ip = CString::new(ip.to_string()).expect("an address has no NUL");
    let mut out = null_mut();
    // SAFETY: `ip` is a string and `out` can be written to. On success, `out` is
    // an object that is ours to destroy.
    unsafe {
        check(symbol, func(ip.as_ptr(), &mut out))?;
        Ok(Handle(not_null(symbol, out)?))
    }
}

pub(crate) fn enumerate_devices() -> PylonResult<Vec<Handle<DeviceInfo>>> {
    let op = op!(tl_factory_enumerate_devices);
    let mut array = null_mut();
    let mut len = 0;
    // SAFETY: `array` and `len` can be written to. On success, `array` has `len`
    // objects that are ours to destroy, and is itself ours to free. It may be
    // null if `len` is 0.
    unsafe {
        check(op.name, (op.func)(&mut array, &mut len))?;
        if len > 0 {
            not_null(op.name, array)?;
        }
        // Take all elements before an error can return, so that none is leaked.
        let devices: Vec<_> = (0..len)
            .map(|i| not_null(op.name, *array.add(i)).map(Handle))
            .collect();
        (shim().pylon_cxx_free_ptr)(array.cast());
        devices.into_iter().collect()
    }
}

impl Camera {
    /// Lets tokio watch the file descriptor that becomes readable when there is a
    /// grab result. The caller must drop the returned value before the camera.
    #[cfg(all(not(target_os = "windows"), feature = "stream"))]
    pub(crate) fn watch_grab_results(
        &self,
    ) -> PylonResult<tokio::io::unix::AsyncFd<std::os::fd::RawFd>> {
        let fd = self.get(op!(instant_camera_wait_object_fd))?;
        // SAFETY: the file descriptor belongs to the wait object of the camera.
        // Pylon keeps the same one open for as long as the camera exists, also
        // while the camera is closed. The caller promises to drop the `AsyncFd`
        // before the camera.
        let watched = unsafe { tokio::io::unix::AsyncFd::register(fd) };
        Ok(watched.map_err(std::io::Error::from)?)
    }

    pub(crate) fn is_grabbing(&self) -> bool {
        // SAFETY: `self` is a valid object.
        unsafe { (shim().instant_camera_is_grabbing)(self) != 0 }
    }

    /// Returns whether there was a result.
    ///
    /// The old content of `result` is released, so nothing may borrow from it.
    /// This is why it is a `&mut`.
    #[track_caller]
    pub(crate) fn retrieve_result(
        &self,
        timeout_ms: u32,
        result: &mut Handle<GrabResult>,
        timeout_handling: c_int,
    ) -> PylonResult<bool> {
        let op = op!(instant_camera_retrieve_result);
        let mut grabbed = 0;
        // SAFETY: `self` and `result` are valid objects, `grabbed` can be
        // written to.
        unsafe {
            check(
                op.name,
                (op.func)(
                    self.as_ptr(),
                    timeout_ms,
                    result.as_ptr(),
                    timeout_handling,
                    &mut grabbed,
                ),
            )
        }?;
        Ok(grabbed != 0)
    }
}

impl GrabResult {
    #[track_caller]
    pub(crate) fn buffer(&self) -> PylonResult<&[u8]> {
        let op = op!(grab_result_buffer);
        let mut data = null();
        let mut len = 0;
        // SAFETY: `self` is a valid object, `data` and `len` can be written to.
        // On success, `data` has `len` bytes and is valid until the result is
        // destroyed or reused, both of which need it to be no longer borrowed.
        unsafe {
            check(op.name, (op.func)(self, &mut data, &mut len))?;
            if len == 0 {
                // `data` may be null, which a slice must not be.
                return Ok(&[]);
            }
            not_null(op.name, data.cast_mut())?;
            Ok(std::slice::from_raw_parts(data, len))
        }
    }
}

impl NodeMap {
    /// Calls `node_map_load` or `node_map_load_from_string`.
    #[track_caller]
    pub(crate) fn load(
        &self,
        op: Op<unsafe extern "C" fn(*const Self, *const c_char, usize, c_int) -> CError>,
        arg: &str,
        validate: bool,
    ) -> PylonResult<()> {
        // SAFETY: `self` is a valid object, pointer and length are of a `str`.
        unsafe {
            check(
                op.name,
                (op.func)(self, arg.as_ptr().cast(), arg.len(), validate.into()),
            )
        }
    }

    #[track_caller]
    pub(crate) fn save(&self, filename: &str) -> PylonResult<()> {
        let op = op!(node_map_save);
        // SAFETY: `self` is a valid object, pointer and length are of a `str`.
        unsafe {
            check(
                op.name,
                (op.func)(self, filename.as_ptr().cast(), filename.len()),
            )
        }
    }
}

#[cfg(all(target_os = "windows", feature = "stream"))]
impl WaitObject {
    /// Returns whether the object was signaled before the timeout.
    #[track_caller]
    pub(crate) fn wait(&self, timeout_ms: u64) -> PylonResult<bool> {
        let op = op!(wait_object_wait);
        let mut signaled = 0;
        // SAFETY: `self` is a valid object and `signaled` can be written to.
        unsafe { check(op.name, (op.func)(self, timeout_ms, &mut signaled)) }?;
        Ok(signaled != 0)
    }
}

// =========================================================================
// Results
// =========================================================================

/// Turns the return value of the shim function `name` into a result.
///
/// # Safety
///
/// `err` must be null or an error message from the shim that was not freed yet.
#[track_caller]
unsafe fn check(name: &'static str, err: CError) -> PylonResult<()> {
    let Some(err) = NonNull::new(err.cast_mut()) else {
        return Ok(());
    };
    let caller = Location::caller();
    Err(PylonError::ShimCallFailed {
        op: name,
        callsite: format!("{}:{}", caller.file(), caller.line()),
        // SAFETY: promised by the caller.
        err_str: unsafe { take_str(err) },
    })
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
        (shim().pylon_cxx_free_str)(ptr.as_ptr());
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A null pointer from a shim that reports success is an error.
    #[test]
    fn null_output_is_an_error() {
        unsafe extern "C" fn returns_null<T>(_: *const NodeMap, _: *mut T) -> CError {
            null()
        }
        fn op<T>() -> Op<unsafe extern "C" fn(*const NodeMap, *mut T) -> CError> {
            Op {
                name: "test_op",
                func: returns_null,
            }
        }
        let object = NodeMap {
            _opaque: [],
            _marker: PhantomData,
        };
        for err in [
            object.get_string(op()).err(),
            object.get_object::<DeviceInfo>(op()).err(),
            object.get_ref::<NodeMap>(op()).err(),
        ] {
            assert!(
                matches!(
                    err,
                    Some(PylonError::InvalidShimOutput { op: "test_op", .. })
                ),
                "{err:?}"
            );
        }
    }
}
