//! Runtime-loaded Rust bindings for Basler Pylon cameras.
//!
//! This crate loads a C ABI shim library at runtime. The shim library links
//! against the Pylon C++ SDK. This allows the crate to be used without linking
//! to the Pylon library at compile time, and also allows it to be used with
//! different versions of the Pylon library without recompilation.
//!
//! The shim that is loaded is the one named by the `PYLON_CABI` environment
//! variable, or else the one the program gave to [`set_default_shim_path`], or
//! else the platform's default library name, looked up in the standard library
//! locations.

// Only these modules may use `unsafe`. The calls into the shim are in `ffi`.
#![deny(unsafe_code)]

use std::ffi::c_int;

use ffi::{Handle, Object, op};
use stale::{Epoch, Tied};

#[allow(unsafe_code)]
mod ffi;
#[allow(unsafe_code)]
mod runtime_impl;
#[allow(unsafe_code)]
mod shim_loader;
mod stale;

#[cfg(all(not(target_os = "windows"), feature = "stream"))]
mod stream_unix;

#[cfg(feature = "stream")]
use std::cell::RefCell;

#[cfg(all(target_os = "windows", feature = "stream"))]
use std::thread::JoinHandle;

#[cfg(all(target_os = "windows", feature = "stream"))]
mod stream_windows;

// Before changing this, read docs/breaking-changes.md: it has the policy for
// ABI versions and lists the changes that are waiting for the next one.
pub(crate) const EXPECTED_CABI_VERSION: u32 = 1;

// =========================================================================
// Error type
// =========================================================================

/// Errors returned by this crate.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum PylonError {
    /// A general error message produced by this crate.
    Msg(String),
    /// A shim call returned an error string.
    ShimCallFailed {
        /// Logical shim operation name.
        op: &'static str,
        /// Rust callsite where the failing shim function was invoked.
        callsite: String,
        /// Error message returned by the shim.
        err_str: String,
    },
    /// A shim call reported success but returned invalid output.
    InvalidShimOutput {
        /// Logical shim operation name.
        op: &'static str,
        /// Description of which output invariant failed.
        detail: String,
    },
    /// The shim library could not be opened.
    DlOpenFailed {
        /// The attempted shim library path.
        path: std::ffi::OsString,
        source: String,
    },
    /// A lower-level error reported while loading or validating the shim.
    ShimError(ShimError),
    /// A parameter node was used after the node map it belongs to was
    /// destroyed: its camera was dropped, or its grab result was dropped or
    /// used for another image. See [`NodeMap`].
    StaleNode,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
/// Errors encountered while loading the C ABI shim.
pub enum ShimError {
    /// A required symbol could not be loaded from the shim.
    SymbolLoadFailed {
        /// The shim library path.
        path: std::ffi::OsString,
        /// The missing or invalid symbol name.
        symbol: String,
        /// The dynamic loader error string.
        err_str: String,
    },
    /// The shim returned a null API table pointer.
    NullApi {
        /// The shim library path.
        path: std::ffi::OsString,
    },
    /// The shim API table is smaller than this crate expects.
    ApiTableTooSmall {
        /// The shim library path.
        path: std::ffi::OsString,
        /// The API table size reported by the shim.
        got: u32,
        /// The minimum API table size required by this crate.
        need: u32,
    },
    /// The shim ABI version does not match this crate.
    IncompatibleAbiVersion {
        /// The shim library path.
        path: std::ffi::OsString,
        /// The ABI version reported by the shim.
        got: u32,
        /// The ABI version required by this crate.
        need: u32,
    },
}

impl PylonError {
    fn new(msg: String) -> Self {
        PylonError::Msg(msg)
    }
}

impl From<std::str::Utf8Error> for PylonError {
    fn from(_: std::str::Utf8Error) -> PylonError {
        PylonError::new("Cannot convert C++ string to UTF-8".to_string())
    }
}

impl From<std::io::Error> for PylonError {
    fn from(orig: std::io::Error) -> PylonError {
        PylonError::new(orig.to_string())
    }
}

impl std::fmt::Display for PylonError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            PylonError::Msg(msg) => write!(f, "PylonError({})", msg),
            PylonError::ShimCallFailed {
                op,
                callsite,
                err_str,
            } => write!(
                f,
                "PylonError(ShimCallFailed {op} at {callsite}: {err_str})"
            ),
            PylonError::InvalidShimOutput { op, detail } => {
                write!(f, "PylonError(InvalidShimOutput {op}: {detail})")
            }
            PylonError::DlOpenFailed { path, source } => write!(
                f,
                "There was a problem opening the `libpylon-cabi` shim library. The path was specified \
                as {path:?}. You can force a specific path \
                to the shim library using the `PYLON_CABI` environment variable. Shim libraries can \
                be downloaded from https://strawlab.org/assets/libpylon-cabi/precompiled/ or built \
                from source. You need v{EXPECTED_CABI_VERSION} of the shim library for this version of `pylon-shimload`.\
                \n\nThe source of the error was:\n\n\
                {source}"
            ),
            PylonError::ShimError(err) => write!(f, "PylonError(ShimError: {err:?})"),
            PylonError::StaleNode => write!(
                f,
                "PylonError(StaleNode: this node can no longer be used, because its camera was \
                dropped, or its grab result was dropped or used for another image)"
            ),
        }
    }
}

