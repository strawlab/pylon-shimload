#![cfg(feature = "stream")]
use std::time::Duration;

use pylon_shimload::{
    GrabOptions, InstantCamera, PylonResult, create_device, create_first_device, enumerate_devices,
};
use tokio_stream::{StreamExt, StreamMap};

fn open_camera() -> PylonResult<InstantCamera> {
    let camera = create_first_device()?;
    camera.open()?;
    Ok(camera)
}

/// Makes the camera wait for a trigger that never comes.
fn never_trigger(camera: &InstantCamera) -> PylonResult<()> {
    let nodes = camera.node_map();
    nodes.enum_node("TriggerMode").set_value("On")?;
    nodes.enum_node("TriggerSource").set_value("Software")
}

#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn streaming_works() -> PylonResult<()> {
    let camera = open_camera()?;
    // A new stream for each grab.
    for _ in 0..5 {
        camera.start_grabbing(&GrabOptions::default().count(10))?;
        let mut stream = camera.stream()?;
        let mut images = 0;
        while let Some(result) = stream.next().await {
            assert!(result?.grab_succeeded()?);
            images += 1;
        }
        assert_eq!(images, 10);

        // It has ended for good. The next grab needs a new one.
        camera.start_grabbing(&GrabOptions::default())?;
        assert!(stream.next().await.is_none());
        let mut stream = camera.stream()?;
        assert!(stream.next().await.unwrap()?.grab_succeeded()?);
        camera.stop_grabbing()?;
        assert!(stream.next().await.is_none());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn streaming_all_cams_works() -> PylonResult<()> {
    let mut cameras = Vec::new();
    for info in enumerate_devices()? {
        let camera = create_device(&info)?;
        camera.open()?;
        camera.start_grabbing(&GrabOptions::default())?;
        cameras.push(camera);
    }
    let mut streams = StreamMap::new();
    for (n, camera) in cameras.iter().enumerate() {
        streams.insert(n, camera.stream()?);
    }

    let mut images = vec![0; cameras.len()];
    for _ in 0..50 {
        let (n, result) = streams.next().await.unwrap();
        assert!(result?.grab_succeeded()?);
        images[n] += 1;
    }
    assert!(images.iter().all(|n| *n > 0), "{images:?}");
    Ok(())
}

/// Nothing wakes a stream that waits for an image, except the stop itself.
#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn stream_ends_when_grabbing_is_stopped() -> PylonResult<()> {
    let camera = open_camera()?;
    never_trigger(&camera)?;
    camera.start_grabbing(&GrabOptions::default())?;
    let mut stream = camera.stream()?;
    let stop = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        camera.stop_grabbing()
    };
    let (item, stopped) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(stream.next(), stop)
    })
    .await
    .expect("the stream did not end");
    assert!(item.is_none());
    stopped
}

/// The stream wakes the task that polled it last.
#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn waiting_for_the_stream_can_be_cancelled() -> PylonResult<()> {
    let camera = open_camera()?;
    never_trigger(&camera)?;
    camera.start_grabbing(&GrabOptions::default())?;
    let mut stream = camera.stream()?;
    for _ in 0..3 {
        let item = tokio::time::timeout(Duration::from_millis(20), stream.next()).await;
        assert!(item.is_err(), "there should be no image");
    }
    let trigger = camera.node_map().command_node("TriggerSoftware");
    trigger.execute(true)?;
    let result = tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
    assert!(result.unwrap().unwrap()?.grab_succeeded()?);
    Ok(())
}

#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn stream_can_run_in_a_task() -> PylonResult<()> {
    let camera = open_camera()?;
    camera.start_grabbing(&GrabOptions::default().count(10))?;
    let task = tokio::spawn(async move { camera.stream()?.collect::<PylonResult<Vec<_>>>().await });
    assert_eq!(task.await.unwrap()?.len(), 10);
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "needs a shim and a camera"]
fn stream_needs_a_tokio_runtime() -> PylonResult<()> {
    let camera = open_camera()?;
    camera.start_grabbing(&GrabOptions::default())?;
    let err = camera.stream().err().unwrap();
    assert!(matches!(err, pylon_shimload::PylonError::NoTokioRuntime));
    Ok(())
}
