//! The errors of this crate.

use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::sync::Arc;

use crate::EXPECTED_CABI_VERSION;
use crate::shim_api::Status;

/// Convenient result type used throughout the crate.
pub type PylonResult<T> = Result<T, PylonError>;

/// Errors returned by this crate.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum PylonError {
    /// [`crate::ShimConfig`] disabled overrides without supplying an absolute path.
    #[non_exhaustive]
    AbsoluteShimPathRequired {
        /// The supplied path, if any.
        path: Option<std::path::PathBuf>,
    },
    /// The application already installed a configuration.
    #[non_exhaustive]
    ShimConfigAlreadyInstalled {
        /// The path or library name selected by the installed configuration.
        path: OsString,
    },
    /// A load attempt has already fixed the shim selection.
    #[non_exhaustive]
    ShimLoadStarted {
        /// The path or library name used for the load attempt.
        path: OsString,
    },
    /// A feature file path cannot be passed to pylon as UTF-8.
    #[non_exhaustive]
    NonUtf8Path {
        /// The original path, without lossy conversion.
        path: std::path::PathBuf,
    },
    /// On Unix, a stream was requested outside a Tokio runtime.
    NoTokioRuntime,
    /// A shim call returned an error.
    #[non_exhaustive]
    ShimCallFailed {
        /// Logical shim operation name.
        op: &'static str,
        /// What kind of error it was.
        kind: ErrorKind,
        /// Error message returned by the shim.
        err_str: String,
    },
    /// A shim call reported success but returned invalid output.
    #[non_exhaustive]
    InvalidShimOutput {
        /// Logical shim operation name.
        op: &'static str,
        /// Description of which output invariant failed.
        detail: String,
    },
    /// The shim library could not be loaded: it was not found, or a library
    /// that it needs was not found. The second is the case when pylon is not
    /// installed, or when the installed pylon does not match the shim library.
    #[non_exhaustive]
    DlOpenFailed {
        /// The attempted shim library path.
        path: OsString,
        /// The reason given by the operating system.
        source: Arc<dyn Error + Send + Sync>,
    },
    /// A lower-level error reported while loading or validating the shim.
    ShimError(ShimError),
    /// An error of the operating system.
    Io(Arc<std::io::Error>),
    /// A synchronous retrieval or an active stream already owns this camera's results.
    RetrieveInProgress,
    /// A stream was requested while the camera was not grabbing.
    NotGrabbing,
    /// The current strategy cannot deliver images through an async stream.
    #[non_exhaustive]
    UnsupportedStreamStrategy {
        /// The strategy passed to [`start_grabbing`](crate::InstantCamera::start_grabbing).
        strategy: crate::GrabStrategy,
    },
}

impl PylonError {
    /// Returns the kind of an error that was reported by the shim, and `None`
    /// for every other error.
    ///
    /// ```no_run
    /// use pylon_shimload::{ErrorKind, GrabResult, InstantCamera, PylonResult, TimeoutHandling};
    ///
    /// /// Waits for a frame. Returns `false` if none came in time.
    /// fn wait(camera: &InstantCamera, result: &mut GrabResult) -> PylonResult<bool> {
    ///     match camera.retrieve_result(500, result, TimeoutHandling::ThrowException) {
    ///         Err(err) if err.kind() == Some(ErrorKind::Timeout) => Ok(false),
    ///         other => other,
    ///     }
    /// }
    /// ```
    pub fn kind(&self) -> Option<ErrorKind> {
        match self {
            PylonError::ShimCallFailed { kind, .. } => Some(*kind),
            _ => None,
        }
    }
}

/// What kind of error a call into pylon failed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The memory is exhausted.
    OutOfMemory,
    /// pylon refused an argument.
    InvalidArgument,
    /// The value is not in the range of the node.
    OutOfRange,
    /// The node is not readable or not writable at the moment.
    AccessDenied,
    /// The time to wait is over.
    Timeout,
    /// There is no node or property of this name, or the node has another type.
    NotFound,
    /// None of the others.
    Other,
}

impl ErrorKind {
    /// Converts a `PYLON_SHIM_*` code of the shim.
    pub(crate) fn from_status(status: Status) -> Self {
        match status {
            2 => ErrorKind::OutOfMemory,
            3 => ErrorKind::InvalidArgument,
            4 => ErrorKind::OutOfRange,
            5 => ErrorKind::AccessDenied,
            6 => ErrorKind::Timeout,
            7 => ErrorKind::NotFound,
            _ => ErrorKind::Other,
        }
    }
}

