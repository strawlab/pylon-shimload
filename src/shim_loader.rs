//! Loads the shim library when it is first needed. It is loaded once, and then
//! stays loaded until the process ends.

use std::error::Error as _;
use std::ffi::{OsString, c_char};
use std::mem::MaybeUninit;
use std::sync::{Arc, Mutex, OnceLock};

use crate::shim_api::ShimApi;
use crate::{EXPECTED_CABI_VERSION, PylonError, ShimError};

pub(crate) struct Shim {
    api: ShimApi,
    /// The path or library name the shim was loaded with.
    pub(crate) path: OsString,
    /// The shim's description of its own build.
    pub(crate) build_info: String,
    /// Keep the functions in `api` loaded. Only the in-process test shim has no library.
    _lib: Option<libloading::Library>,
}

impl std::ops::Deref for Shim {
    type Target = ShimApi;

    fn deref(&self) -> &Self::Target {
        &self.api
    }
}

static SHIM: OnceLock<Shim> = OnceLock::new();

#[cfg(test)]
pub(crate) fn install_mock(api: ShimApi) {
    let shim = SHIM.get_or_init(|| Shim {
        api,
        path: "mock".into(),
        build_info: "mock".into(),
        _lib: None,
    });
    assert!(shim._lib.is_none(), "a real shim was already loaded");
}

/// The default path given by the program, if any.
///
/// The lock is held while the shim is loaded, so a path is given either before
/// the load, which then uses it, or after it, which is an error. It cannot
/// arrive in between and be ignored.
static DEFAULT_PATH: Mutex<Option<OsString>> = Mutex::new(None);

/// Implements [`crate::set_default_shim_path`].
pub(crate) fn set_default_path(path: OsString) -> Result<(), PylonError> {
    let mut default_path = DEFAULT_PATH.lock().unwrap();
    check_default_path(
        &path,
        default_path.as_ref(),
        SHIM.get().map(|shim| &shim.path),
    )?;
    *default_path = Some(path);
    Ok(())
}

/// Checks whether `path` may become the default path.
fn check_default_path(
    path: &OsString,
    given: Option<&OsString>,
    loaded: Option<&OsString>,
) -> Result<(), PylonError> {
    match (given, loaded) {
        (Some(existing), _) if existing == path => Ok(()),
        (Some(existing), _) => Err(PylonError::DefaultShimPathAlreadySet {
            path: path.clone(),
            existing: existing.clone(),
        }),
        (None, Some(loaded_path)) => Err(PylonError::ShimAlreadyLoaded {
            path: path.clone(),
            loaded_path: loaded_path.clone(),
        }),
        (None, None) => Ok(()),
    }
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
    env_path
        .or(default_path)
        .unwrap_or_else(|| default_library_name().into())
}

/// The name under which the shim is installed, which has the ABI version in it.
/// Shims for several versions of this crate can then be installed side by side.
/// The build in `libpylon-cabi` uses the same names.
fn default_library_name() -> String {
    if cfg!(windows) {
        format!("pylon-cabi-{EXPECTED_CABI_VERSION}.dll")
    } else if cfg!(target_vendor = "apple") {
        format!("libpylon-cabi.{EXPECTED_CABI_VERSION}.dylib")
    } else {
        format!("libpylon-cabi.so.{EXPECTED_CABI_VERSION}")
    }
}

/// Describe a failure to open the shim library at `path`.
fn open_error(path: &std::ffi::OsStr, err: libloading::Error) -> PylonError {
    let mut reason = match err {
        libloading::Error::DlOpen { source } => format!("{source}"),
        libloading::Error::LoadLibraryExW { source } => {
            format!("{source} (Windows error code {source:?})")
        }
        other => format!("{other}"),
    };
    // Windows gives the same "module could not be found" error for a missing
    // shim and for a shim whose own dependencies are missing.
    if cfg!(windows) && std::path::Path::new(path).is_file() {
        reason.push_str(
            "\n\nThe shim library file exists, so a library it depends on could probably not be \
             found or loaded. Check that the Pylon runtime it was built against is installed and \
             that its DLLs are on the PATH.",
        );
    }
    PylonError::DlOpenFailed {
        path: path.to_os_string(),
        source: Arc::from(Box::from(reason)),
    }
}