impl std::error::Error for PylonError {}

/// Convenient result type used throughout the crate.
pub type PylonResult<T> = Result<T, PylonError>;

// =========================================================================
// Public enums
// =========================================================================

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// How timeout conditions are reported by grab operations.
pub enum TimeoutHandling {
    /// Return `Ok(false)` when the timeout expires.
    Return = 0,
    /// Convert the timeout into an error reported by Pylon.
    ThrowException = 1,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Buffer handling strategy used while grabbing.
pub enum GrabStrategy {
    /// Deliver every image in order.
    OneByOne = 0,
    /// Keep only the most recent image.
    LatestImageOnly = 1,
    /// Keep a rolling set of recent images.
    LatestImages = 2,
    /// Wait for the next image that arrives after the call.
    UpcomingImage = 3,
}

// =========================================================================
// Public types
// =========================================================================

/// Pylon runtime lifecycle management.
///
/// Most callers do not need this module — the runtime initializes
/// automatically on the first call to [`enumerate_devices`],
/// [`create_first_device`], [`create_device`], or [`GrabResult::new`], and
/// shuts down when the last [`InstantCamera`], [`DeviceInfo`] or
/// [`GrabResult`] is dropped.
///
/// Use this module when you need explicit control: early initialization,
/// keeping the runtime alive between handle lifetimes, or deterministic
/// teardown.
pub mod runtime {
    use crate::{PylonResult, PylonVersion, runtime_impl};

    /// Keeps the Pylon runtime alive for explicit lifecycle management.
    ///
    /// Most callers do not need this type.  The runtime is initialized
    /// automatically on the first call to [`crate::enumerate_devices`],
    /// [`crate::create_first_device`], [`crate::create_device`], or
    /// [`crate::GrabResult::new`], and is kept alive as long as any
    /// [`crate::InstantCamera`], [`crate::DeviceInfo`] or
    /// [`crate::GrabResult`] remains in scope.
    ///
    /// Obtain one via [`init`].
    pub use crate::runtime_impl::RuntimeGuard;

    /// Explicitly initializes the Pylon runtime and returns a guard that
    /// keeps it alive until dropped.
    ///
    /// Calling this is **not required** before normal use — the runtime
    /// initializes automatically on the first call to
    /// [`crate::enumerate_devices`], [`crate::create_first_device`], or
    /// [`crate::create_device`].
    ///
    /// Use `runtime::init()` when you need to:
    /// * Detect a missing Pylon installation at startup, before opening any
    ///   camera.
    /// * Keep the runtime alive across a window where no camera handles
    ///   exist.
    /// * Drive deterministic teardown via [`shutdown`].
    ///
    /// The guard releases its hold on the runtime when dropped; if it is the
    /// last holder, the runtime is terminated at that point.
    pub fn init() -> PylonResult<RuntimeGuard> {
        RuntimeGuard::new()
    }

    /// Returns the version of the loaded Pylon runtime.
    ///
    /// Initializes the runtime if it has not been initialized yet.
    pub fn version() -> PylonResult<PylonVersion> {
        runtime_impl::runtime_version()
    }

    /// Explicitly terminates the Pylon runtime.
    ///
    /// Returns an error if any [`crate::InstantCamera`], [`crate::DeviceInfo`],
    /// [`crate::GrabResult`] or [`RuntimeGuard`] is still alive.  Intended for
    /// use alongside
    /// [`init`] when deterministic teardown is required.
    ///
    /// Under normal usage the runtime terminates automatically when the last
    /// handle is dropped, so calling this is not necessary.
    pub fn shutdown() -> PylonResult<()> {
        runtime_impl::shutdown()
    }
}

/// The version of this crate, for example "0.1.3".
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Pylon version information.
///
/// This is the version of the pylon C++ libraries, as pylon reports it. Since pylon
/// 7.5.0, it is not the version of the pylon Software Suite: the releases 26.10.1 and
/// 26.11.2 both report 12.5.2. Pylon has no function that tells the version of the
/// release.
///
/// ```no_run
/// # fn main() -> pylon_shimload::PylonResult<()> {
/// let version = pylon_shimload::version()?;
/// if (version.major, version.minor) < (12, 5) {
///     println!("pylon {version} is older than the one of release 26.10");
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PylonVersion {
    /// Major version number.
    pub major: u32,
    /// Minor version number.
    pub minor: u32,
    /// Patch-level version number.
    pub subminor: u32,
    /// Build number.
    pub build: u32,
}

impl std::fmt::Display for PylonVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let PylonVersion {
            major,
            minor,
            subminor,
            build,
        } = self;
        write!(f, "{major}.{minor}.{subminor}.{build}")
    }
}

