#![cfg(feature = "stream")]
use pylon_shimload::{
    GrabOptions, PylonError, PylonResult, create_device, create_first_device, enumerate_devices,
};
use tokio_stream::{StreamExt, StreamMap};

#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn streaming_works() -> PylonResult<()> {
    let mut images = 10;
    let mut cam = create_first_device()?;
    cam.open()?;
    cam.start_grabbing(&GrabOptions::default().count(images))?;
    while let Some(res) = cam.next().await {
        images -= 1;
        assert!(res.grab_succeeded()?);
    }
    assert_eq!(images, 0);
    Ok(())
}

#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn streaming_all_cams_works() -> PylonResult<()> {
    let mut streams = StreamMap::new();
    enumerate_devices()?
        .iter()
        .enumerate()
        .try_for_each(|(n, info)| {
            let cam = create_device(info)?;
            cam.open()?;
            cam.start_grabbing(&GrabOptions::default())?;
            streams.insert(format!("{}-{}", info.model_name()?, n), Box::pin(cam));
            Ok::<_, PylonError>(())
        })?;

    for _ in 0..50 {
        let (id, res) = streams.next().await.unwrap();
        assert!(res.grab_succeeded()?);
        println!("Cam: {:?}", id);
    }

    Ok(())
}

#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn start_stop_loop_works() -> PylonResult<()> {
    let mut cam = create_first_device()?;
    cam.open()?;
    for _ in 0..5 {
        let mut images = 10;
        cam.start_grabbing(&GrabOptions::default().count(images))?;
        while let Some(res) = cam.next().await {
            images -= 1;
            assert!(res.grab_succeeded()?);
        }
        assert_eq!(images, 0);
        cam.stop_grabbing()?;
    }
    Ok(())
}

/// The grab ends by itself, without `stop_grabbing()`.
#[tokio::test]
#[ignore = "needs a shim and a camera"]
async fn restart_after_counted_grab() -> PylonResult<()> {
    let mut cam = create_first_device()?;
    cam.open()?;
    for _ in 0..3 {
        let mut images = 0;
        cam.start_grabbing(&GrabOptions::default().count(5))?;
        while let Some(res) = cam.next().await {
            images += 1;
            assert!(res.grab_succeeded()?);
        }
        assert_eq!(images, 5);
    }
    Ok(())
}