/// The entry point of the shim. It has this name in every ABI version.
const GET_API: &str = "pylon_shim_get_api";

/// The function that describes the build of the shim. It has this name and type
/// in every ABI version, but the first shims of version 1 do not have it.
const BUILD_INFO: &str = "pylon_cabi_build_info";

/// Loads the shim library, and checks that this crate can use it.
fn load_shim(default_path: Option<OsString>) -> Result<Shim, PylonError> {
    let path = choose_path(std::env::var_os("PYLON_CABI"), default_path);

    // SAFETY: we are loading a shared library that the maintainer has
    // published.  The caller is responsible for providing a valid path.
    let lib = unsafe { libloading::Library::new(&path) }.map_err(|err| open_error(&path, err))?;
    let symbol_error = |symbol: &str, err: libloading::Error| ShimError::SymbolLoadFailed {
        path: path.clone(),
        symbol: symbol.to_string(),
        err_str: err.source().unwrap_or(&err).to_string(),
    };

    // SAFETY: this symbol has the same type in every ABI version. The function
    // has no preconditions.
    let api = unsafe {
        lib.get::<unsafe extern "C" fn() -> *const ShimApi>(GET_API)
            .map_err(|err| symbol_error(GET_API, err))?()
    };
    if api.is_null() {
        return Err(ShimError::NullApi { path }.into());
    }
    // SAFETY: as above. The result is a static string.
    let build_info = unsafe {
        lib.get::<unsafe extern "C" fn() -> *const c_char>(BUILD_INFO)
            .map(|get| {
                let info = get();
                if info.is_null() {
                    return String::new();
                }
                std::ffi::CStr::from_ptr(info)
                    .to_string_lossy()
                    .into_owned()
            })
    };

    // SAFETY: the shim returned a pointer to its static API table.
    let api = unsafe { copy_api_table(api, &path, build_info.as_ref().ok()) }?;
    // This comes last, so that a shim without build info that also has the wrong
    // ABI version is reported for the latter.
    let build_info = build_info.map_err(|err| symbol_error(BUILD_INFO, err))?;

    Ok(Shim {
        api,
        path,
        build_info,
        _lib: Some(lib),
    })
}

