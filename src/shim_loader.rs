/* Loads the shim shared library at runtime and resolves the
 * exported API table eagerly.  The shim is loaded once and lives for the
 * lifetime of the process.
 *
 * Symbol names mirror the C interface in include/pylon-cxx-shim.h.
 */

use std::ffi::{OsString, c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

use crate::ffi::{self, CError};
use crate::{EXPECTED_CABI_VERSION, PylonError, ShimError};

/// All function pointers resolved from the shim.  These are called through the
/// wrappers in [`crate::ffi`].
///
/// This must match `struct pylon_cabi_api` in the C header, where every C++
/// object is a `void *`.  Here each kind of object has its own type.
///
/// The first two fields are the same in every ABI version.
#[repr(C)]
pub(crate) struct ShimApi {
    pub abi_version: u32,
    pub struct_size: u32,

    // --- memory ---
    pub pylon_cxx_free_str: unsafe extern "C" fn(*mut c_char),
    pub pylon_cxx_free_ptr: unsafe extern "C" fn(*mut c_void),

    // --- lifecycle ---
    pub pylon_initialize: unsafe extern "C" fn(),
    pub pylon_terminate: unsafe extern "C" fn(c_int),
    pub pylon_get_version: unsafe extern "C" fn(*mut u32, *mut u32, *mut u32, *mut u32),

    // --- TlFactory ---
    pub tl_factory_create_first_device: unsafe extern "C" fn(*mut *mut ffi::Camera) -> CError,
    pub tl_factory_create_device:
        unsafe extern "C" fn(*const ffi::DeviceInfo, *mut *mut ffi::Camera) -> CError,
    pub tl_factory_enumerate_devices:
        unsafe extern "C" fn(*mut *mut *mut ffi::DeviceInfo, *mut usize) -> CError,

    // --- CInstantCamera ---
    pub instant_camera_destroy: unsafe extern "C" fn(*mut ffi::Camera),
    pub instant_camera_get_device_info:
        unsafe extern "C" fn(*const ffi::Camera, *mut *mut ffi::DeviceInfo) -> CError,
    pub instant_camera_open: unsafe extern "C" fn(*mut ffi::Camera) -> CError,
    pub instant_camera_is_open: unsafe extern "C" fn(*const ffi::Camera, *mut c_int) -> CError,
    pub instant_camera_close: unsafe extern "C" fn(*mut ffi::Camera) -> CError,
    pub instant_camera_start_grabbing: unsafe extern "C" fn(*mut ffi::Camera) -> CError,
    pub instant_camera_stop_grabbing: unsafe extern "C" fn(*mut ffi::Camera) -> CError,
    pub instant_camera_is_grabbing: unsafe extern "C" fn(*const ffi::Camera) -> c_int,
    pub instant_camera_start_grabbing_with_strategy:
        unsafe extern "C" fn(*mut ffi::Camera, c_int) -> CError,
    pub instant_camera_start_grabbing_with_count:
        unsafe extern "C" fn(*mut ffi::Camera, u32) -> CError,
    pub instant_camera_start_grabbing_with_count_and_strategy:
        unsafe extern "C" fn(*mut ffi::Camera, u32, c_int) -> CError,
    pub instant_camera_retrieve_result: unsafe extern "C" fn(
        *mut ffi::Camera,
        u32,
        *mut ffi::GrabResult,
        c_int,
        *mut c_int,
    ) -> CError,
    pub instant_camera_get_node_map:
        unsafe extern "C" fn(*const ffi::Camera, *mut *const ffi::NodeMap) -> CError,
    pub instant_camera_get_tl_node_map:
        unsafe extern "C" fn(*const ffi::Camera, *mut *const ffi::NodeMap) -> CError,
    pub instant_camera_get_stream_grabber_node_map:
        unsafe extern "C" fn(*const ffi::Camera, *mut *const ffi::NodeMap) -> CError,
    pub instant_camera_get_event_grabber_node_map:
        unsafe extern "C" fn(*const ffi::Camera, *mut *const ffi::NodeMap) -> CError,
    pub instant_camera_get_instant_camera_node_map:
        unsafe extern "C" fn(*const ffi::Camera, *mut *const ffi::NodeMap) -> CError,
    // Present on all non-Windows platforms regardless of the `stream` feature —
    // this field must always be included to match the C ABI struct layout.
    #[cfg(not(target_os = "windows"))]
    pub instant_camera_wait_object_fd:
        unsafe extern "C" fn(*const ffi::Camera, *mut c_int) -> CError,
    // Present on Windows regardless of the `stream` feature — same reason.
    #[cfg(target_os = "windows")]
    pub instant_camera_wait_object:
        unsafe extern "C" fn(*const ffi::Camera, *mut *mut ffi::WaitObject) -> CError,

    // --- NodeMap ---
    pub node_map_load:
        unsafe extern "C" fn(*const ffi::NodeMap, *const c_char, usize, c_int) -> CError,
    pub node_map_save: unsafe extern "C" fn(*const ffi::NodeMap, *const c_char, usize) -> CError,
    pub node_map_load_from_string:
        unsafe extern "C" fn(*const ffi::NodeMap, *const c_char, usize, c_int) -> CError,
    pub node_map_save_to_string:
        unsafe extern "C" fn(*const ffi::NodeMap, *mut *mut c_char) -> CError,
    pub node_map_get_boolean_parameter: unsafe extern "C" fn(
        *const ffi::NodeMap,
        *const c_char,
        usize,
        *mut *mut ffi::BooleanParameter,
    ) -> CError,
    pub node_map_get_integer_parameter: unsafe extern "C" fn(
        *const ffi::NodeMap,
        *const c_char,
        usize,
        *mut *mut ffi::IntegerParameter,
    ) -> CError,
    pub node_map_get_float_parameter: unsafe extern "C" fn(
        *const ffi::NodeMap,
        *const c_char,
        usize,
        *mut *mut ffi::FloatParameter,
    ) -> CError,
    pub node_map_get_enum_parameter: unsafe extern "C" fn(
        *const ffi::NodeMap,
        *const c_char,
        usize,
        *mut *mut ffi::EnumParameter,
    ) -> CError,
    pub node_map_get_command_parameter: unsafe extern "C" fn(
        *const ffi::NodeMap,
        *const c_char,
        usize,
        *mut *mut ffi::CommandParameter,
    ) -> CError,

    // --- CBooleanParameter ---
    pub boolean_parameter_destroy: unsafe extern "C" fn(*mut ffi::BooleanParameter),
    pub boolean_node_get_value:
        unsafe extern "C" fn(*const ffi::BooleanParameter, *mut c_int) -> CError,
    pub boolean_node_set_value: unsafe extern "C" fn(*mut ffi::BooleanParameter, c_int) -> CError,

    // --- CIntegerParameter ---
    pub integer_parameter_destroy: unsafe extern "C" fn(*mut ffi::IntegerParameter),
    pub integer_node_get_unit:
        unsafe extern "C" fn(*const ffi::IntegerParameter, *mut *mut c_char) -> CError,
    pub integer_node_get_value:
        unsafe extern "C" fn(*const ffi::IntegerParameter, *mut i64) -> CError,
    pub integer_node_get_min:
        unsafe extern "C" fn(*const ffi::IntegerParameter, *mut i64) -> CError,
    pub integer_node_get_max:
        unsafe extern "C" fn(*const ffi::IntegerParameter, *mut i64) -> CError,
    pub integer_node_set_value: unsafe extern "C" fn(*mut ffi::IntegerParameter, i64) -> CError,

    // --- CFloatParameter ---
    pub float_parameter_destroy: unsafe extern "C" fn(*mut ffi::FloatParameter),
    pub float_node_get_unit:
        unsafe extern "C" fn(*const ffi::FloatParameter, *mut *mut c_char) -> CError,
    pub float_node_get_value: unsafe extern "C" fn(*const ffi::FloatParameter, *mut f64) -> CError,
    pub float_node_get_min: unsafe extern "C" fn(*const ffi::FloatParameter, *mut f64) -> CError,
    pub float_node_get_max: unsafe extern "C" fn(*const ffi::FloatParameter, *mut f64) -> CError,
    pub float_node_set_value: unsafe extern "C" fn(*mut ffi::FloatParameter, f64) -> CError,

    // --- CEnumParameter ---
    pub enum_parameter_destroy: unsafe extern "C" fn(*mut ffi::EnumParameter),
    pub enum_node_get_value:
        unsafe extern "C" fn(*const ffi::EnumParameter, *mut *mut c_char) -> CError,
    pub enum_node_settable_values: unsafe extern "C" fn(
        *const ffi::EnumParameter,
        *mut *mut *mut c_char,
        *mut usize,
    ) -> CError,
    pub enum_node_free_settable_values: unsafe extern "C" fn(*mut *mut c_char, usize),
    pub enum_node_set_value:
        unsafe extern "C" fn(*mut ffi::EnumParameter, *const c_char, usize) -> CError,

    // --- CCommandParameter ---
    pub command_parameter_destroy: unsafe extern "C" fn(*mut ffi::CommandParameter),
    pub command_node_execute: unsafe extern "C" fn(*mut ffi::CommandParameter, c_int) -> CError,

    // --- CGrabResultPtr ---
    pub new_grab_result_ptr: unsafe extern "C" fn(*mut *mut ffi::GrabResult) -> CError,
    pub grab_result_ptr_destroy: unsafe extern "C" fn(*mut ffi::GrabResult),
    pub grab_result_grab_succeeded:
        unsafe extern "C" fn(*const ffi::GrabResult, *mut c_int) -> CError,
    pub grab_result_error_description:
        unsafe extern "C" fn(*const ffi::GrabResult, *mut *mut c_char) -> CError,
    pub grab_result_error_code: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_width: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_height: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_offset_x: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_offset_y: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_padding_x: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_padding_y: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_buffer:
        unsafe extern "C" fn(*const ffi::GrabResult, *mut *const u8, *mut usize) -> CError,
    pub grab_result_payload_size: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_buffer_size: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_block_id: unsafe extern "C" fn(*const ffi::GrabResult, *mut u64) -> CError,
    pub grab_result_time_stamp: unsafe extern "C" fn(*const ffi::GrabResult, *mut u64) -> CError,
    pub grab_result_stride: unsafe extern "C" fn(*const ffi::GrabResult, *mut usize) -> CError,
    pub grab_result_image_size: unsafe extern "C" fn(*const ffi::GrabResult, *mut u32) -> CError,
    pub grab_result_get_chunk_data_node_map:
        unsafe extern "C" fn(*const ffi::GrabResult, *mut *const ffi::NodeMap) -> CError,

    // --- CDeviceInfo ---
    pub device_info_destroy: unsafe extern "C" fn(*mut ffi::DeviceInfo),
    pub device_info_clone:
        unsafe extern "C" fn(*const ffi::DeviceInfo, *mut *mut ffi::DeviceInfo) -> CError,
    pub device_info_get_property_names:
        unsafe extern "C" fn(*const ffi::DeviceInfo, *mut *mut *mut c_char, *mut usize) -> CError,
    pub device_info_free_property_names: unsafe extern "C" fn(*mut *mut c_char, usize),
    pub device_info_get_property_value: unsafe extern "C" fn(
        *const ffi::DeviceInfo,
        *const c_char,
        usize,
        *mut *mut c_char,
    ) -> CError,
    pub device_info_get_model_name:
        unsafe extern "C" fn(*const ffi::DeviceInfo, *mut *mut c_char) -> CError,

    // --- WaitObject (Windows) ---
    // Always present on Windows to match the C ABI layout.
    #[cfg(target_os = "windows")]
    pub wait_object_destroy: unsafe extern "C" fn(*mut ffi::WaitObject),
    #[cfg(target_os = "windows")]
    pub wait_object_wait: unsafe extern "C" fn(*const ffi::WaitObject, u64, *mut c_int) -> CError,
}

pub(crate) type CreateDeviceByIp =
    unsafe extern "C" fn(*const c_char, *mut *mut ffi::Camera) -> CError;

pub(crate) struct Shim {
    api: &'static ShimApi,
    /// The path or library name the shim was loaded with.
    pub(crate) path: OsString,
    /// The shim's build-info string, if the shim has one.
    pub(crate) build_info: Option<String>,
    /// Not in the API table, and missing in shims built before crate 0.1.3.
    pub(crate) create_device_by_ip: Option<CreateDeviceByIp>,
    _lib: libloading::Library, // kept alive for the lifetime of all fn pointers
}

impl std::ops::Deref for Shim {
    type Target = ShimApi;

    fn deref(&self) -> &Self::Target {
        self.api
    }
}

// SAFETY: all fn pointers come from a Library that lives for 'static.
unsafe impl Send for Shim {}
unsafe impl Sync for Shim {}

static SHIM: OnceLock<Shim> = OnceLock::new();

/// The default path given by the program, if any.
///
/// The lock is held while the shim is loaded, so a path is given either before
/// the load, which then uses it, or after it, which is an error. It cannot
/// arrive in between and be ignored.
static DEFAULT_PATH: Mutex<Option<OsString>> = Mutex::new(None);

/// Implements [`crate::set_default_shim_path`].
pub(crate) fn set_default_path(path: OsString) -> Result<(), PylonError> {
    let mut default_path = DEFAULT_PATH.lock().unwrap();
    check_default_path(&path, default_path.as_ref(), SHIM.get().is_some())?;
    *default_path = Some(path);
    Ok(())
}

/// Checks whether `path` may become the default path.
fn check_default_path(
    path: &OsString,
    given: Option<&OsString>,
    loaded: bool,
) -> Result<(), PylonError> {
    let reason = match given {
        Some(given) if given == path => return Ok(()),
        Some(given) => format!("it was already set to {given:?}"),
        None if loaded => "the shim is already loaded".to_string(),
        None => return Ok(()),
    };
    Err(PylonError::new(format!(
        "cannot set the default shim path to {path:?}: {reason}"
    )))
}

/// Implements [`crate::shim_path`].
pub(crate) fn shim_path() -> OsString {
    // Take the lock first, so that a load in progress is finished.
    let default_path = DEFAULT_PATH.lock().unwrap();
    match SHIM.get() {
        Some(shim) => shim.path.clone(),
        None => choose_path(std::env::var_os("PYLON_CABI"), default_path.clone()),
    }
}

/// The rule for which shim library is loaded.
fn choose_path(env_path: Option<OsString>, default_path: Option<OsString>) -> OsString {
    // The last resort has the platform's prefix and suffix, e.g.
    // `libpylon-cabi.so` on Linux and `pylon-cabi.dll` on Windows.
    env_path
        .or(default_path)
        .unwrap_or_else(|| libloading::library_filename("pylon-cabi"))
}

/// Describe a failure to open the shim library at `path`.
///
/// `libloading` reports this as `DlOpen` on Unix and as `LoadLibraryExW` on
/// Windows. Both become [`PylonError::DlOpenFailed`], which names the path.
fn open_error(path: &std::ffi::OsStr, err: libloading::Error) -> PylonError {
    let source = match err {
        libloading::Error::DlOpen { source } => format!("{source}"),
        libloading::Error::DlOpenUnknown | libloading::Error::LoadLibraryExWUnknown => {
            "the operating system reported no reason".to_string()
        }
        libloading::Error::LoadLibraryExW { source } => {
            let mut msg = format!("{source} (Windows error code {source:?})");
            // Windows gives the same "module could not be found" error for a
            // missing shim and for a shim whose own dependencies are missing.
            if std::path::Path::new(path).is_file() {
                msg.push_str(
                    "\n\nThe shim library file exists, so a library it depends on could \
                    probably not be found or loaded. Check that the Pylon runtime it was \
                    built against is installed and that its DLLs are on the PATH.",
                );
            }
            msg
        }
        other_err => {
            return PylonError::new(format!(
                "Unexpected error loading shim library {path:?}: {other_err:?}"
            ));
        }
    };
    PylonError::DlOpenFailed {
        path: path.to_os_string(),
        source,
    }
}

/// Loads the shim library and resolves all symbols, returning an error if any step fails.
fn load_shim(default_path: Option<OsString>) -> Result<Shim, PylonError> {
    let path = choose_path(std::env::var_os("PYLON_CABI"), default_path);
    let path_ref = path.as_os_str();

    // SAFETY: we are loading a shared library that the maintainer has
    // published.  The caller is responsible for providing a valid path.
    let lib =
        unsafe { libloading::Library::new(path_ref) }.map_err(|err| open_error(path_ref, err))?;
    let pylon_get_api = {
        let symbol = "pylon_shim_get_api";
        let s: libloading::Symbol<unsafe extern "C" fn() -> *const ShimApi> = unsafe {
            lib.get(symbol).map_err(|err| {
                PylonError::ShimError(ShimError::SymbolLoadFailed {
                    path: path_ref.to_os_string(),
                    symbol: symbol.to_string(),
                    err_str: format!("{err:?}"),
                })
            })?
        };
        *s
    };

    let api_ptr = unsafe { pylon_get_api() };
    if api_ptr.is_null() {
        return Err(PylonError::ShimError(ShimError::NullApi {
            path: path_ref.to_os_string(),
        }));
    }
    // SAFETY: the shim returned a pointer to its static API table.
    let api = unsafe { check_api_table(api_ptr, path_ref) }.map_err(PylonError::ShimError)?;

    let build_info = read_build_info(&lib);
    // SAFETY: the type is that of the declaration in the shim's header.
    let create_device_by_ip = unsafe { lib.get("pylon_cabi_create_device_by_ip") }
        .ok()
        .map(|symbol: libloading::Symbol<CreateDeviceByIp>| *symbol);

    Ok(Shim {
        api,
        path,
        build_info,
        create_device_by_ip,
        _lib: lib,
    })
}

/// Checks that the shim's API table is the one this crate was written for.
///
/// The version is checked first. The table of another ABI version can have any
/// size, so its size says nothing.
///
/// # Safety
///
/// `api` must point to the API table of a shim of any ABI version, which must
/// stay valid for the lifetime of the process.
unsafe fn check_api_table(
    api: *const ShimApi,
    path: &std::ffi::OsStr,
) -> Result<&'static ShimApi, ShimError> {
    // SAFETY: every ABI version starts with these two fields. The table may be
    // smaller than `ShimApi`, so there must be no reference to it yet.
    let (abi_version, struct_size) = unsafe { ((*api).abi_version, (*api).struct_size) };

    if abi_version != EXPECTED_CABI_VERSION {
        return Err(ShimError::IncompatibleAbiVersion {
            path: path.to_os_string(),
            got: abi_version,
            need: EXPECTED_CABI_VERSION,
        });
    }

    let expected_struct_size = std::mem::size_of::<ShimApi>() as u32;
    if struct_size < expected_struct_size {
        return Err(ShimError::ApiTableTooSmall {
            path: path.to_os_string(),
            got: struct_size,
            need: expected_struct_size,
        });
    }

    // SAFETY: the table has the version and the size of a `ShimApi`.
    Ok(unsafe { &*api })
}

