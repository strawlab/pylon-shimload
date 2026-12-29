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
//!
//! # Threads
//!
//! | Type                                 | `Send` | `Sync` |
//! | ------------------------------------ | ------ | ------ |
//! | [`runtime::RuntimeGuard`]             | yes    | yes    |
//! | [`InstantCamera`]                    | yes    | yes    |
//! | `GrabStream` (feature `stream`)      | yes    | no     |
//! | [`DeviceInfo`]                       | yes    | yes    |
//! | [`GrabResult`]                       | yes    | no     |
//! | [`NodeMap`] and the types of nodes   | no     | no     |
//!
//! An [`InstantCamera`] can be used by several threads at the same time, without
//! a mutex. One thread can wait for images while another one changes settings:
//!
//! ```no_run
//! # use pylon_shimload::{GrabOptions, GrabResult, PylonResult, TimeoutHandling, create_first_device};
//! # fn main() -> PylonResult<()> {
//! let camera = create_first_device()?;
//! camera.open()?;
//! camera.start_grabbing(&GrabOptions::default().count(100))?;
//! std::thread::scope(|scope| {
//!     scope.spawn(|| -> PylonResult<()> {
//!         let mut result = GrabResult::new()?;
//!         while camera.retrieve_result(1000, &mut result, TimeoutHandling::ThrowException)? {
//!             println!("{}", result.block_id()?);
//!         }
//!         Ok(())
//!     });
//!     camera.node_map().float_node("ExposureTime").set_value(2000.0)
//! })
//! # }
//! ```
//!
//! All public types implement `Unpin`. Formatting a handle with `Debug` does
//! not call pylon, lock the handle, or read image data.
//!
//! Each camera can have one synchronous retrieval or one active stream at
//! a time. See [`InstantCamera::retrieve_result`]. Other threads can change
//! settings between two node operations, such as setting a selector and
//! then its value.
//!
//! To use a node in another thread, make it there: it is only a name.

// Only these modules may use `unsafe`. The calls into the shim are in `ffi`.
// On docs.rs, show which feature an item needs.
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(unsafe_code, missing_debug_implementations)]

use std::sync::{Arc, Mutex};

pub use error::{ErrorKind, PylonError, PylonResult, ShimError};
#[cfg(unix)]
use ffi::WaitFor;
use ffi::{CameraHandle, Handle, Object, op};
pub use node::{BooleanNode, CommandNode, EnumNode, FloatNode, IntegerNode, NodeMap, StringNode};
use runtime_impl::RuntimeLease;

mod error;
#[allow(unsafe_code)]
mod ffi;
#[cfg(test)]
#[allow(unsafe_code)]
mod mock_shim;
mod node;
#[allow(unsafe_code)]
mod runtime_impl;
#[allow(unsafe_code)]
mod shim_api;
#[allow(unsafe_code)]
mod shim_loader;

#[cfg(feature = "stream")]
mod stream;
#[cfg(feature = "stream")]
pub use stream::GrabStream;

// Before changing this, read docs/breaking-changes.md: it has the policy for
// ABI versions and lists the changes that are waiting for the next one.
pub(crate) const EXPECTED_CABI_VERSION: u32 = 2;

// =========================================================================
// Public enums
// =========================================================================

/// How timeout conditions are reported by grab operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeoutHandling {
    /// Return `Ok(false)` when the timeout expires.
    Return,
    /// Convert the timeout into an error reported by Pylon.
    ThrowException,
}

/// Buffer handling strategy used while grabbing.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GrabStrategy {
    /// Deliver every image in order.
    OneByOne,
    /// Keep only the most recent image.
    LatestImageOnly,
    /// Keep a rolling set of recent images.
    LatestImages,
    /// Wait for the next image that arrives after the call.
    /// Use [`InstantCamera::retrieve_result`] with a nonzero timeout.
    /// This strategy does not support async streaming.
    UpcomingImage,
}

