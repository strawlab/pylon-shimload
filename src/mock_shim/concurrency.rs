//! One-shot pauses inside shim calls. The test waits for an acknowledgement
//! before exercising a competing call. Never wait with the registry locked.

use std::ffi::c_char;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use super::{Camera, ErrorOut, GrabResult, Kind, Status, state};
use crate::ffi::NodeMap;

// A deadlock safeguard only. No test relies on a timeout to establish ordering.
pub(super) const DEADLINE: Duration = Duration::from_secs(10);

pub(super) enum Wake {
    Resume,
    Stopped,
}

pub(super) struct Pause {
    entered: Sender<()>,
    wake: Sender<Wake>,
    waiting: Receiver<Wake>,
}

impl Pause {
    pub(super) fn new() -> (Self, Receiver<()>, Sender<Wake>) {
        let (entered, ready) = mpsc::channel();
        let (wake, waiting) = mpsc::channel();
        (
            Self {
                entered,
                wake: wake.clone(),
                waiting,
            },
            ready,
            wake,
        )
    }

    pub(super) fn wait(self) -> Option<Wake> {
        drop(self.wake);
        if self.entered.send(()).is_ok()
            && let Ok(reason) = self.waiting.recv_timeout(DEADLINE)
        {
            return Some(reason);
        }
        state()
            .violations
            .push("mock call was never resumed".into());
        None
    }
}

#[derive(Default)]
pub(super) struct Acquisition {
    grabbing: bool,
    remaining: i64,
    #[cfg(feature = "stream")]
    pub(super) feed: Option<super::stream::Feed>,
    waiting: Option<Sender<Wake>>,
    exposure: f64,
}

pub(super) unsafe extern "C" fn start(
    camera: *mut Camera,
    count: i64,
    _: i32,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(camera, Kind::Camera) else {
        return 1;
    };
    if object.camera.grabbing || count == 0 {
        return 3;
    }
    object.camera.grabbing = true;
    object.camera.remaining = count;
    #[cfg(feature = "stream")]
    {
        object.camera.feed = None;
    }
    0
}

pub(super) unsafe extern "C" fn stop(camera: *mut Camera, _: ErrorOut) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(camera, Kind::Camera) else {
        return 1;
    };
    #[cfg(feature = "stream")]
    if object.camera.grabbing
        && let Some(feed) = &object.camera.feed
        && feed.stop().is_err()
    {
        return 1;
    }
    object.camera.grabbing = false;
    if let Some(waiting) = object.camera.waiting.take() {
        let _ = waiting.send(Wake::Stopped);
    }
    0
}

pub(super) unsafe extern "C" fn is_grabbing(camera: *const Camera) -> i32 {
    i32::from(
        state()
            .lookup(camera, Kind::Camera)
            .is_some_and(|o| o.camera.grabbing),
    )
}

pub(super) unsafe extern "C" fn retrieve(
    camera: *mut Camera,
    result: *mut GrabResult,
    _: u32,
    _: i32,
    out: *mut i32,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(result, Kind::GrabResult) else {
        return 1;
    };
    object.image = None;
    let pause = s.pause_retrieval.take();
    let Some(object) = s.lookup(camera, Kind::Camera) else {
        return 1;
    };
    if object.camera.waiting.is_some() {
        s.violations
            .push("overlapping retrievals on one camera".into());
        return 1;
    }
    let mut grabbed = object.camera.grabbing;
    if let Some(pause) = pause {
        object.camera.waiting = Some(pause.wake.clone());
        drop(s);
        let Some(reason) = pause.wait() else { return 1 };
        s = state();
        let Some(object) = s.lookup(camera, Kind::Camera) else {
            return 1;
        };
        object.camera.waiting = None;
        grabbed = grabbed && matches!(reason, Wake::Resume);
    }
    if grabbed {
        let Some(object) = s.lookup(camera, Kind::Camera) else {
            return 1;
        };
        let acquisition = &mut object.camera;
        #[cfg(feature = "stream")]
        let image = if let Some(feed) = &mut acquisition.feed {
            match feed.take() {
                Ok(Some(image)) => Some(image),
                Ok(None) => {
                    // SAFETY: the caller provided a writable result.
                    unsafe { out.write(0) };
                    return 0;
                }
                Err(status) => return status,
            }
        } else {
            None
        };
        if acquisition.remaining > 0 {
            acquisition.remaining -= 1;
            acquisition.grabbing = acquisition.remaining != 0;
        }
        #[cfg(feature = "stream")]
        let image = image.unwrap_or_else(|| std::mem::take(&mut s.next_image));
        #[cfg(not(feature = "stream"))]
        let image = std::mem::take(&mut s.next_image);
        let Some(object) = s.lookup(result, Kind::GrabResult) else {
            return 1;
        };
        object.image = Some(image);
    }
    // SAFETY: the caller passes a writable output on every retrieval.
    unsafe { out.write(i32::from(grabbed)) };
    0
}

// The only float setting the mock supports is exposure. The map and output
// pointers are valid for the duration of the call by the shim contract.
pub(super) unsafe extern "C" fn set_exposure(
    map: *const NodeMap,
    _: *const c_char,
    _: usize,
    value: f64,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(unsafe { (*map).camera }, Kind::Camera) else {
        return 1;
    };
    object.camera.exposure = value;
    0
}

pub(super) unsafe extern "C" fn exposure(
    map: *const NodeMap,
    _: *const c_char,
    _: usize,
    out: *mut f64,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(unsafe { (*map).camera }, Kind::Camera) else {
        return 1;
    };
    unsafe { out.write(object.camera.exposure) };
    0
}
