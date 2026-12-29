//! Grab results as an async stream.

use std::cell::Cell;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, MutexGuard, Weak};
use std::task::{Context, Poll, ready};

use tokio_stream::Stream;

use crate::{
    GrabResult, GrabStrategy, InstantCamera, PylonError, PylonResult, TimeoutHandling, ffi,
};

/// Only the active stream holds a strong reference. A successful start
/// replaces this state, so even an unpolled old stream loses its claim.
#[derive(Default)]
pub(super) struct GrabState {
    strategy: Option<GrabStrategy>,
    owner: Weak<()>,
}

impl GrabState {
    pub(super) fn new(strategy: GrabStrategy) -> Self {
        Self {
            strategy: Some(strategy),
            owner: Weak::new(),
        }
    }
}

/// A stream of the grab results of a camera, made by [`InstantCamera::stream`].
///
/// It ends when the camera is no longer grabbing: after the last image of
/// [`GrabOptions::count`](crate::GrabOptions::count), or when
/// [`InstantCamera::stop_grabbing`] was called. It also ends after an error. Once
/// it has ended it gives nothing more, so make a new one for the next grab.
///
/// A stream never retrieves images from a later grab, even if it wasn't
/// polled between stopping and restarting. Dropping it does not stop the grab.
///
/// The stream can move between threads. Poll it from one task at a time.
/// Canceling a pending `next()` leaves the stream active.
#[must_use = "poll the stream to receive grab results"]
pub struct GrabStream<'camera> {
    camera: &'camera InstantCamera,
    active: Option<Active>,
    // Keep the thread contract independent of the platform's Signal type.
    _not_sync: PhantomData<Cell<()>>,
}

impl std::fmt::Debug for GrabStream<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrabStream")
            .field("ended", &self.active.is_none())
            .finish_non_exhaustive()
    }
}

struct Active {
    owner: Arc<()>,
    signal: Signal,
}

