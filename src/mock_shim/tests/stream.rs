use std::future::Future;
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll, Wake, Waker};

use super::run;
use crate::mock_shim::{Event, Image, Kind, concurrency::DEADLINE, state, stream::deliver};
use crate::{
    ErrorKind, GrabOptions, GrabResult, GrabStrategy, GrabStream, InstantCamera, PylonError,
    PylonResult, TimeoutHandling, create_first_device,
};
use tokio_stream::StreamExt;

// Drive the actual Tokio reactor independently of our manual polls. A test
// only polls again after the stream wakes its waker, never on a timer.
fn scenario(test: impl FnOnce(&InstantCamera) -> PylonResult<()>) {
    run(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_io()
            .build()?;
        let _entered = runtime.enter();
        let camera = create_first_device()?;
        camera.start_grabbing(&GrabOptions::default())?;
        test(&camera)
    });
}

struct Notify(mpsc::Sender<()>);

impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }
}

fn pending(stream: &mut GrabStream<'_>) -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    let waker = Waker::from(Arc::new(Notify(tx)));
    let mut cx = Context::from_waker(&waker);
    let mut next = std::pin::pin!(stream.next());
    assert!(next.as_mut().poll(&mut cx).is_pending());
    rx
}

fn ready(stream: &mut GrabStream<'_>) -> Option<PylonResult<GrabResult>> {
    let mut next = std::pin::pin!(stream.next());
    match next.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(item) => item,
        Poll::Pending => panic!("expected an item or the end of the stream"),
    }
}

#[test]
fn stream_requires_an_active_grab() {
    scenario(|camera| {
        let idle = create_first_device()?;
        assert!(matches!(idle.stream(), Err(PylonError::NotGrabbing)));
        camera.stop_grabbing()?;
        assert!(matches!(camera.stream(), Err(PylonError::NotGrabbing)));
        Ok(())
    });
}

#[test]
fn upcoming_image_stays_available_synchronously() {
    scenario(|camera| {
        camera.stop_grabbing()?;
        camera.start_grabbing(&GrabOptions::default().strategy(GrabStrategy::UpcomingImage))?;
        assert!(matches!(
            camera.stream(),
            Err(PylonError::UnsupportedStreamStrategy {
                strategy: GrabStrategy::UpcomingImage,
                ..
            })
        ));
        assert!(camera.retrieve_result(100, &mut GrabResult::new()?, TimeoutHandling::Return)?);
        camera.stop_grabbing()?;
        camera.start_grabbing(&GrabOptions::default().strategy(GrabStrategy::LatestImages))?;
        drop(camera.stream()?);
        Ok(())
    });
}

#[test]
fn stream_reserves_results_until_drop_even_after_cancelling_next() {
    scenario(|camera| {
        let mut result = GrabResult::new()?;
        assert!(camera.retrieve_result(100, &mut result, TimeoutHandling::Return)?);
        let mut stream = camera.stream()?;
        assert!(matches!(
            camera.stream(),
            Err(PylonError::RetrieveInProgress)
        ));
        drop(pending(&mut stream));
        deliver(camera, Ok(Image::Empty));
        assert!(matches!(
            camera.retrieve_result(0, &mut result, TimeoutHandling::Return),
            Err(PylonError::RetrieveInProgress)
        ));
        assert_eq!(result.buffer()?, &[1, 2, 3, 4]);
        drop(stream);
        assert!(camera.retrieve_result(0, &mut result, TimeoutHandling::Return)?);
        assert!(result.buffer()?.is_empty());
        Ok(())
    });
}

#[test]
fn stream_cannot_interrupt_a_synchronous_wait() {
    use crate::mock_shim::concurrency::{Pause, Wake};

    scenario(|camera| {
        std::thread::scope(|scope| {
            let (pause, entered, wake) = Pause::new();
            state().pause_retrieval = Some(pause);
            let worker = scope.spawn(|| {
                camera.retrieve_result(1000, &mut GrabResult::new()?, TimeoutHandling::Return)
            });
            entered.recv_timeout(DEADLINE).unwrap();
            assert!(matches!(
                camera.stream(),
                Err(PylonError::RetrieveInProgress)
            ));
            wake.send(Wake::Resume).unwrap();
            assert!(worker.join().unwrap()?);
            drop(camera.stream()?);
            Ok(())
        })
    });
}

#[test]
fn failed_image_does_not_end_the_stream() {
    scenario(|camera| {
        let mut stream = camera.stream()?;
        deliver(camera, Ok(Image::Failed));
        deliver(camera, Ok(Image::Normal));
        let failed = ready(&mut stream).unwrap()?;
        assert!(!failed.grab_succeeded()?);
        assert!(failed.buffer().is_err());
        assert!(matches!(
            camera.stream(),
            Err(PylonError::RetrieveInProgress)
        ));
        assert_eq!(ready(&mut stream).unwrap()?.buffer()?, &[1, 2, 3, 4]);
        Ok(())
    });
}