/// Returns the version of the loaded Pylon runtime.
pub fn version() -> Result<PylonVersion, PylonError> {
    runtime::version()
}

/// Information about the loaded C ABI shim library.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ShimInfo {
    /// The path or library name the shim was loaded with. This is the value of
    /// the `PYLON_CABI` environment variable if it was set, or else the path
    /// given to [`set_default_shim_path`], or else the platform's default
    /// library name.
    pub path: std::ffi::OsString,
    /// The ABI version reported by the shim.
    pub abi_version: u32,
    /// The shim's description of its own build: the pylon SDK it was compiled
    /// against, its target platform and its source revision. `None` for shims
    /// built before this was added.
    ///
    /// The pylon version in this string is the one the shim was compiled
    /// with. For the pylon runtime actually in use, see [`version`].
    pub build_info: Option<String>,
}

impl ShimInfo {
    /// Returns one field of [`build_info`](Self::build_info), for example
    /// `"pylon-sdk"`, `"source"` or `"compiler"`. The README lists all fields.
    pub fn build_info_field(&self, name: &str) -> Option<&str> {
        let mut fields = self.build_info.as_deref()?.split(' ');
        fields.find_map(|field| field.strip_prefix(name)?.strip_prefix('='))
    }
}

/// Sets the shim library to load if the `PYLON_CABI` environment variable is
/// not set.
///
/// This is for programs that come with their own copy of the shim. The shim is
/// the one named by `PYLON_CABI`, or else the one at `path`, or else the
/// platform's default library name. If `PYLON_CABI` or `path` names a library
/// that cannot be loaded, that is an error, and the next one is not tried.
///
/// Give an absolute path. As with `PYLON_CABI`, a bare file name is looked up
/// in the system's library locations and not in the current directory.
///
/// The shim is loaded when it is first needed, so call this before anything
/// else in this crate except [`shim_path`]. It does not load the shim or check
/// that `path` exists.
///
/// # Errors
///
/// Returns an error, and changes nothing, if
///
/// - the shim is already loaded, whichever path it was loaded from; or
/// - a different path was already given.
///
/// Giving the same path again is not an error, even after the shim is loaded.
///
/// # Example
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let exe = std::env::current_exe()?;
/// pylon_shimload::set_default_shim_path(exe.with_file_name("libpylon-cabi.so"))?;
/// println!("{:?}", pylon_shimload::version()?);
/// # Ok(())
/// # }
/// ```
pub fn set_default_shim_path(path: impl Into<std::ffi::OsString>) -> PylonResult<()> {
    shim_loader::set_default_path(path.into())
}

/// Returns the path or library name of the shim, without loading it.
///
/// If the shim is loaded, this is what it was loaded with, as in
/// [`ShimInfo::path`]. Otherwise it is what would be loaded now, by the rule
/// described at [`set_default_shim_path`]. The library may not exist, and a
/// bare library name is returned as such and not as the file the system would
/// find for it.
pub fn shim_path() -> std::ffi::OsString {
    shim_loader::shim_path()
}

/// Returns information about the loaded C ABI shim library.
///
/// Loads the shim if it has not been loaded yet, but does not initialize the
/// Pylon runtime.
pub fn shim_info() -> PylonResult<ShimInfo> {
    let shim = shim_loader::shim_or_err()?;
    Ok(ShimInfo {
        path: shim.path.clone(),
        abi_version: shim.abi_version,
        build_info: shim.build_info.clone(),
    })
}

/// Enumerates all currently available camera devices.
pub fn enumerate_devices() -> PylonResult<Vec<DeviceInfo>> {
    let runtime = runtime_impl::acquire_runtime()?;
    Ok(ffi::enumerate_devices()?
        .into_iter()
        .map(|handle| DeviceInfo {
            handle,
            runtime: runtime.clone(),
        })
        .collect())
}

/// Creates the first available camera device.
pub fn create_first_device() -> PylonResult<InstantCamera> {
    let runtime = runtime_impl::acquire_runtime()?;
    let handle = ffi::create(op!(tl_factory_create_first_device))?;
    Ok(InstantCamera::new(runtime, handle))
}

/// Creates a camera handle from previously discovered device info.
pub fn create_device(device_info: &DeviceInfo) -> PylonResult<InstantCamera> {
    let runtime = runtime_impl::acquire_runtime()?;
    let handle = device_info
        .handle
        .get_object(op!(tl_factory_create_device))?;
    Ok(InstantCamera::new(runtime, handle))
}

