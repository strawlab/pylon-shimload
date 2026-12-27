//! Tests with a camera.
//!
//! They need a shim and a camera, so they are ignored by default. With an
//! emulated camera (`PYLON_CAMEMU=1`), run them with
//! `cargo test --test camera -- --ignored`.

use pylon_shimload::{
    ErrorKind, GrabOptions, GrabResult, GrabStrategy, InstantCamera, PylonError, PylonResult,
    SfncVersion, TimeoutHandling, create_first_device, enumerate_devices, name_by_pixel_type,
    runtime, version,
};

fn open_camera() -> PylonResult<InstantCamera> {
    let camera = create_first_device()?;
    camera.open()?;
    Ok(camera)
}

fn kind<T>(result: PylonResult<T>) -> Option<ErrorKind> {
    result.err().expect("this should fail").kind()
}

#[test]
#[ignore = "needs a shim and a camera"]
fn node_works_whenever_its_camera_is_open() -> PylonResult<()> {
    let camera = create_first_device()?;
    let width = camera.node_map().integer_node("Width");
    let max_buffers = camera.stream_grabber_node_map();
    let max_buffers = max_buffers.integer_node("MaxNumBuffer");
    for _ in 0..2 {
        assert!(!width.is_readable()?);
        assert_eq!(kind(width.value()), Some(ErrorKind::AccessDenied));
        max_buffers.value().unwrap_err();

        camera.open()?;
        assert!(width.is_readable()?);
        assert!(width.value()? > 0);
        assert!(max_buffers.value()? > 0);
        camera.close()?;
    }
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn every_type_of_node_works() -> PylonResult<()> {
    let camera = open_camera()?;
    let nodes = camera.node_map();

    let width = nodes.integer_node("Width");
    let (min, max) = (width.min()?, width.max()?);
    assert!(min < max);
    width.set_value(max)?;
    assert_eq!(width.value()?, max);
    assert!(width.is_writable()?);

    let exposure = nodes.float_node("ExposureTimeAbs");
    assert!(exposure.min()? < exposure.max()?);
    exposure.set_value(exposure.min()?)?;
    assert_eq!(exposure.value()?, exposure.min()?);
    exposure.unit()?; // Empty for an emulated camera.

    let format = nodes.enum_node("PixelFormat");
    assert!(format.settable_values()?.contains(&"Mono16".to_string()));
    format.set_value("Mono16")?;
    assert_eq!(format.value()?, "Mono16");

    let frame_rate_enable = nodes.boolean_node("AcquisitionFrameRateEnable");
    frame_rate_enable.set_value(true)?;
    assert!(frame_rate_enable.value()?);

    let image_file = nodes.string_node("ImageFilename");
    image_file.set_value("/no-such-directory/ä.png")?;
    assert_eq!(image_file.value()?, "/no-such-directory/ä.png");

    // There is nothing to stop yet.
    let stop = nodes.command_node("AcquisitionStop");
    assert!(!stop.is_writable()?);
    assert_eq!(kind(stop.execute(true)), Some(ErrorKind::AccessDenied));
    camera.start_grabbing(&GrabOptions::default())?;
    assert!(stop.is_writable()?);
    stop.execute(true)?;
    camera.stop_grabbing()?;

    let settings = nodes.save_to_string()?;
    format.set_value("Mono8")?;
    nodes.load_from_string(&settings, true)?;
    assert_eq!(format.value()?, "Mono16");
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn errors_say_what_kind_they_are() -> PylonResult<()> {
    let camera = open_camera()?;
    let nodes = camera.node_map();

    let missing = nodes.integer_node("NoSuchNode");
    assert_eq!(kind(missing.value()), Some(ErrorKind::NotFound));
    assert!(!missing.is_readable()?);
    let wrong_type = nodes.float_node("Width");
    assert_eq!(kind(wrong_type.value()), Some(ErrorKind::NotFound));
    assert!(!wrong_type.is_readable()?);

    let width = nodes.integer_node("Width");
    let too_large = width.max()? + 1;
    assert_eq!(
        kind(width.set_value(too_large)),
        Some(ErrorKind::OutOfRange)
    );
    let info = camera.device_info()?;
    assert_eq!(
        kind(info.property_value("NoSuchProperty")),
        Some(ErrorKind::NotFound)
    );

    // The camera waits for a trigger that never comes.
    nodes.enum_node("TriggerMode").set_value("On")?;
    nodes.enum_node("TriggerSource").set_value("Software")?;
    camera.start_grabbing(&GrabOptions::default())?;
    let mut result = GrabResult::new()?;
    assert_eq!(
        kind(camera.retrieve_result(20, &mut result, TimeoutHandling::ThrowException)),
        Some(ErrorKind::Timeout)
    );
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn grab_result_describes_its_image() -> PylonResult<()> {
    let mut result = GrabResult::new()?;
    // Nothing was grabbed yet.
    result.width().unwrap_err();
    result.buffer().unwrap_err();

    let camera = open_camera()?;
    camera
        .node_map()
        .enum_node("PixelFormat")
        .set_value("Mono16")?;
    camera.start_grabbing(&GrabOptions::default().count(1))?;
    assert!(camera.retrieve_result(5000, &mut result, TimeoutHandling::ThrowException)?);
    assert!(!camera.is_grabbing());
    assert!(!camera.is_camera_device_removed()?);
    // The settings of the next image are not those of this one. The camera and
    // the last use of pylon elsewhere may be gone.
    camera
        .node_map()
        .enum_node("PixelFormat")
        .set_value("Mono8")?;
    drop(camera);

    assert!(result.grab_succeeded()?);
    assert_eq!(result.pixel_type()?, 0x01100007);
    assert_eq!(result.stride()?, 2 * result.width()? as usize);
    assert_eq!(
        result.image_size()?,
        result.stride()? * result.height()? as usize
    );
    assert_eq!(result.buffer()?.len(), result.image_size()?);
    assert!(result.buffer_size()? >= result.payload_size()?);
    assert_eq!(result.number_of_skipped_images()?, 0);
    Ok(())
}

#[test]
#[ignore = "needs a shim and PYLON_CAMEMU=1"]
fn failed_grab_has_no_readable_image() -> PylonResult<()> {
    let devices = enumerate_devices()?;
    let emulator = devices
        .iter()
        .find(|info| info.model_name().is_ok_and(|name| name == "Emulation"))
        .expect("set PYLON_CAMEMU=1 to enable an emulated camera");
    let camera = pylon_shimload::create_device(emulator)?;
    camera.open()?;
    camera
        .node_map()
        .integer_node("ForceFailedBufferCount")
        .set_value(1)?;
    camera
        .node_map()
        .command_node("ForceFailedBuffer")
        .execute(true)?;
    camera.start_grabbing(&GrabOptions::default().count(1))?;
    let mut result = GrabResult::new()?;
    assert!(camera.retrieve_result(5000, &mut result, TimeoutHandling::ThrowException)?);
    assert!(!result.grab_succeeded()?);
    assert!(matches!(
        result.buffer(),
        Err(PylonError::ShimCallFailed {
            op: "grab_result_buffer",
            ..
        })
    ));

    // Reusing the result for a successful grab makes the image readable again.
    camera.start_grabbing(&GrabOptions::default().count(1))?;
    assert!(camera.retrieve_result(5000, &mut result, TimeoutHandling::ThrowException)?);
    drop(camera);
    assert!(result.grab_succeeded()?);
    assert_eq!(result.buffer()?.len(), result.image_size()?);
    assert!(!result.buffer()?.is_empty());
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn skipped_images_are_counted() -> PylonResult<()> {
    let camera = open_camera()?;
    camera.start_grabbing(&GrabOptions::default().strategy(GrabStrategy::LatestImageOnly))?;
    std::thread::sleep(std::time::Duration::from_millis(500));
    let mut result = GrabResult::new()?;
    camera.retrieve_result(5000, &mut result, TimeoutHandling::ThrowException)?;
    assert!(result.number_of_skipped_images()? > 0);
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn grab_count_must_not_be_zero() -> PylonResult<()> {
    let camera = open_camera()?;
    camera
        .start_grabbing(&GrabOptions::default().count(0))
        .unwrap_err();
    Ok(())
}

/// No other thread has to wait while one waits for an image.
#[test]
#[ignore = "needs a shim and a camera"]
fn camera_can_be_shared_between_threads() -> PylonResult<()> {
    const TIMEOUT_MS: u32 = 10_000;
    let camera = open_camera()?;
    let nodes = camera.node_map();
    nodes.enum_node("TriggerMode").set_value("On")?;
    nodes.enum_node("TriggerSource").set_value("Software")?;
    camera.start_grabbing(&GrabOptions::default())?;

    let retrieve = || -> PylonResult<bool> {
        let mut result = GrabResult::new()?;
        loop {
            // The probing below can be in the way for a moment.
            match camera.retrieve_result(TIMEOUT_MS, &mut result, TimeoutHandling::ThrowException) {
                Err(PylonError::RetrieveInProgress) => std::thread::yield_now(),
                other => return other,
            }
        }
    };
    let start = std::time::Instant::now();
    std::thread::scope(|scope| {
        for i in 0..2 {
            let waiting = scope.spawn(retrieve);
            // Until this is refused, the other thread does not wait yet.
            let mut result = GrabResult::new()?;
            while !matches!(
                camera.retrieve_result(0, &mut result, TimeoutHandling::Return),
                Err(PylonError::RetrieveInProgress)
            ) {
                std::thread::yield_now();
            }

            std::thread::scope(|scope| {
                for _ in 0..3 {
                    scope.spawn(|| -> PylonResult<()> {
                        let exposure = camera.node_map().float_node("ExposureTimeAbs");
                        for _ in 0..100 {
                            exposure.set_value(exposure.min()?)?;
                            camera.device_info()?.model_name()?;
                        }
                        Ok(())
                    });
                }
            });
            assert!(!waiting.is_finished());

            // The first time an image ends the wait, the second time the stop.
            if i == 0 {
                nodes.command_node("TriggerSoftware").execute(true)?;
                assert!(waiting.join().unwrap()?);
            } else {
                camera.stop_grabbing()?;
                assert!(!waiting.join().unwrap()?);
            }
        }
        assert!(start.elapsed().as_millis() < TIMEOUT_MS.into());
        Ok(())
    })
}

/// The chunk data of a grab result has no such node with an emulated camera.
#[test]
#[ignore = "needs a shim and a camera"]
fn chunk_data_node_map_is_usable() -> PylonResult<()> {
    let camera = open_camera()?;
    camera.start_grabbing(&GrabOptions::default().count(1))?;
    let mut result = GrabResult::new()?;
    result
        .chunk_data_node_map()
        .integer_node("ChunkTimestamp")
        .value()
        .unwrap_err();
    camera.retrieve_result(5000, &mut result, TimeoutHandling::ThrowException)?;
    let node = result.chunk_data_node_map().integer_node("ChunkTimestamp");
    if !node.is_readable()? {
        assert_eq!(kind(node.value()), Some(ErrorKind::NotFound));
    }
    Ok(())
}

/// pylon is terminated when nothing uses it, and can be initialized again.
#[test]
#[ignore = "needs a shim and a camera"]
fn runtime_can_be_restarted() -> PylonResult<()> {
    let first = version()?;
    for _ in 0..2 {
        let guard = runtime::init()?;
        let devices = enumerate_devices()?;
        drop(guard);
        let device = devices[0].clone();
        drop(devices);
        assert!(!device.model_name()?.is_empty());
        assert!(device.property_names()?.contains(&"ModelName".to_string()));
    }
    assert_eq!(version()?, first);
    assert_eq!(first.to_string().split('.').count(), 4);
    Ok(())
}

#[test]
#[ignore = "needs a shim and a camera"]
fn path_must_be_utf8_and_exist() -> PylonResult<()> {
    let camera = open_camera()?;
    let nodes = camera.node_map();
    nodes.load("/no-such-directory/x.pfs", true).unwrap_err();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::OsStr::from_bytes(b"\xff.pfs");
        assert!(
            matches!(nodes.save(path), Err(PylonError::NonUtf8Path { path: reported, .. }) if reported == path)
        );
    }
    Ok(())
}

#[test]
#[ignore = "needs a shim"]
fn pixel_type_names() -> anyhow::Result<()> {
    // Mono8, a type that SFNC 2.0 renamed, and one that pylon does not know.
    let names =
        |version| [0x01080001, 0x02180014, 0x7fffffff].map(|t| name_by_pixel_type(t, version));
    let [a, b, c] = names(SfncVersion::Pre2_0);
    assert_eq!([a?, b?, c?], ["Mono8", "RGB8Packed", ""]);
    let [a, b, c] = names(SfncVersion::V2_0);
    assert_eq!([a?, b?, c?], ["Mono8", "RGB8", ""]);
    Ok(())
}