#[test]
fn cancelled_next_is_replaced_and_one_signal_delivers_a_batch() {
    scenario(|camera| {
        let mut stream = camera.stream()?;
        drop(pending(&mut stream));
        let wake = pending(&mut stream);
        deliver(camera, Ok(Image::Normal));
        deliver(camera, Ok(Image::Empty));
        wake.recv_timeout(DEADLINE).unwrap();
        assert_eq!(ready(&mut stream).unwrap()?.buffer()?, &[1, 2, 3, 4]);
        assert!(ready(&mut stream).unwrap()?.buffer()?.is_empty());

        let wake = pending(&mut stream);
        deliver(camera, Ok(Image::Normal));
        wake.recv_timeout(DEADLINE).unwrap();
        assert!(ready(&mut stream).unwrap().is_ok());
        Ok(())
    });
}

#[test]
fn stop_wakes_the_stream_without_an_image() {
    scenario(|camera| {
        let mut stream = camera.stream()?;
        let wake = pending(&mut stream);
        camera.stop_grabbing()?;
        wake.recv_timeout(DEADLINE).unwrap();
        assert!(ready(&mut stream).is_none());
        assert!(ready(&mut stream).is_none());
        Ok(())
    });
}

#[test]
fn old_stream_cannot_take_the_first_image_after_restart() {
    scenario(|camera| {
        let mut old = camera.stream()?;
        let wake = pending(&mut old);
        camera.stop_grabbing()?;
        camera.start_grabbing(&GrabOptions::default().count(1))?;
        let mut new = camera.stream()?;
        deliver(camera, Ok(Image::Normal));
        wake.recv_timeout(DEADLINE).unwrap();
        assert!(ready(&mut old).is_none());
        assert!(matches!(
            camera.stream(),
            Err(PylonError::RetrieveInProgress)
        ));
        assert_eq!(ready(&mut new).unwrap()?.buffer()?, &[1, 2, 3, 4]);
        assert!(matches!(camera.stream(), Err(PylonError::NotGrabbing)));
        assert!(ready(&mut new).is_none());
        Ok(())
    });
}

#[test]
fn rejected_start_keeps_the_current_stream_alive() {
    scenario(|camera| {
        let mut stream = camera.stream()?;
        let wake = pending(&mut stream);
        camera
            .start_grabbing(&GrabOptions::default().strategy(GrabStrategy::UpcomingImage))
            .unwrap_err();
        deliver(camera, Ok(Image::Normal));
        wake.recv_timeout(DEADLINE).unwrap();
        assert!(ready(&mut stream).unwrap().is_ok());
        Ok(())
    });
}

#[test]
fn wait_object_creation_failure_allows_retry() {
    scenario(|camera| {
        state().fail_next = Some(Event::Create(Kind::WaitObject));
        let error = camera.stream().err().unwrap();
        assert_eq!(error.kind(), Some(ErrorKind::OutOfMemory));
        let mut stream = camera.stream()?;
        deliver(camera, Ok(Image::Normal));
        assert!(ready(&mut stream).unwrap().is_ok());
        Ok(())
    });
}

#[test]
fn a_retrieval_error_is_reported_once_and_ends_the_stream() {
    scenario(|camera| {
        let mut stream = camera.stream()?;
        let wake = pending(&mut stream);
        deliver(camera, Err(5));
        wake.recv_timeout(DEADLINE).unwrap();
        let error = ready(&mut stream).unwrap().err().unwrap();
        assert_eq!(error.kind(), Some(ErrorKind::AccessDenied));
        deliver(camera, Ok(Image::Normal));
        assert!(ready(&mut stream).is_none());
        assert!(ready(&mut camera.stream()?).unwrap().is_ok());
        Ok(())
    });
}

#[test]
fn dropping_a_pending_stream_releases_wait_objects_and_keeps_grabbing() {
    scenario(|camera| {
        let mut stream = camera.stream()?;
        drop(pending(&mut stream));
        drop(stream);
        assert!(camera.is_grabbing());
        let s = state();
        assert!(s.events.contains(&Event::Destroy(Kind::WaitObject)));
        assert!(s.objects.iter().all(|o| !o.live || o.kind == Kind::Camera));
        drop(s);
        let mut replacement = camera.stream()?;
        deliver(camera, Ok(Image::Normal));
        assert!(ready(&mut replacement).unwrap().is_ok());
        Ok(())
    });
}

#[cfg(unix)]
#[test]
fn missing_tokio_runtime_leaves_retrieval_available() {
    run(|| {
        let camera = create_first_device()?;
        camera.start_grabbing(&GrabOptions::default())?;
        assert!(matches!(camera.stream(), Err(PylonError::NoTokioRuntime)));
        let mut result = GrabResult::new()?;
        assert!(camera.retrieve_result(1000, &mut result, TimeoutHandling::Return)?);
        Ok(())
    });
}