impl InstantCamera {
    pub(super) fn lock_grab(&self) -> MutexGuard<'_, GrabState> {
        self.grab.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn synchronous_retrieval(&self) -> PylonResult<ffi::Retrieval<'_>> {
        let grab = self.lock_grab();
        if grab.owner.upgrade().is_some() && self.is_grabbing() {
            return Err(PylonError::RetrieveInProgress);
        }
        // Reserve the call before unlocking, so stream() cannot race us.
        self.handle.try_retrieval()
    }

    /// Returns the grab results as a stream. Call this after
    /// [`start_grabbing`](Self::start_grabbing).
    ///
    /// The stream has exclusive access to this grab's results, even between
    /// polls. Drop it to switch to [`retrieve_result`](Self::retrieve_result)
    /// or another stream. Other threads can still change settings or stop
    /// the grab. A failed image is an item with [`GrabResult::grab_succeeded`]
    /// returning false. A retrieval error is returned once and ends the stream.
    ///
    /// ```no_run
    /// use pylon_shimload::{GrabOptions, PylonResult, create_first_device};
    /// use tokio_stream::StreamExt;
    ///
    /// # async fn f() -> PylonResult<()> {
    /// let camera = create_first_device()?;
    /// camera.open()?;
    /// camera.start_grabbing(&GrabOptions::default().count(10))?;
    /// let mut stream = camera.stream()?;
    /// while let Some(result) = stream.next().await {
    ///     let result = result?;
    ///     if result.grab_succeeded()? {
    ///         println!("{:?}", result.buffer()?.first());
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Timeouts and unplugged cameras
    ///
    /// The stream waits for the next image without a time limit. When the camera is
    /// unplugged, the stream may return an error, but it can also go on waiting, for
    /// example with a GigE camera. To limit the wait, put a timeout around it. No image
    /// is lost when a wait is canceled. Pylon can take a few seconds to notice that a
    /// camera is gone, so check again after each timeout:
    ///
    /// ```no_run
    /// use pylon_shimload::{GrabStream, InstantCamera, PylonResult};
    /// use std::time::Duration;
    /// use tokio::time::{error::Elapsed, timeout};
    /// use tokio_stream::StreamExt;
    ///
    /// # async fn f(camera: &InstantCamera, mut stream: GrabStream<'_>) -> PylonResult<()> {
    /// loop {
    ///     match timeout(Duration::from_secs(1), stream.next()).await {
    ///         Ok(Some(result)) => println!("{} pixels wide", result?.width()?),
    ///         Ok(None) => break, // no longer grabbing
    ///         Err(Elapsed { .. }) if camera.is_camera_device_removed()? => break,
    ///         Err(Elapsed { .. }) => {} // no image yet
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// - [`PylonError::NotGrabbing`] if the camera is not grabbing.
    /// - [`PylonError::RetrieveInProgress`] if a retrieval or stream is active.
    /// - [`PylonError::UnsupportedStreamStrategy`] for [`GrabStrategy::UpcomingImage`].
    ///   That strategy needs a blocking retrieval to keep a buffer queued.
    /// - [`PylonError::NoTokioRuntime`] on Unix if called outside a Tokio runtime.
    ///
    /// # Panics
    ///
    /// Panics if the tokio runtime was built without
    /// [`enable_io`](tokio::runtime::Builder::enable_io), except on Windows.
    pub fn stream(&self) -> PylonResult<GrabStream<'_>> {
        let mut grab = self.lock_grab();
        // A final synchronous retrieval could end the grab. Exclude it
        // before checking the camera or acquiring the wait objects.
        let _reservation = self.handle.try_retrieval()?;
        if !self.is_grabbing() {
            return Err(PylonError::NotGrabbing);
        }
        if grab.owner.upgrade().is_some() {
            return Err(PylonError::RetrieveInProgress);
        }
        if let Some(strategy @ GrabStrategy::UpcomingImage) = grab.strategy {
            return Err(PylonError::UnsupportedStreamStrategy { strategy });
        }
        let signal = Signal::new(self)?;
        let owner = Arc::new(());
        grab.owner = Arc::downgrade(&owner);
        Ok(GrabStream {
            camera: self,
            active: Some(Active { owner, signal }),
            _not_sync: PhantomData,
        })
    }
}

impl Active {
    fn poll_result(
        &mut self,
        camera: &InstantCamera,
        cx: &mut Context<'_>,
    ) -> Poll<PylonResult<Option<GrabResult>>> {
        let mut result = GrabResult::new()?;
        loop {
            // Check ownership and retrieve under the same lock as start_grabbing.
            // A stop and a new start can both happen between polls.
            let grab = camera.lock_grab();
            if grab.owner.as_ptr() != Arc::as_ptr(&self.owner) || !camera.is_grabbing() {
                return Poll::Ready(Ok(None));
            }
            // One signal can cover several results. Check before every wait.
            if camera.handle.try_retrieval()?.retrieve_result(
                0,
                &mut result.handle,
                TimeoutHandling::Return,
            )? {
                return Poll::Ready(Ok(Some(result)));
            }
            if !camera.is_grabbing() {
                return Poll::Ready(Ok(None));
            }
            drop(grab);
            ready!(self.signal.poll(cx))?;
        }
    }
}

impl Stream for GrabStream<'_> {
    type Item = PylonResult<GrabResult>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let Some(active) = &mut this.active else {
            return Poll::Ready(None);
        };
        let item = ready!(active.poll_result(this.camera, cx)).transpose();
        if !matches!(item, Some(Ok(_))) {
            // Release wait objects and the reservation even if the caller
            // keeps the finished stream around.
            this.active = None;
        }
        Poll::Ready(item)
    }
}

#[cfg(unix)]
use fd::Signal;
#[cfg(windows)]
use thread::Signal;