/// Creates a camera handle for the GigE camera with this IP address.
///
/// The camera is asked directly. [`enumerate_devices`] and the functions that
/// use its result find only the cameras that answer a broadcast, which are those
/// in the local networks of this computer. This function also finds one behind a
/// router or in a VPN.
///
/// The computer needs a route to the camera, and the camera one back: set its
/// gateway. Firewalls must let the images through, which the camera sends by UDP
/// to a port that pylon chooses.
///
/// This needs a recent pylon. With 26.11 it works; with 7.3 the camera is found but no
/// images come.
///
/// This takes one to two seconds, also if there is no camera.
///
/// # Errors
///
/// Returns an error if no camera answers, and
/// [`ShimError::SymbolLoadFailed`] if the shim was built before version 0.1.3 of
/// this crate.
///
/// # Example
///
/// ```no_run
/// # fn main() -> pylon_shimload::PylonResult<()> {
/// let camera = pylon_shimload::create_device_by_ip([192, 168, 1, 2].into())?;
/// camera.open()?;
/// # Ok(())
/// # }
/// ```
pub fn create_device_by_ip(ip: std::net::Ipv4Addr) -> PylonResult<InstantCamera> {
    let runtime = runtime_impl::acquire_runtime()?;
    let handle = ffi::create_device_by_ip(ip)?;
    Ok(InstantCamera::new(runtime, handle))
}

// -------------------------------------------------------------------------
// InstantCamera
// -------------------------------------------------------------------------

/// Camera handle used to open, configure, and grab from a device.
pub struct InstantCamera {
    /// Ends when the camera is dropped, for the nodes of its node maps.
    epoch: Epoch,
    /// Before `handle`, so that tokio stops watching the file descriptor before
    /// the camera closes it.
    #[cfg(all(not(target_os = "windows"), feature = "stream"))]
    pub(crate) fd: RefCell<Option<tokio::io::unix::AsyncFd<std::os::unix::io::RawFd>>>,
    handle: Handle<ffi::Camera>,
    #[cfg(all(target_os = "windows", feature = "stream"))]
    pub(crate) wait_thread: RefCell<Option<JoinHandle<()>>>,
    /// Kept last so that runtime lease outlives native pointer drops.
    _runtime: runtime_impl::RuntimeLease,
}

impl InstantCamera {
    fn new(runtime: runtime_impl::RuntimeLease, handle: Handle<ffi::Camera>) -> Self {
        InstantCamera {
            epoch: Epoch::new(),
            handle,
            _runtime: runtime,
            #[cfg(all(not(target_os = "windows"), feature = "stream"))]
            fd: RefCell::new(None),
            #[cfg(all(target_os = "windows", feature = "stream"))]
            wait_thread: RefCell::new(None),
        }
    }

    /// Returns metadata for the attached device.
    pub fn device_info(&self) -> PylonResult<DeviceInfo> {
        Ok(DeviceInfo {
            handle: self
                .handle
                .get_object(op!(instant_camera_get_device_info))?,
            runtime: self._runtime.clone(),
        })
    }

    /// Opens the camera.
    pub fn open(&self) -> PylonResult<()> {
        self.handle.call(op!(instant_camera_open))
    }

    /// Returns whether the camera is open.
    pub fn is_open(&self) -> PylonResult<bool> {
        Ok(self.handle.get(op!(instant_camera_is_open))? != 0)
    }

    /// Closes the camera.
    pub fn close(&self) -> PylonResult<()> {
        self.handle.call(op!(instant_camera_close))
    }

    /// Starts grabbing using the supplied options.
    pub fn start_grabbing(&self, options: &GrabOptions) -> PylonResult<()> {
        {
            // We assign the wait-object fd here for using it in the stream.
            #[cfg(all(not(target_os = "windows"), feature = "stream"))]
            {
                if tokio::runtime::Handle::try_current().is_ok() {
                    // The last grab may have ended by itself. The file descriptor is
                    // the same one and cannot be watched twice.
                    self.fd.replace(None);
                    self.fd.replace(Some(tokio::io::unix::AsyncFd::new(
                        self.get_grab_result_fd()?,
                    )?));
                }
            }

            match (options.count, options.strategy) {
                (Some(count), Some(strategy)) => self.handle.call_with2(
                    op!(instant_camera_start_grabbing_with_count_and_strategy),
                    count,
                    strategy as c_int,
                ),
                (Some(count), None) => self
                    .handle
                    .call_with(op!(instant_camera_start_grabbing_with_count), count),
                (None, Some(strategy)) => self.handle.call_with(
                    op!(instant_camera_start_grabbing_with_strategy),
                    strategy as c_int,
                ),
                (None, None) => self.handle.call(op!(instant_camera_start_grabbing)),
            }
        }
    }

