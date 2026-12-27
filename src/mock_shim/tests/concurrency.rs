use std::sync::{Barrier, TryLockError};
use std::thread;

use super::run;
use crate::mock_shim::concurrency::{DEADLINE, Pause, Wake};
use crate::mock_shim::{Event::*, Kind::Camera, state};
use crate::{
    GrabOptions, GrabResult, InstantCamera, PylonError, PylonResult, TimeoutHandling,
    create_first_device,
};

fn grabbing_camera() -> PylonResult<InstantCamera> {
    let camera = create_first_device()?;
    camera.start_grabbing(&GrabOptions::default())?;
    Ok(camera)
}

fn retrieve(camera: &InstantCamera, result: &mut GrabResult) -> PylonResult<bool> {
    camera.retrieve_result(1000, result, TimeoutHandling::Return)
}

#[test]
fn competing_retrieval_preserves_the_previous_image() {
    run(|| {
        let camera = grabbing_camera()?;
        let mut previous = GrabResult::new()?;
        assert!(retrieve(&camera, &mut previous)?);

        thread::scope(|scope| -> PylonResult<()> {
            let (pause, entered, wake) = Pause::new();
            state().pause_retrieval = Some(pause);
            let worker = scope.spawn(|| -> PylonResult<GrabResult> {
                let mut result = GrabResult::new()?;
                assert!(retrieve(&camera, &mut result)?);
                Ok(result)
            });
            entered.recv_timeout(DEADLINE).unwrap();

            assert!(matches!(
                retrieve(&camera, &mut previous),
                Err(PylonError::RetrieveInProgress)
            ));
            assert_eq!(previous.buffer()?, &[1, 2, 3, 4]);
            wake.send(Wake::Resume).unwrap();
            let from_worker = worker.join().unwrap()?;
            assert_eq!(from_worker.buffer()?, &[1, 2, 3, 4]);
            Ok(())
        })?;
        // The lock was released on return.
        assert!(retrieve(&camera, &mut previous)?);
        Ok(())
    });
}

#[test]
fn settings_and_other_cameras_remain_available_during_retrieval() {
    run(|| {
        let camera = grabbing_camera()?;
        let other = grabbing_camera()?;
        thread::scope(|scope| {
            let (pause, entered, wake) = Pause::new();
            state().pause_retrieval = Some(pause);
            let worker = scope.spawn(|| retrieve(&camera, &mut GrabResult::new()?));
            entered.recv_timeout(DEADLINE).unwrap();

            let exposure = camera.node_map()?.float_node("ExposureTime")?;
            exposure.set_value(2000.0)?;
            assert_eq!(exposure.value()?, 2000.0);
            assert_eq!(camera.device_info()?.model_name()?, "Mock camera");
            assert!(retrieve(&other, &mut GrabResult::new()?)?);
            other.stop_grabbing()?;
            assert!(camera.is_grabbing());
            wake.send(Wake::Resume).unwrap();
            assert!(worker.join().unwrap()?);
            Ok(())
        })
    });
}

#[test]
fn stop_wakes_a_waiting_retrieval_and_clears_the_result() {
    run(|| {
        let camera = grabbing_camera()?;
        let mut result = GrabResult::new()?;
        assert!(retrieve(&camera, &mut result)?);
        thread::scope(|scope| -> PylonResult<()> {
            let (pause, entered, wake) = Pause::new();
            state().pause_retrieval = Some(pause);
            drop(wake); // Only stop_grabbing can wake this call.
            let worker = scope.spawn(|| retrieve(&camera, &mut result));
            entered.recv_timeout(DEADLINE).unwrap();

            camera.stop_grabbing()?;
            assert!(!camera.is_grabbing());
            assert!(!worker.join().unwrap()?);
            Ok(())
        })?;
        assert!(result.buffer().is_err());
        camera.start_grabbing(&GrabOptions::default())?;
        assert!(retrieve(&camera, &mut result)?);
        Ok(())
    });
}

#[test]
fn device_info_clones_share_the_lock_throughout_the_shim_call() {
    run(|| {
        let info = create_first_device()?.device_info()?;
        let clone = info.clone();
        thread::scope(|scope| {
            let (pause, entered, wake) = Pause::new();
            state().pause_property = Some(pause);
            let worker = scope.spawn(|| info.model_name());
            entered.recv_timeout(DEADLINE).unwrap();

            // Probe the lock directly so a slow second thread cannot produce
            // a false positive. A different device info is still accessible.
            assert!(matches!(
                clone.handle.try_lock(),
                Err(TryLockError::WouldBlock)
            ));
            let other = create_first_device()?.device_info()?;
            assert_eq!(other.model_name()?, "Mock camera");
            wake.send(Wake::Resume).unwrap();
            assert_eq!(worker.join().unwrap()?, clone.model_name()?);
            Ok(())
        })
    });
}

#[test]
fn concurrent_creation_and_drop_share_one_runtime_cycle() {
    const THREADS: usize = 4;
    let events = run(|| {
        let barrier = Barrier::new(THREADS);
        thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        let camera = create_first_device();
                        // Keep all leases alive until every thread has acquired one.
                        barrier.wait();
                        camera.map(drop)
                    })
                })
                .collect();
            for worker in workers {
                worker.join().unwrap()?;
            }
            Ok(())
        })
    });
    let mut expected = vec![Initialize];
    expected.extend([Create(Camera); THREADS]);
    expected.extend([Destroy(Camera); THREADS]);
    expected.push(Terminate);
    assert_eq!(events, expected);
}