/// Lets tokio watch the file descriptors of pylon's wait objects.
#[cfg(unix)]
mod fd {
    use std::os::fd::OwnedFd;
    use std::task::{Context, Poll};

    use tokio::io::unix::AsyncFd;

    use crate::ffi::{self, WaitFor};
    use crate::{InstantCamera, PylonError, PylonResult};

    pub(super) struct Signal {
        grab_result: AsyncFd<OwnedFd>,
        /// Grabbing can be stopped elsewhere, and then no result comes.
        grab_stop: AsyncFd<OwnedFd>,
    }

    impl Signal {
        pub(super) fn new(camera: &InstantCamera) -> PylonResult<Self> {
            if tokio::runtime::Handle::try_current().is_err() {
                return Err(PylonError::NoTokioRuntime);
            }
            let watch = |what| ffi::watch(camera.handle.wait_object(what)?.dup_fd()?);
            Ok(Signal {
                grab_result: watch(WaitFor::GrabResult)?,
                grab_stop: watch(WaitFor::GrabStop)?,
            })
        }

        /// Is ready if there was a signal since the last call that was ready.
        pub(super) fn poll(&mut self, cx: &mut Context<'_>) -> Poll<PylonResult<()>> {
            for fd in [&self.grab_result, &self.grab_stop] {
                if let Poll::Ready(guard) = fd.poll_read_ready(cx) {
                    guard?.clear_ready();
                    return Poll::Ready(Ok(()));
                }
            }
            Poll::Pending
        }
    }
}

/// Waits in a thread, as tokio cannot watch the handle of a wait object.
#[cfg(windows)]
mod thread {
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};
    use std::thread::JoinHandle;

    use crate::ffi::WaitFor;
    use crate::{InstantCamera, PylonResult};

    /// The longest wait. This is also how long it can take to notice that
    /// grabbing was stopped, and to drop the stream.
    const WAIT_MS: u32 = 50;

    pub(super) struct Signal {
        /// The task to wake after the current wait. If there is none, the thread
        /// is waiting for a request.
        waker: Arc<Mutex<Option<Waker>>>,
        /// Asks the thread to wait once. It ends when this is dropped.
        requests: Option<Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl Signal {
        pub(super) fn new(camera: &InstantCamera) -> PylonResult<Self> {
            let grab_result = camera.handle.wait_object(WaitFor::GrabResult)?;
            // The thread goes on if the stream is leaked with `mem::forget()`, so
            // it needs a lease of its own.
            let runtime = camera._runtime.clone();
            let waker = Arc::new(Mutex::new(None::<Waker>));
            let (requests, receiver) = channel();
            let thread = std::thread::Builder::new()
                .name("pylon-stream".to_string())
                .spawn({
                    let waker = waker.clone();
                    move || {
                        // Dropped in this order.
                        let (_runtime, grab_result) = (runtime, grab_result);
                        while receiver.recv().is_ok() {
                            if grab_result.wait(WAIT_MS).is_err() {
                                std::thread::sleep(std::time::Duration::from_millis(
                                    WAIT_MS.into(),
                                ));
                            }
                            let waker = waker.lock().unwrap_or_else(|e| e.into_inner()).take();
                            if let Some(waker) = waker {
                                waker.wake();
                            }
                        }
                    }
                })?;
            Ok(Signal {
                waker,
                requests: Some(requests),
                thread: Some(thread),
            })
        }

        /// Is never ready, but wakes the task when it should look again.
        pub(super) fn poll(&mut self, cx: &mut Context<'_>) -> Poll<PylonResult<()>> {
            let mut waker = self.waker.lock().unwrap_or_else(|e| e.into_inner());
            let is_waiting = waker.replace(cx.waker().clone()).is_some();
            if !is_waiting && let Some(requests) = &self.requests {
                // The thread ends only after `requests` is dropped.
                let _ = requests.send(());
            }
            Poll::Pending
        }
    }

    impl Drop for Signal {
        fn drop(&mut self) {
            self.requests = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}