    /// Stops any active grab operation.
    pub fn stop_grabbing(&self) -> PylonResult<()> {
        {
            self.handle.call(op!(instant_camera_stop_grabbing))?;
            #[cfg(all(not(target_os = "windows"), feature = "stream"))]
            self.fd.replace(None);
            #[cfg(all(target_os = "windows", feature = "stream"))]
            self.wait_thread.replace(None);
            Ok(())
        }
    }

    /// Returns `true` while the camera is actively grabbing.
    pub fn is_grabbing(&self) -> bool {
        self.handle.is_grabbing()
    }

    /// Waits for the next grab result.
    ///
    /// Returns `Ok(true)` when a result was retrieved.
    ///
    /// The old content of `grab_result` is released in every case. Nodes of
    /// its chunk data node map can no longer be used after this, see
    /// [`NodeMap`].
    pub fn retrieve_result(
        &self,
        timeout_ms: u32,
        grab_result: &mut GrabResult,
        timeout_handling: TimeoutHandling,
    ) -> PylonResult<bool> {
        // The old result and its chunk data node map are released, also if
        // no new result is retrieved.
        grab_result.epoch.end();
        self.handle.retrieve_result(
            timeout_ms,
            &mut grab_result.handle,
            timeout_handling as c_int,
        )
    }

    #[cfg(all(not(target_os = "windows"), feature = "stream"))]
    /// Returns the wait-object file descriptor used by the `stream` feature.
    pub fn get_grab_result_fd(&self) -> PylonResult<std::os::unix::io::RawFd> {
        self.handle.get(op!(instant_camera_wait_object_fd))
    }

    #[cfg(all(target_os = "windows", feature = "stream"))]
    pub(crate) fn get_grab_result_wait_object(&self) -> PylonResult<WaitObject> {
        Ok(WaitObject(
            self.handle.get_object(op!(instant_camera_wait_object))?,
        ))
    }
}

impl Drop for InstantCamera {
    fn drop(&mut self) {
        // The fields are dropped after this, and with them the node maps.
        self.epoch.end();
    }
}

// --- NodeMap ---------------------------------------------------------------

/// Borrowed GenICam node map tied to the lifetime of its parent object.
///
/// # Lifetime of nodes
///
/// A node map cannot outlive the camera or grab result it belongs to. The
/// nodes that it returns ([`IntegerNode`] and the others) can, because they
/// do not borrow from it. Such a node is of no use any more: all of its
/// methods that access the parameter return [`PylonError::StaleNode`]. A
/// node becomes stale when
///
/// - the camera it came from is dropped; or
/// - for a node of [`GrabResult::chunk_data_node_map`], the grab result is
///   dropped or passed to [`InstantCamera::retrieve_result`] again.
///
/// Closing the camera does not make a node stale. While the camera is closed,
/// the node returns the error that pylon reports.
///
/// The next breaking release of this crate will give the node types a
/// lifetime, so that the compiler refuses a node that outlives its node map.
/// Code that does not keep nodes for longer than that will not need to change.
pub struct NodeMap<'parent> {
    raw: &'parent ffi::NodeMap,
    /// The epoch of the parent, to which the nodes are tied.
    epoch: &'parent Epoch,
}

impl InstantCamera {
    /// Returns the camera node map.
    pub fn node_map<'a>(&'a self) -> PylonResult<NodeMap<'a>> {
        Ok(NodeMap {
            epoch: &self.epoch,
            raw: self.handle.get_ref(op!(instant_camera_get_node_map))?,
        })
    }
    /// Returns the transport-layer node map.
    pub fn tl_node_map<'a>(&'a self) -> PylonResult<NodeMap<'a>> {
        Ok(NodeMap {
            epoch: &self.epoch,
            raw: self.handle.get_ref(op!(instant_camera_get_tl_node_map))?,
        })
    }
    /// Returns the stream-grabber node map.
    pub fn stream_grabber_node_map<'a>(&'a self) -> PylonResult<NodeMap<'a>> {
        Ok(NodeMap {
            epoch: &self.epoch,
            raw: self
                .handle
                .get_ref(op!(instant_camera_get_stream_grabber_node_map))?,
        })
    }
    /// Returns the event-grabber node map.
    pub fn event_grabber_node_map<'a>(&'a self) -> PylonResult<NodeMap<'a>> {
        Ok(NodeMap {
            epoch: &self.epoch,
            raw: self
                .handle
                .get_ref(op!(instant_camera_get_event_grabber_node_map))?,
        })
    }
    /// Returns the instant-camera node map.
    pub fn instant_camera_node_map<'a>(&'a self) -> PylonResult<NodeMap<'a>> {
        Ok(NodeMap {
            epoch: &self.epoch,
            raw: self
                .handle
                .get_ref(op!(instant_camera_get_instant_camera_node_map))?,
        })
    }
}

