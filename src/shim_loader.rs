//! Loads the shim library when it is first needed. It is loaded once, and then
//! stays loaded until the process ends.

use std::error::Error as _;
use std::ffi::{OsString, c_char};
use std::mem::MaybeUninit;
use std::path::PathBuf;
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

#[cfg(windows)]
mod windows;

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

/// Selects the native shim for this process. Installation is optional.
///
/// By default, the first load uses `PYLON_CABI` if set, then the platform's
/// default library name. An application can provide a path or turn off
/// `PYLON_CABI` overrides. Install the configuration at startup before any
/// thread uses pylon. Libraries should leave this decision to the application.
///
/// Only use trusted libraries and directories. Native code can run before
/// the shim's ABI is checked. Selecting an absolute path does not verify a
/// signature or control how the OS loads every dependency.
///
/// During device enumeration, pylon can also load GenTL plugins (`.cti`
/// shared libraries) from `GENICAM_GENTL64_PATH`. This configuration does
/// not restrict those plugins. Set the variable to trusted directories in
/// the application launcher, or leave it unset if no plugins are needed.
/// On Linux with pylon 26.11.2, leaving it unset also avoided a crash at
/// process exit after opening a USB3 camera. Native Basler USB3, GigE and
/// camera emulation worked without these plugins.
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use pylon_shimload::ShimConfig;
///
/// let exe = std::env::current_exe()?;
/// ShimConfig::new()
///     .path(exe.with_file_name("libpylon-cabi.so.2"))
///     .allow_env_override(false)
///     .install()?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
#[must_use = "call install() to apply the shim configuration"]
pub struct ShimConfig {
    path: Option<PathBuf>,
    allow_env_override: bool,
}

impl Default for ShimConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ShimConfig {
    /// Uses the same selection rules as an application without a configuration.
    pub fn new() -> Self {
        Self {
            path: None,
            allow_env_override: true,
        }
    }

    /// Sets the path to use in place of the platform default.
    ///
    /// Prefer an absolute path. Windows resolves bare names beside the
    /// executable and rejects other relative paths at load time. On Unix,
    /// bare names use the platform loader's search path.
    pub fn path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Allows `PYLON_CABI` to take precedence over [`path`](Self::path) (default).
    /// Set this to `false` to ignore that variable and require an absolute path.
    pub fn allow_env_override(mut self, allow: bool) -> Self {
        self.allow_env_override = allow;
        self
    }

    /// Selects the shim once, without opening it or checking that it exists.
    ///
    /// The selection is fixed now, including any allowed environment override.
    /// If loading fails, later attempts retry the same selection. There is no
    /// fallback. Use [`crate::shim_info`] to check the load immediately.
    ///
    /// # Errors
    ///
    /// - [`PylonError::AbsoluteShimPathRequired`] if overrides are disabled
    ///   without an absolute path.
    /// - [`PylonError::ShimConfigAlreadyInstalled`] if already configured.
    /// - [`PylonError::ShimLoadStarted`] after any load attempt, even a failed one.
    ///
    /// An error leaves the previous state unchanged. Propagate it before
    /// calling any function that might load the shim.
    pub fn install(self) -> crate::PylonResult<()> {
        let path = if self.allow_env_override {
            overridable_path(self.path)
        } else {
            match self.path {
                Some(path) if path.is_absolute() => path.into_os_string(),
                path => return Err(PylonError::AbsoluteShimPathRequired { path }),
            }
        };
        let mut selection = SELECTION.lock().unwrap();
        match &*selection {
            Selection::Unset => {
                *selection = Selection::Installed(path);
                Ok(())
            }
            Selection::Installed(path) => {
                Err(PylonError::ShimConfigAlreadyInstalled { path: path.clone() })
            }
            Selection::Started(path) => Err(PylonError::ShimLoadStarted { path: path.clone() }),
        }
    }
}

// Serialize installation and initial loading. A failed native load may
// already have executed code, so it also closes the configuration window.
enum Selection {
    Unset,
    Installed(OsString),
    Started(OsString),
}

impl Selection {
    fn path(&self) -> OsString {
        match self {
            Self::Unset => overridable_path(None),
            Self::Installed(path) | Self::Started(path) => path.clone(),
        }
    }
}

fn overridable_path(configured: Option<PathBuf>) -> OsString {
    std::env::var_os("PYLON_CABI")
        .or_else(|| configured.map(PathBuf::into_os_string))
        .unwrap_or_else(|| default_library_name().into())
}

static SELECTION: Mutex<Selection> = Mutex::new(Selection::Unset);

pub(crate) fn shim_path() -> OsString {
    SELECTION.lock().unwrap().path()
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
             that its runtime DLLs are in a trusted DLL directory. PATH is not searched.",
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
fn load_shim(path: OsString) -> Result<Shim, PylonError> {
    #[cfg(windows)]
    let lib = windows::open(&path)?;
    // SAFETY: the configured shim and the system loader's search locations
    // must be trusted. Library initialization precedes ABI validation.
    #[cfg(not(windows))]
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
    let mut selection = SELECTION.lock().unwrap();
    // Another thread may have loaded it while this one waited.
    if let Some(shim) = SHIM.get() {
        return Ok(shim);
    }
    let path = selection.path();
    *selection = Selection::Started(path.clone());
    let shim = load_shim(path)?;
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
    /// platform, whichever error `libloading` uses there. The message does
    /// not take for granted that it is the shim which is missing.
    #[test]
    #[cfg_attr(miri, ignore = "Miri cannot load dynamic libraries")]
    fn open_failure_names_the_path() {
        let path = OsString::from("no-such-directory/no-such-pylon-cabi-shim");
        let err = unsafe { libloading::Library::new(&path) }
            .map(|_| ())
            .expect_err("a nonexistent library must not load");
        let err = open_error(&path, err);
        let message = err.to_string();
        assert!(message.contains(&format!("{path:?}")), "{message}");
        assert!(message.contains("pylon is not installed"), "{message}");
        assert!(message.contains("shim library itself"), "{message}");
        match err {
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
}