impl fmt::Display for PylonError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            PylonError::AbsoluteShimPathRequired { path } => {
                f.write_str("disabling PYLON_CABI requires an absolute shim path")?;
                if let Some(path) = path {
                    write!(f, ", got {path:?}")?;
                }
                Ok(())
            }
            PylonError::ShimConfigAlreadyInstalled { path } => {
                write!(
                    f,
                    "a shim configuration selecting {path:?} is already installed"
                )
            }
            PylonError::ShimLoadStarted { path } => {
                write!(
                    f,
                    "cannot configure the shim after attempting to load {path:?}"
                )
            }
            PylonError::NonUtf8Path { path } => write!(f, "the path {path:?} is not valid UTF-8"),
            PylonError::NoTokioRuntime => {
                f.write_str("InstantCamera::stream() requires a Tokio runtime on Unix")
            }
            PylonError::ShimCallFailed { op, err_str, .. } => write!(f, "{op} failed: {err_str}"),
            PylonError::InvalidShimOutput { op, detail } => {
                write!(f, "{op} returned an invalid result: {detail}")
            }
            PylonError::DlOpenFailed { path, source: _ } => {
                write!(
                    f,
                    "could not load the shim library {path:?}. Often pylon is not installed, or \
                     the installed pylon does not match the shim library. "
                )?;
                // Windows gives the same reason whichever library is missing.
                if cfg!(not(windows)) {
                    f.write_str("The reason given by the system then names a library of pylon. ")?;
                }
                write!(
                    f,
                    "Otherwise the shim library itself may not have been found. {HowToGetShim}"
                )
            }
            PylonError::ShimError(err) => err.fmt(f),
            PylonError::Io(err) => err.fmt(f),
            PylonError::RetrieveInProgress => {
                f.write_str("a retrieval or stream is already active on this camera")
            }
            PylonError::NotGrabbing => f.write_str("start grabbing before creating a stream"),
            PylonError::UnsupportedStreamStrategy { strategy } => {
                write!(
                    f,
                    "{strategy:?} does not support streaming. Use retrieve_result() instead"
                )
            }
        }
    }
}

impl Error for PylonError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            PylonError::DlOpenFailed { source, .. } => Some(&**source),
            // `Display` shows these two themselves, so go on with their source.
            PylonError::ShimError(err) => err.source(),
            PylonError::Io(err) => err.source(),
            _ => None,
        }
    }
}

impl From<std::io::Error> for PylonError {
    fn from(err: std::io::Error) -> PylonError {
        PylonError::Io(Arc::new(err))
    }
}

impl From<ShimError> for PylonError {
    fn from(err: ShimError) -> PylonError {
        PylonError::ShimError(err)
    }
}

/// Errors encountered while loading the C ABI shim.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ShimError {
    /// A required symbol could not be loaded from the shim.
    #[non_exhaustive]
    SymbolLoadFailed {
        /// The shim library path.
        path: OsString,
        /// The missing or invalid symbol name.
        symbol: String,
        /// The dynamic loader error string.
        err_str: String,
    },
    /// The shim returned a null API table pointer.
    #[non_exhaustive]
    NullApi {
        /// The shim library path.
        path: OsString,
    },
    /// The shim API table is smaller than this crate expects.
    #[non_exhaustive]
    ApiTableTooSmall {
        /// The shim library path.
        path: OsString,
        /// The API table size reported by the shim.
        got: u32,
        /// The minimum API table size required by this crate.
        need: u32,
        /// The shim's description of its own build, if it has one.
        build_info: Option<String>,
    },
    /// The shim lacks a function. It is an older shim of the same ABI version,
    /// or the function does not exist on this platform.
    #[non_exhaustive]
    MissingFunction {
        /// The shim library path.
        path: OsString,
        /// The name of the function.
        function: &'static str,
    },
    /// The shim ABI version does not match this crate.
    #[non_exhaustive]
    IncompatibleAbiVersion {
        /// The shim library path.
        path: OsString,
        /// The ABI version reported by the shim.
        got: u32,
        /// The ABI version required by this crate.
        need: u32,
        /// The shim's description of its own build, if it has one.
        build_info: Option<String>,
    },
}

impl fmt::Display for ShimError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let build_info = match self {
            ShimError::SymbolLoadFailed {
                path,
                symbol,
                err_str,
            } => {
                write!(f, "the library {path:?} has no usable {symbol}: {err_str}")?;
                &None
            }
            ShimError::NullApi { path } => {
                write!(f, "the shim library {path:?} returned no API table")?;
                &None
            }
            ShimError::MissingFunction { path, function } => {
                write!(f, "the shim library {path:?} has no function {function}")?;
                &None
            }
            ShimError::ApiTableTooSmall {
                path,
                got,
                need,
                build_info,
            } => {
                write!(
                    f,
                    "the API table of the shim library {path:?} has {got} bytes instead of at \
                     least {need}"
                )?;
                build_info
            }
            ShimError::IncompatibleAbiVersion {
                path,
                got,
                need,
                build_info,
            } => {
                write!(
                    f,
                    "the shim library {path:?} has ABI version {got}, but version {need} is needed"
                )?;
                build_info
            }
        };
        if let Some(build_info) = build_info {
            write!(f, " ({build_info})")?;
        }
        write!(f, ". {HowToGetShim}")
    }
}

impl Error for ShimError {}

/// The advice that ends every message about a shim that cannot be used.
struct HowToGetShim;

impl fmt::Display for HowToGetShim {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "This version of `pylon-shimload` needs a shim library of ABI version \
             {EXPECTED_CABI_VERSION}. The environment variable `PYLON_CABI` can give its path. Shim \
             libraries can be downloaded from \
             https://strawlab.org/assets/libpylon-cabi/precompiled/ or built from source."
        )
    }
}