impl<'parent> NodeMap<'parent> {
    /// Loads feature settings from a file.
    pub fn load<P: AsRef<std::path::Path>>(&self, path: P, validate: bool) -> PylonResult<()> {
        self.raw
            .load(op!(node_map_load), &path_to_string(path)?, validate)
    }
    /// Saves feature settings to a file, in the format described at
    /// [`save_to_string`](Self::save_to_string).
    pub fn save<P: AsRef<std::path::Path>>(&self, path: P) -> PylonResult<()> {
        self.raw.save(&path_to_string(path)?)
    }
    /// Loads feature settings from a serialized string.
    pub fn load_from_string(&self, features: String, validate: bool) -> PylonResult<()> {
        self.raw
            .load(op!(node_map_load_from_string), &features, validate)
    }
    /// Serializes the node map into a string.
    ///
    /// The format is that of pylon's `.pfs` files and depends on the version of
    /// pylon. Pylon 7.3 writes the name and the value of a feature, separated by a
    /// tab. Pylon 26.11 writes the selectors that the value belongs to in between:
    ///
    /// ```text
    /// TriggerMode\t{TriggerSelector=FrameBurstStart}\tOff
    /// ```
    ///
    /// where `\t` is a tab.
    pub fn save_to_string(&self) -> PylonResult<String> {
        self.raw.get_string(op!(node_map_save_to_string))
    }

    /// Returns a boolean node by name.
    pub fn boolean_node(&self, name: &str) -> PylonResult<BooleanNode> {
        Ok(BooleanNode {
            name: name.to_string(),
            handle: self.epoch.tie(
                self.raw
                    .get_object_by_name(op!(node_map_get_boolean_parameter), name)?,
            ),
        })
    }
    /// Returns an integer node by name.
    pub fn integer_node(&self, name: &str) -> PylonResult<IntegerNode> {
        Ok(IntegerNode {
            name: name.to_string(),
            handle: self.epoch.tie(
                self.raw
                    .get_object_by_name(op!(node_map_get_integer_parameter), name)?,
            ),
        })
    }
    /// Returns a floating-point node by name.
    pub fn float_node(&self, name: &str) -> PylonResult<FloatNode> {
        Ok(FloatNode {
            name: name.to_string(),
            handle: self.epoch.tie(
                self.raw
                    .get_object_by_name(op!(node_map_get_float_parameter), name)?,
            ),
        })
    }
    /// Returns an enum node by name.
    pub fn enum_node(&self, name: &str) -> PylonResult<EnumNode> {
        Ok(EnumNode {
            name: name.to_string(),
            handle: self.epoch.tie(
                self.raw
                    .get_object_by_name(op!(node_map_get_enum_parameter), name)?,
            ),
        })
    }
    /// Returns a command node by name.
    pub fn command_node(&self, name: &str) -> PylonResult<CommandNode> {
        Ok(CommandNode {
            name: name.to_string(),
            handle: self.epoch.tie(
                self.raw
                    .get_object_by_name(op!(node_map_get_command_parameter), name)?,
            ),
        })
    }
}

// =========================================================================
// GrabOptions
// =========================================================================

#[derive(Default)]
/// Options passed to [`InstantCamera::start_grabbing`].
pub struct GrabOptions {
    count: Option<u32>,
    strategy: Option<GrabStrategy>,
}

impl GrabOptions {
    /// Limits the grab to a fixed number of images.
    pub fn count(self, count: u32) -> GrabOptions {
        Self {
            count: Some(count),
            ..self
        }
    }
    /// Selects the buffer handling strategy.
    pub fn strategy(self, strategy: GrabStrategy) -> GrabOptions {
        Self {
            strategy: Some(strategy),
            ..self
        }
    }
}

// =========================================================================
// Parameter nodes
// =========================================================================

/// Boolean-valued GenICam parameter.
///
/// A node that is kept for longer than the camera or grab result it came from
/// can no longer be used, see [`NodeMap`].
pub struct BooleanNode {
    name: String,
    handle: Tied<Handle<ffi::BooleanParameter>>,
}

impl BooleanNode {
    /// Returns the node name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the current value.
    pub fn value(&self) -> PylonResult<bool> {
        Ok(self.handle.live()?.get(op!(boolean_node_get_value))? != 0)
    }
    /// Sets the current value.
    pub fn set_value(&mut self, value: bool) -> PylonResult<()> {
        self.handle
            .live()?
            .call_with(op!(boolean_node_set_value), value.into())
    }
}

/// Integer-valued GenICam parameter.
///
/// A node that is kept for longer than the camera or grab result it came from
/// can no longer be used, see [`NodeMap`].
pub struct IntegerNode {
    name: String,
    handle: Tied<Handle<ffi::IntegerParameter>>,
}

