//! Starts pylon when it is first needed, and stops it when nothing uses it.

use std::sync::{Mutex, MutexGuard};

use crate::{PylonResult, ffi, shim_loader};

/// How many leases exist. pylon is initialized while this is not zero.
static LEASES: Mutex<usize> = Mutex::new(0);

fn lock_leases() -> MutexGuard<'static, usize> {
    LEASES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keeps pylon initialized. Everything that holds an object of pylon holds one
/// of these, and drops it after that object.
pub(crate) struct RuntimeLease(());

impl RuntimeLease {
    pub(crate) fn acquire() -> PylonResult<Self> {
        let mut leases = lock_leases();
        if *leases == 0 {
            let shim = shim_loader::shim_or_err()?;
            // SAFETY: this function has no preconditions.
            unsafe {
                ffi::check("runtime_initialize", |error| {
                    (shim.runtime_initialize)(error)
                })
            }?;
        }
        *leases += 1;
        Ok(RuntimeLease(()))
    }
}

impl Clone for RuntimeLease {
    fn clone(&self) -> Self {
        *lock_leases() += 1;
        RuntimeLease(())
    }
}

impl Drop for RuntimeLease {
    fn drop(&mut self) {
        let mut leases = lock_leases();
        *leases -= 1;
        if *leases == 0 {
            // SAFETY: this was the last lease, so no object of pylon exists.
            unsafe { (shim_loader::shim().runtime_terminate)() };
        }
    }
}

/// Returns the version of pylon, which need not be initialized for this.
pub(crate) fn runtime_version() -> PylonResult<crate::PylonVersion> {
    let shim = shim_loader::shim_or_err()?;
    let (mut major, mut minor, mut subminor, mut build) = (0, 0, 0, 0);
    // SAFETY: all four can be written to.
    unsafe {
        ffi::check("get_version", |error| {
            (shim.get_version)(&mut major, &mut minor, &mut subminor, &mut build, error)
        })
    }?;
    Ok(crate::PylonVersion {
        major,
        minor,
        subminor,
        build,
    })
}

/// Keeps the Pylon runtime alive for explicit lifecycle management.
///
/// Obtained via [`crate::runtime::init`]; see that function's documentation
/// for when this type is needed.
#[must_use = "keep the guard in scope to keep the runtime initialized"]
pub struct RuntimeGuard {
    _lease: RuntimeLease,
}

impl RuntimeGuard {
    pub(crate) fn new() -> PylonResult<Self> {
        Ok(Self {
            _lease: RuntimeLease::acquire()?,
        })
    }
}
