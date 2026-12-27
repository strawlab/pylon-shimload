//! Grab results as an async stream.

use std::pin::Pin;
use std::task::{Context, Poll, ready};

use tokio_stream::Stream;

use crate::{GrabResult, InstantCamera, PylonResult, TimeoutHandling};

/// A stream of the grab results of a camera, made by [`InstantCamera::stream`].
///
/// It ends when the camera is no longer grabbing: after the last image of
/// [`GrabOptions::count`](crate::GrabOptions::count), or when
/// [`InstantCamera::stop_grabbing`] was called. It also ends after an error. Once
/// it has ended it gives nothing more, so make a new one for the next grab.
///
/// A stream never retrieves images from a later grab, even if it wasn't
/// polled between stopping and restarting. Dropping it does not stop the grab.
pub struct GrabStream<'camera> {
    camera: &'camera InstantCamera,
    generation: u64,
    signal: Signal,
    ended: bool,
}

impl InstantCamera {
    pub(super) fn lock_generation(&self) -> std::sync::MutexGuard<'_, u64> {
        self.generation.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the grab results as a stream. Call this after
    /// [`start_grabbing`](Self::start_grabbing).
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
    ///     println!("{:?}", result?.buffer()?.first());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Except on Windows, this has to be called in a tokio runtime, and returns
    /// an error if there is none.
    ///
    /// # Panics
    ///
    /// Panics if the tokio runtime was built without
    /// [`enable_io`](tokio::runtime::Builder::enable_io), except on Windows.
    pub fn stream(&self) -> PylonResult<GrabStream<'_>> {
        let generation = self.lock_generation();
        Ok(GrabStream {
            camera: self,
            generation: *generation,
            signal: Signal::new(self)?,
            ended: false,
        })
    }
}

impl GrabStream<'_> {
    /// Returns `None` if the camera is not grabbing.
    fn poll_result(&mut self, cx: &mut Context<'_>) -> Poll<PylonResult<Option<GrabResult>>> {
        let mut result = GrabResult::new()?;
        loop {
            // A stop and a new start can both happen between polls. Keep
            // start_grabbing from changing the grab until retrieval finishes.
            let generation = self.camera.lock_generation();
            if self.generation != *generation {
                return Poll::Ready(Ok(None));
            }
            // Look for a result before every wait, because a signal is given only
            // once for several of them.
            if self
                .camera
                .retrieve_result(0, &mut result, TimeoutHandling::Return)?
            {
                return Poll::Ready(Ok(Some(result)));
            }
            if !self.camera.is_grabbing() {
                return Poll::Ready(Ok(None));
            }
            drop(generation);
            ready!(self.signal.poll(cx))?;
        }
    }
}

impl Stream for GrabStream<'_> {
    type Item = PylonResult<GrabResult>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.ended {
            return Poll::Ready(None);
        }
        let item = ready!(self.poll_result(cx)).transpose();
        self.ended = !matches!(item, Some(Ok(_)));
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
                return Err(PylonError::Msg(
                    "InstantCamera::stream() has to be called in a tokio runtime".to_string(),
                ));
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