impl IntegerNode {
    /// Returns the node name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the engineering unit string.
    pub fn unit(&self) -> PylonResult<String> {
        self.handle.live()?.get_string(op!(integer_node_get_unit))
    }
    /// Returns the current value.
    pub fn value(&self) -> PylonResult<i64> {
        self.handle.live()?.get(op!(integer_node_get_value))
    }
    /// Returns the minimum allowed value.
    pub fn min(&self) -> PylonResult<i64> {
        self.handle.live()?.get(op!(integer_node_get_min))
    }
    /// Returns the maximum allowed value.
    pub fn max(&self) -> PylonResult<i64> {
        self.handle.live()?.get(op!(integer_node_get_max))
    }
    /// Sets the current value.
    pub fn set_value(&mut self, value: i64) -> PylonResult<()> {
        self.handle
            .live()?
            .call_with(op!(integer_node_set_value), value)
    }
}

/// Floating-point GenICam parameter.
///
/// A node that is kept for longer than the camera or grab result it came from
/// can no longer be used, see [`NodeMap`].
pub struct FloatNode {
    name: String,
    handle: Tied<Handle<ffi::FloatParameter>>,
}

impl FloatNode {
    /// Returns the node name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the engineering unit string.
    pub fn unit(&self) -> PylonResult<String> {
        self.handle.live()?.get_string(op!(float_node_get_unit))
    }
    /// Returns the current value.
    pub fn value(&self) -> PylonResult<f64> {
        self.handle.live()?.get(op!(float_node_get_value))
    }
    /// Returns the minimum allowed value.
    pub fn min(&self) -> PylonResult<f64> {
        self.handle.live()?.get(op!(float_node_get_min))
    }
    /// Returns the maximum allowed value.
    pub fn max(&self) -> PylonResult<f64> {
        self.handle.live()?.get(op!(float_node_get_max))
    }
    /// Sets the current value.
    pub fn set_value(&mut self, value: f64) -> PylonResult<()> {
        self.handle
            .live()?
            .call_with(op!(float_node_set_value), value)
    }
}

/// Enum-valued GenICam parameter.
///
/// A node that is kept for longer than the camera or grab result it came from
/// can no longer be used, see [`NodeMap`].
pub struct EnumNode {
    name: String,
    handle: Tied<Handle<ffi::EnumParameter>>,
}

impl EnumNode {
    /// Returns the node name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the currently selected entry.
    pub fn value(&self) -> PylonResult<String> {
        self.handle.live()?.get_string(op!(enum_node_get_value))
    }
    /// Returns the values currently accepted by the node.
    pub fn settable_values(&self) -> PylonResult<Vec<String>> {
        self.handle.live()?.get_strings(
            op!(enum_node_settable_values),
            op!(enum_node_free_settable_values),
        )
    }
    /// Selects a new enum entry by name.
    pub fn set_value(&mut self, value: &str) -> PylonResult<()> {
        self.handle
            .live()?
            .call_with_str(op!(enum_node_set_value), value)
    }
}

/// Command-like GenICam parameter.
///
/// A node that is kept for longer than the camera or grab result it came from
/// can no longer be used, see [`NodeMap`].
pub struct CommandNode {
    name: String,
    handle: Tied<Handle<ffi::CommandParameter>>,
}

impl CommandNode {
    /// Returns the node name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Executes the command.
    pub fn execute(&self, verify: bool) -> PylonResult<()> {
        self.handle
            .live()?
            .call_with(op!(command_node_execute), verify.into())
    }
}

// =========================================================================
// GrabResult
// =========================================================================

/// Reusable container for a single grab result.
pub struct GrabResult {
    /// Ends when the result is dropped or reused, for the nodes of its chunk
    /// data node map.
    epoch: Epoch,
    handle: Handle<ffi::GrabResult>,
    /// Kept last so that runtime lease outlives native pointer drops.
    _runtime: runtime_impl::RuntimeLease,
}

impl GrabResult {
    /// Allocates an empty grab result.
    ///
    /// Initializes the Pylon runtime if needed. The grab result keeps the
    /// runtime alive, so it can be used after its camera was dropped.
    pub fn new() -> PylonResult<Self> {
        // This also loads the shim, and returns an error if that fails.
        let runtime = runtime_impl::acquire_runtime()?;
        Ok(GrabResult {
            epoch: Epoch::new(),
            handle: ffi::create(op!(new_grab_result_ptr))?,
            _runtime: runtime,
        })
    }