/// Which names [`name_by_pixel_type()`] uses.
///
/// The Standard Feature Naming Convention (SFNC) of GenICam says what the
/// parameters of a camera and their values are called. Version 2.0 renamed some
/// pixel formats.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SfncVersion {
    /// The names from before version 2.0, for example `RGB8Packed`. Older Basler
    /// GigE cameras use them.
    Pre2_0,
    /// The names since version 2.0, for example `RGB8`. Newer Basler cameras use
    /// them, such as the ace 2.
    V2_0,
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
/// teardown. The runtime is terminated at the moment when the last handle or
/// [`runtime::RuntimeGuard`] is dropped.
pub mod runtime {
    use crate::PylonResult;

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
    /// * Decide when the runtime is terminated.
    ///
    /// The guard releases its hold on the runtime when dropped; if it is the
    /// last holder, the runtime is terminated at that point.
    pub fn init() -> PylonResult<RuntimeGuard> {
        RuntimeGuard::new()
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
///
/// This loads the shim, but does not initialize the runtime.
pub fn version() -> PylonResult<PylonVersion> {
    runtime_impl::runtime_version()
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
    /// against, its target platform and its source revision.
    ///
    /// The pylon version in this string is the one the shim was compiled
    /// with. For the pylon runtime actually in use, see [`version`].
    pub build_info: String,
}

impl ShimInfo {
    /// Returns one field of [`build_info`](Self::build_info), for example
    /// `"pylon-sdk"`, `"source"` or `"compiler"`. The README lists all fields.
    pub fn build_info_field(&self, name: &str) -> Option<&str> {
        let mut fields = self.build_info.split(' ');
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
/// Giving the same path again succeeds even after the shim is loaded.
///
/// # Errors
///
/// The default stays unchanged on error.
///
/// - [`PylonError::DefaultShimPathAlreadySet`] if a different default was given.
/// - [`PylonError::ShimAlreadyLoaded`] if the shim was loaded before a default was given.
///
/// # Example
///
/// ```no_run
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let exe = std::env::current_exe()?;
/// pylon_shimload::set_default_shim_path(exe.with_file_name("libpylon-cabi.so.2"))?;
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
    let runtime = RuntimeLease::acquire()?;
    Ok(ffi::enumerate_devices()?
        .into_iter()
        .map(|handle| DeviceInfo {
            handle: Arc::new(Mutex::new(handle)),
            _runtime: runtime.clone(),
        })
        .collect())
}

/// Creates the first available camera device.
pub fn create_first_device() -> PylonResult<InstantCamera> {
    let runtime = RuntimeLease::acquire()?;
    let handle = ffi::create(op!(create_first_device))?;
    Ok(InstantCamera::new(runtime, handle))
}

/// Creates a camera handle from previously discovered device info.
pub fn create_device(device_info: &DeviceInfo) -> PylonResult<InstantCamera> {
    let runtime = RuntimeLease::acquire()?;
    let handle = device_info.lock().get_object(op!(create_device))?;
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
/// Returns an error if no camera answers.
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
    let runtime = RuntimeLease::acquire()?;
    let handle = ffi::create_device_by_ip(ip)?;
    Ok(InstantCamera::new(runtime, handle))
}

/// Returns pylon's name for a [pixel type](GrabResult::pixel_type), for example
/// `Mono8`. It is empty if pylon does not know the type.
///
/// Do not use the name to set the node `PixelFormat` of a camera. The camera's
/// own name can be another one.
///
/// # Example
///
/// ```no_run
/// use pylon_shimload::{SfncVersion, name_by_pixel_type};
/// # fn main() -> pylon_shimload::PylonResult<()> {
/// assert_eq!(name_by_pixel_type(0x02180014, SfncVersion::V2_0)?, "RGB8");
/// assert_eq!(name_by_pixel_type(0x02180014, SfncVersion::Pre2_0)?, "RGB8Packed");
/// # Ok(())
/// # }
/// ```
pub fn name_by_pixel_type(pixel_type: u32, sfnc_version: SfncVersion) -> PylonResult<String> {
    ffi::name_by_pixel_type(pixel_type, sfnc_version)
}

// Formatting a native handle must work even when pylon is unavailable or
// another thread holds a lock. Keep addresses and image data private.
macro_rules! opaque_debug {
    ($($name:ident),*) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

use runtime::RuntimeGuard;
opaque_debug!(InstantCamera, DeviceInfo, GrabResult, RuntimeGuard);

// -------------------------------------------------------------------------
// InstantCamera
// -------------------------------------------------------------------------

/// Camera handle used to open, configure, and grab from a device.
///
/// Several threads can use it at the same time, see
/// [Threads](crate#threads).
pub struct InstantCamera {
    handle: CameraHandle,
    /// Serialize starts and consumer selection. Never held across a blocking wait.
    #[cfg(feature = "stream")]
    grab: Mutex<stream::GrabState>,
    /// Kept last so that runtime lease outlives native pointer drops.
    _runtime: RuntimeLease,
}

impl InstantCamera {
    fn new(runtime: RuntimeLease, handle: Handle<ffi::Camera>) -> Self {
        InstantCamera {
            handle: handle.into(),
            #[cfg(feature = "stream")]
            grab: Mutex::default(),
            _runtime: runtime,
        }
    }

    /// Returns metadata for the attached device.
    pub fn device_info(&self) -> PylonResult<DeviceInfo> {
        Ok(DeviceInfo {
            handle: Arc::new(Mutex::new(
                self.handle.get_object(op!(camera_get_device_info))?,
            )),
            _runtime: self._runtime.clone(),
        })
    }

    /// Opens the camera.
    pub fn open(&self) -> PylonResult<()> {
        self.handle.call(op!(camera_open))
    }

    /// Returns whether the camera is open.
    pub fn is_open(&self) -> PylonResult<bool> {
        Ok(self.handle.get(op!(camera_is_open))? != 0)
    }

    /// Closes the camera.
    pub fn close(&self) -> PylonResult<()> {
        self.handle.call(op!(camera_close))
    }

    /// Starts grabbing using the supplied options.
    pub fn start_grabbing(&self, options: &GrabOptions) -> PylonResult<()> {
        #[cfg(feature = "stream")]
        let mut grab = self.lock_grab();
        let strategy = options.strategy.unwrap_or(GrabStrategy::OneByOne);
        self.handle
            .start_grabbing(options.count.map_or(-1, i64::from), strategy)?;
        #[cfg(feature = "stream")]
        {
            *grab = stream::GrabState::new(strategy);
        }
        Ok(())
    }

    /// Stops any active grab operation.
    pub fn stop_grabbing(&self) -> PylonResult<()> {
        self.handle.call(op!(camera_stop_grabbing))
    }

    /// Returns `true` while the camera is actively grabbing.
    #[must_use]
    pub fn is_grabbing(&self) -> bool {
        self.handle.is_grabbing()
    }

    /// Waits for the next grab result.
    ///
    /// Returns `Ok(true)` when a result was retrieved.
    /// Returns `Ok(false)` if the camera is not grabbing, or if the timeout
    /// expires and `timeout_handling` is [`TimeoutHandling::Return`].
    ///
    /// The old content of `grab_result` is released when the call reaches pylon.
    /// If another retrieval or a stream is active, the call returns
    /// [`PylonError::RetrieveInProgress`] and leaves `grab_result` unchanged.
    ///
    /// # Errors
    ///
    /// With [`TimeoutHandling::ThrowException`], a timeout returns an error
    /// of kind [`ErrorKind::Timeout`].
    ///
    /// A timeout only says that no result came in time. An unplugged
    /// camera can cause a timeout too, or another error. To find out, call
    /// [`is_camera_device_removed`](Self::is_camera_device_removed). It can take a few
    /// seconds until pylon notices.
    pub fn retrieve_result(
        &self,
        timeout_ms: u32,
        grab_result: &mut GrabResult,
        timeout_handling: TimeoutHandling,
    ) -> PylonResult<bool> {
        #[cfg(feature = "stream")]
        let retrieval = self.synchronous_retrieval()?;
        #[cfg(not(feature = "stream"))]
        let retrieval = self.handle.try_retrieval()?;
        retrieval.retrieve_result(timeout_ms, &mut grab_result.handle, timeout_handling)
    }

    /// Returns whether pylon noticed that the camera was unplugged, or cannot be
    /// reached any more. It can do so only while the camera is open, and may notice it
    /// some time after the first error.
    pub fn is_camera_device_removed(&self) -> PylonResult<bool> {
        Ok(self.handle.get(op!(camera_is_camera_device_removed))? != 0)
    }

    /// Returns a file descriptor that is readable while a grab result is
    /// available, for use with `poll()` and the like. Do not read from it.
    ///
    /// Each call returns a new file descriptor, which stays valid after the
    /// camera is dropped.
    #[cfg(unix)]
    pub fn grab_result_fd(&self) -> PylonResult<std::os::fd::OwnedFd> {
        self.handle.wait_object(WaitFor::GrabResult)?.dup_fd()
    }
}

// =========================================================================
// GrabOptions
// =========================================================================

/// Options passed to [`InstantCamera::start_grabbing`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[must_use = "pass the options to InstantCamera::start_grabbing"]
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
// GrabResult
// =========================================================================

/// Reusable container for a single grab result.
pub struct GrabResult {
    handle: Handle<ffi::GrabResult>,
    /// Kept last so that runtime lease outlives native pointer drops.
    _runtime: RuntimeLease,
}

impl GrabResult {
    /// Allocates an empty grab result.
    ///
    /// Initializes the Pylon runtime if needed. The grab result keeps the
    /// runtime alive, so it can be used after its camera was dropped.
    pub fn new() -> PylonResult<Self> {
        // This also loads the shim, and returns an error if that fails.
        let runtime = RuntimeLease::acquire()?;
        Ok(GrabResult {
            handle: ffi::create(op!(grab_result_new))?,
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
    /// Borrows the image bytes without copying, excluding trailing padding and chunk data.
    ///
    /// Includes [row padding](Self::padding_x). Padding bytes are initialized,
    /// but their values are unspecified and may come from an earlier image.
    ///
    /// Returns an error for an empty result or a failed grab. For a failed grab,
    /// see [`error_code`](Self::error_code) and [`error_description`](Self::error_description).
    ///
    /// The grab result cannot be used for the next image while this is borrowed:
    ///
    /// ```compile_fail,E0502
    /// # use pylon_shimload::{GrabResult, InstantCamera, PylonResult, TimeoutHandling};
    /// # fn f(camera: &InstantCamera, result: &mut GrabResult) -> PylonResult<()> {
    /// let image = result.buffer()?;
    /// camera.retrieve_result(1000, result, TimeoutHandling::ThrowException)?;
    /// println!("{}", image[0]); // error: cannot borrow `*result` as mutable
    /// # Ok(())
    /// # }
    /// ```
    pub fn buffer(&self) -> PylonResult<&[u8]> {
        self.handle.buffer()
    }
    /// Returns the payload size in bytes, which includes chunk data.
    pub fn payload_size(&self) -> PylonResult<usize> {
        self.handle.get(op!(grab_result_payload_size))
    }
    /// Returns the size in bytes of the allocated buffer, which can be larger
    /// than what the camera sent.
    pub fn buffer_size(&self) -> PylonResult<usize> {
        self.handle.get(op!(grab_result_buffer_size))
    }
    /// Returns the pixel type of this image, as pylon's `EPixelType`.
    ///
    /// The values are those of the GenICam Pixel Format Naming Convention, for
    /// example `0x01080001` for Mono8, except for some types of pylon's own.
    /// [`name_by_pixel_type()`] gives the name.
    ///
    /// The node `PixelFormat` of the camera has what the camera is set to now,
    /// which can differ from what this image was taken with.
    pub fn pixel_type(&self) -> PylonResult<u32> {
        self.handle.get(op!(grab_result_pixel_type))
    }
    /// Returns how many images were skipped before this one, because of a
    /// [`GrabStrategy`] that does not deliver all of them.
    ///
    /// Images that were lost because no buffer was free are not counted.
    pub fn number_of_skipped_images(&self) -> PylonResult<i64> {
        self.handle.get(op!(grab_result_number_of_skipped_images))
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
    /// pylon 7.3 gives the right timestamp. This was seen with several
    /// a2A1920-51gcBAS with the firmware versions 2.4.0 and 2.4.2, and may be
    /// different with other cameras or firmware versions.
    pub fn time_stamp(&self) -> PylonResult<u64> {
        self.handle.get(op!(grab_result_time_stamp))
    }
    /// Returns the image stride in bytes.
    ///
    /// Returns an error if the rows of the image are not a whole number of bytes
    /// apart, as can be the case for packed pixel types.
    pub fn stride(&self) -> PylonResult<usize> {
        self.handle.get(op!(grab_result_stride))
    }
    /// Returns the image size in bytes.
    pub fn image_size(&self) -> PylonResult<usize> {
        self.handle.get(op!(grab_result_image_size))
    }
}

// =========================================================================
// DeviceInfo
// =========================================================================

/// Immutable information about a discovered device. Clones share the same
/// device information and keep the runtime alive independently.
#[derive(Clone)]
pub struct DeviceInfo {
    /// Shared by all clones.
    handle: Arc<Mutex<Handle<ffi::DeviceInfo>>>,
    /// Kept last so that runtime lease outlives native pointer drops.
    _runtime: RuntimeLease,
}

impl DeviceInfo {
    fn lock(&self) -> std::sync::MutexGuard<'_, Handle<ffi::DeviceInfo>> {
        self.handle.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the device model name.
    pub fn model_name(&self) -> PylonResult<String> {
        self.property_value("ModelName")
    }

    /// Returns the available property names.
    pub fn property_names(&self) -> PylonResult<Vec<String>> {
        self.lock().property_names()
    }

    /// Returns the value for a single property.
    pub fn property_value(&self, name: &str) -> PylonResult<String> {
        self.lock().property_value(name)
    }
}