/// Checks that the shim's API table is one that this crate can use, and copies
/// it. Functions that the shim does not have are `None` in the copy.
///
/// The version is checked first. The table of another ABI version can have any
/// size, so its size says nothing.
///
/// # Safety
///
/// `api` must point to the API table of a shim of any ABI version.
unsafe fn copy_api_table(
    api: *const ShimApi,
    path: &std::ffi::OsStr,
    build_info: Option<&String>,
) -> Result<ShimApi, ShimError> {
    // SAFETY: every ABI version starts with these two fields. The table may be
    // smaller than `ShimApi`, so there must be no reference to it.
    let (abi_version, struct_size) = unsafe { ((*api).abi_version, (*api).struct_size) };

    if abi_version != EXPECTED_CABI_VERSION {
        return Err(ShimError::IncompatibleAbiVersion {
            path: path.to_os_string(),
            got: abi_version,
            need: EXPECTED_CABI_VERSION,
            build_info: build_info.cloned(),
        });
    }
    if (struct_size as usize) < ShimApi::REQUIRED_SIZE {
        return Err(ShimError::ApiTableTooSmall {
            path: path.to_os_string(),
            got: struct_size,
            need: ShimApi::REQUIRED_SIZE as u32,
            build_info: build_info.cloned(),
        });
    }

    let mut copy = MaybeUninit::<ShimApi>::zeroed();
    let len = size_of::<ShimApi>().min(struct_size as usize);
    // SAFETY: both have at least `len` bytes. The copy is a valid `ShimApi` if no
    // required function is null, as null is `None` for the others.
    unsafe {
        api.cast::<u8>()
            .copy_to_nonoverlapping(copy.as_mut_ptr().cast(), len);
        match ShimApi::null_function(copy.as_ptr()) {
            Some(function) => Err(ShimError::MissingFunction {
                path: path.to_os_string(),
                function,
            }),
            None => Ok(copy.assume_init()),
        }
    }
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

    #[test]
    fn abi_2_entry_points_are_unchanged() {
        assert_eq!(GET_API, "pylon_shim_get_api");
        assert_eq!(BUILD_INFO, "pylon_cabi_build_info");
    }

    /// A shim that cannot be opened is reported with its path on every
    /// platform, whichever error `libloading` uses there.
    #[test]
    #[cfg_attr(miri, ignore = "Miri cannot load dynamic libraries")]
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

    /// Runs `copy_api_table()` for a table with these first two fields, which
    /// has `functions` functions that are not null.
    fn copy_table(
        abi_version: u32,
        struct_size: usize,
        functions: usize,
    ) -> Result<ShimApi, ShimError> {
        const LEN: usize = size_of::<ShimApi>() / size_of::<usize>() + 1;
        #[repr(C, align(8))]
        struct Table(u32, u32, [usize; LEN]);

        let mut table = Table(abi_version, struct_size as u32, [0; LEN]);
        table.2[..functions].fill(1);
        unsafe { copy_api_table((&raw const table).cast(), "shim".as_ref(), None) }
    }

    /// The number of functions in the first `size` bytes of the table.
    fn functions_in(size: usize) -> usize {
        (size - std::mem::offset_of!(ShimApi, free_string)) / size_of::<usize>()
    }

    /// A shim of another ABI version is reported as such, whatever the size of
    /// its table.
    #[test]
    fn abi_version_is_checked_before_table_size() {
        assert!(matches!(
            copy_table(EXPECTED_CABI_VERSION + 1, 8, 0),
            Err(ShimError::IncompatibleAbiVersion { .. })
        ));
        assert!(matches!(
            copy_table(EXPECTED_CABI_VERSION, 8, 0),
            Err(ShimError::ApiTableTooSmall { .. })
        ));
    }

    #[test]
    fn required_functions_must_not_be_null() {
        let size = size_of::<ShimApi>();
        let required = functions_in(ShimApi::REQUIRED_SIZE);
        assert!(matches!(
            copy_table(EXPECTED_CABI_VERSION, size, required - 1),
            Err(ShimError::MissingFunction {
                function: "command_node_execute",
                ..
            })
        ));
        let api = copy_table(EXPECTED_CABI_VERSION, size, required).unwrap();
        assert!(api.wait_object_dup_fd.is_none());
    }

    /// Functions can be added to the table within an ABI version, so the shim
    /// can have fewer or more than this crate knows.
    #[test]
    fn tables_of_older_and_newer_shims_are_accepted() {
        // What is beyond the size that the shim gives is not read.
        let all = functions_in(size_of::<ShimApi>());
        let older = copy_table(EXPECTED_CABI_VERSION, ShimApi::REQUIRED_SIZE, all).unwrap();
        assert!(older.wait_object_dup_fd.is_none());
        let newer_size = size_of::<ShimApi>() + size_of::<usize>();
        let newer = copy_table(EXPECTED_CABI_VERSION, newer_size, all + 1).unwrap();
        assert!(newer.wait_object_dup_fd.is_some());
    }

    #[test]
    fn environment_variable_wins_over_default_path() {
        let env = || Some(OsString::from("from-env"));
        let default = || Some(OsString::from("from-program"));
        assert_eq!(choose_path(env(), default()), "from-env");
        assert_eq!(choose_path(env(), None), "from-env");
        assert_eq!(choose_path(None, default()), "from-program");
        assert_eq!(choose_path(None, None), *default_library_name());
    }

    #[test]
    fn default_path_is_refused_when_too_late_or_different() {
        let (a, b) = (OsString::from("a"), OsString::from("b"));
        let loaded = OsString::from("from-env");
        check_default_path(&a, None, None).unwrap();
        assert!(matches!(
            check_default_path(&a, None, Some(&loaded)),
            Err(PylonError::ShimAlreadyLoaded { path, loaded_path }) if path == a && loaded_path == loaded
        ));
        for loaded_path in [None, Some(&loaded)] {
            check_default_path(&a, Some(&a), loaded_path).unwrap();
            assert!(matches!(
                check_default_path(&b, Some(&a), loaded_path),
                Err(PylonError::DefaultShimPathAlreadySet { path, existing }) if path == b && existing == a
            ));
        }
    }
}