    /// Returns whether the grab completed successfully.
    pub fn grab_succeeded(&self) -> PylonResult<bool> {
        Ok(self.handle.get(op!(grab_result_grab_succeeded))? != 0)
    }
    /// Returns the failure message for an unsuccessful grab.
    pub fn error_description(&self) -> PylonResult<String> {
        self.handle.get_string(op!(grab_result_error_description))
    }
    /// Returns the camera-specific error code for an unsuccessful grab.
    pub fn error_code(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_error_code))
    }
    /// Returns the image width in pixels.
    pub fn width(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_width))
    }
    /// Returns the image height in pixels.
    pub fn height(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_height))
    }
    /// Returns the horizontal image offset.
    pub fn offset_x(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_offset_x))
    }
    /// Returns the vertical image offset.
    pub fn offset_y(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_offset_y))
    }
    /// Returns the horizontal padding in bytes.
    pub fn padding_x(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_padding_x))
    }
    /// Returns the vertical padding in bytes.
    pub fn padding_y(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_padding_y))
    }
    /// Returns the image buffer.
    pub fn buffer(&self) -> PylonResult<&[u8]> {
        self.handle.buffer()
    }
    /// Returns the payload size in bytes.
    pub fn payload_size(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_payload_size))
    }
    /// Returns the image size in bytes, as [`image_size`](Self::image_size) does,
    /// and not the size of the allocated buffer.
    pub fn buffer_size(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_buffer_size))
    }
    /// Returns the block identifier.
    ///
    /// `u64::MAX` means that there is no valid one.
    pub fn block_id(&self) -> PylonResult<u64> {
        self.handle.get(op!(grab_result_block_id))
    }
    /// Returns the camera timestamp, in ticks of the camera.
    ///
    /// 0 means that there is none, as with cameras that do not have timestamps.
    ///
    /// Pylon 26.11.2 also gives 0 while the chunk mode of the camera is on, where
    /// pylon 7.3 gives the right timestamp. This was seen with an a2A1920-51gcBAS
    /// with firmware version 2.4.0 and may be different with other cameras or
    /// firmware versions.
    pub fn time_stamp(&self) -> PylonResult<u64> {
        self.handle.get(op!(grab_result_time_stamp))
    }
    /// Returns the image stride in bytes.
    pub fn stride(&self) -> PylonResult<usize> {
        self.handle.get(op!(grab_result_stride))
    }
    /// Returns the image size in bytes.
    pub fn image_size(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_image_size))
    }
    /// Returns the chunk-data node map for this result.
    pub fn chunk_data_node_map(&self) -> PylonResult<NodeMap<'_>> {
        Ok(NodeMap {
            epoch: &self.epoch,
            raw: self
                .handle
                .get_ref(op!(grab_result_get_chunk_data_node_map))?,
        })
    }
}

impl Drop for GrabResult {
    fn drop(&mut self) {
        // The fields are dropped after this, and with them the node map.
        self.epoch.end();
    }
}

// =========================================================================
// DeviceInfo
// =========================================================================

/// Immutable information about a discovered device.
pub struct DeviceInfo {
    handle: Handle<ffi::DeviceInfo>,
    runtime: runtime_impl::RuntimeLease,
}

impl Clone for DeviceInfo {
    fn clone(&self) -> DeviceInfo {
        DeviceInfo {
            handle: self
                .handle
                .get_object(op!(device_info_clone))
                .expect("device_info_clone should not fail"),
            runtime: self.runtime.clone(),
        }
    }
}

impl DeviceInfo {
    /// Returns the device model name.
    pub fn model_name(&self) -> PylonResult<String> {
        self.handle.get_string(op!(device_info_get_model_name))
    }
}

/// Shared access to name/value device properties.
pub trait HasProperties {
    /// Returns the available property names.
    fn property_names(&self) -> PylonResult<Vec<String>>;

    /// Returns the value for a single property.
    fn property_value(&self, name: &str) -> PylonResult<String>;
}

impl HasProperties for DeviceInfo {
    fn property_names(&self) -> PylonResult<Vec<String>> {
        self.handle.get_strings(
            op!(device_info_get_property_names),
            op!(device_info_free_property_names),
        )
    }

    fn property_value(&self, name: &str) -> PylonResult<String> {
        self.handle
            .get_string_by_name(op!(device_info_get_property_value), name)
    }
}

// =========================================================================
// WaitObject (Windows stream)
// =========================================================================

#[cfg(all(target_os = "windows", feature = "stream"))]
pub struct WaitObject(Handle<ffi::WaitObject>);

#[cfg(all(target_os = "windows", feature = "stream"))]
impl WaitObject {
    pub fn wait(&self, timeout: u64) -> PylonResult<bool> {
        self.0.wait(timeout)
    }
}

// =========================================================================
// Helpers
// =========================================================================

fn path_to_string<P: AsRef<std::path::Path>>(path: P) -> PylonResult<String> {
    match path.as_ref().to_str() {
        Some(filename) => Ok(filename.into()),
        None => Err(PylonError::new("Cannot convert path to UTF-8".to_string())),
    }
}
