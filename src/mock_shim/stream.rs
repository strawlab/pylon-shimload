//! Manually queued results for the real GrabStream. A camera switches to
//! manual delivery when the first wait object is requested for a grab.

use std::collections::VecDeque;
use std::sync::Arc;

use super::{Camera, ErrorOut, Image, Kind, Status, state};
use crate::InstantCamera;
use crate::ffi::{Object, WaitObject};

pub(super) struct Feed {
    queue: VecDeque<Result<Image, Status>>,
    ready: Arc<Signal>,
    stopped: Arc<Signal>,
}

impl Feed {
    fn new() -> std::io::Result<Self> {
        Ok(Self {
            queue: VecDeque::new(),
            ready: Arc::new(Signal::new()?),
            stopped: Arc::new(Signal::new()?),
        })
    }

    pub(super) fn take(&mut self) -> Result<Option<Image>, Status> {
        let item = self.queue.pop_front();
        if item.is_some() && self.queue.is_empty() {
            self.ready.clear().map_err(|_| 1)?;
        }
        item.transpose()
    }

    pub(super) fn stop(&self) -> std::io::Result<()> {
        self.stopped.set()
    }
}

pub(super) fn deliver(camera: &InstantCamera, item: Result<Image, Status>) {
    let mut s = state();
    let object = s.lookup(camera.handle.as_ptr(), Kind::Camera).unwrap();
    let feed = object.camera.feed.as_mut().unwrap();
    feed.queue.push_back(item);
    // One signal can cover several queued items.
    if feed.queue.len() == 1 {
        feed.ready.set().unwrap();
    }
}

pub(super) unsafe extern "C" fn get(
    camera: *const Camera,
    which: i32,
    out: *mut *mut WaitObject,
    _: ErrorOut,
) -> Status {
    let mut s = state();
    let Some(object) = s.lookup(camera, Kind::Camera) else {
        return 1;
    };
    if object.camera.feed.is_none() {
        let Ok(feed) = Feed::new() else { return 1 };
        object.camera.feed = Some(feed);
    }
    let Some(feed) = &object.camera.feed else {
        return 1;
    };
    let signal = match which {
        0 => feed.ready.clone(),
        1 => feed.stopped.clone(),
        _ => return 3,
    };
    let Some(ptr) = s.create(Kind::WaitObject) else {
        return 2;
    };
    let Some(wait) = s.lookup(ptr, Kind::WaitObject) else {
        return 1;
    };
    wait.signal = Some(signal);
    // SAFETY: the caller provided a writable pointer for the new handle.
    unsafe { out.write(ptr) };
    0
}

pub(super) unsafe extern "C" fn destroy(ptr: *mut WaitObject) {
    state().destroy(ptr, Kind::WaitObject);
}

fn signal(ptr: *const WaitObject) -> Option<Arc<Signal>> {
    state().lookup(ptr, Kind::WaitObject)?.signal.clone()
}

#[cfg(unix)]
use std::os::unix::net::UnixStream;

#[cfg(unix)]
pub(super) struct Signal {
    reader: UnixStream,
    writer: UnixStream,
}

#[cfg(unix)]
impl Signal {
    fn new() -> std::io::Result<Self> {
        let (reader, writer) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        writer.set_nonblocking(true)?;
        Ok(Self { reader, writer })
    }

    fn set(&self) -> std::io::Result<()> {
        use std::io::Write;
        (&self.writer).write_all(&[1])
    }

    fn clear(&self) -> std::io::Result<()> {
        use std::io::Read;
        (&self.reader).read_exact(&mut [0])
    }
}

#[cfg(unix)]
pub(super) unsafe extern "C" fn dup_fd(
    ptr: *const WaitObject,
    out: *mut i32,
    _: ErrorOut,
) -> Status {
    use std::os::fd::IntoRawFd;
    let Some(signal) = signal(ptr) else { return 1 };
    let Ok(reader) = signal.reader.try_clone() else {
        return 1;
    };
    // SAFETY: ownership of the duplicate passes to the caller.
    unsafe { out.write(reader.into_raw_fd()) };
    0
}

#[cfg(windows)]
#[derive(Default)]
pub(super) struct Signal {
    ready: std::sync::Mutex<bool>,
    changed: std::sync::Condvar,
}

#[cfg(windows)]
impl Signal {
    fn new() -> std::io::Result<Self> {
        Ok(Self::default())
    }

    fn set(&self) -> std::io::Result<()> {
        *self.ready.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
        Ok(())
    }

    fn clear(&self) -> std::io::Result<()> {
        *self.ready.lock().unwrap_or_else(|e| e.into_inner()) = false;
        Ok(())
    }
}

#[cfg(windows)]
pub(super) unsafe extern "C" fn wait(
    ptr: *const WaitObject,
    ms: u32,
    out: *mut i32,
    _: ErrorOut,
) -> Status {
    // The registry lock must be released before the worker goes to sleep.
    let Some(signal) = signal(ptr) else { return 1 };
    let ready = signal.ready.lock().unwrap_or_else(|e| e.into_inner());
    let timeout = std::time::Duration::from_millis(ms.into());
    let (ready, _) = signal
        .changed
        .wait_timeout_while(ready, timeout, |ready| !*ready)
        .unwrap_or_else(|e| e.into_inner());
    // SAFETY: the caller provided a writable result.
    unsafe { out.write(i32::from(*ready)) };
    0
}