/// Reads the shim's build-info string.
///
/// The symbol is not part of the API table and older shims do not export it,
/// so its absence is not an error.
fn read_build_info(lib: &libloading::Library) -> Option<String> {
    let get: libloading::Symbol<unsafe extern "C" fn() -> *const c_char> =
        unsafe { lib.get("pylon_cabi_build_info") }.ok()?;
    let ptr = unsafe { get() };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: the shim returns a pointer to a static NUL-terminated string.
    let s = unsafe { std::ffi::CStr::from_ptr(ptr) };
    Some(s.to_string_lossy().into_owned())
}

/// Returns a reference to the lazily-loaded shim.  Panics if the shim
/// cannot be found or if any required symbol is missing.
pub(crate) fn shim() -> &'static Shim {
    shim_or_err()
        .unwrap_or_else(|e| panic!("{} failed to load shim: {}", env!["CARGO_PKG_NAME"], e))
}

/// Returns a reference to the lazily-loaded shim.  Returns error if the shim
/// cannot be found or if any required symbol is missing.
pub(crate) fn shim_or_err() -> Result<&'static Shim, PylonError> {
    if let Some(shim) = SHIM.get() {
        return Ok(shim);
    }
    let default_path = DEFAULT_PATH.lock().unwrap();
    // Another thread may have loaded it while this one waited.
    if let Some(shim) = SHIM.get() {
        return Ok(shim);
    }
    let shim = load_shim(default_path.clone())?;
    Ok(SHIM.get_or_init(|| shim))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shim that cannot be opened is reported with its path on every
    /// platform, whichever error `libloading` uses there.
    #[test]
    fn open_failure_names_the_path() {
        let path = OsString::from("no-such-directory/no-such-pylon-cabi-shim");
        let err = unsafe { libloading::Library::new(&path) }
            .map(|_| ())
            .expect_err("a nonexistent library must not load");
        match open_error(&path, err) {
            PylonError::DlOpenFailed { path: reported, .. } => assert_eq!(reported, path),
            other => panic!("expected DlOpenFailed, got {:?}", other),
        }
    }

    /// A shim of another ABI version is reported as such, whatever the size of
    /// its table.
    #[test]
    fn abi_version_is_checked_before_table_size() {
        // The two fields that the table of every ABI version starts with.
        #[repr(C, align(8))]
        struct Header(u32, u32);

        let check = |abi_version, struct_size| {
            let table = Header(abi_version, struct_size);
            unsafe { check_api_table((&raw const table).cast(), "shim".as_ref()) }.err()
        };
        assert!(matches!(
            check(EXPECTED_CABI_VERSION + 1, 8),
            Some(ShimError::IncompatibleAbiVersion { .. })
        ));
        assert!(matches!(
            check(EXPECTED_CABI_VERSION, 8),
            Some(ShimError::ApiTableTooSmall { .. })
        ));
    }

    #[test]
    fn environment_variable_wins_over_default_path() {
        let env = || Some(OsString::from("from-env"));
        let default = || Some(OsString::from("from-program"));
        assert_eq!(choose_path(env(), default()), "from-env");
        assert_eq!(choose_path(env(), None), "from-env");
        assert_eq!(choose_path(None, default()), "from-program");
        assert_eq!(
            choose_path(None, None),
            libloading::library_filename("pylon-cabi")
        );
    }

    #[test]
    fn default_path_is_refused_when_too_late_or_different() {
        let (a, b) = (OsString::from("a"), OsString::from("b"));
        check_default_path(&a, None, false).unwrap();
        check_default_path(&a, Some(&a), false).unwrap();
        check_default_path(&a, Some(&a), true).unwrap();
        let err = check_default_path(&a, None, true).unwrap_err();
        assert!(err.to_string().contains("already loaded"), "{err}");
        let err = check_default_path(&b, Some(&a), false).unwrap_err();
        assert!(err.to_string().contains("already set"), "{err}");
    }
}
