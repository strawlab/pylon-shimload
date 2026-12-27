use super::Event::*;
use super::Kind::{Camera, DeviceInfo, GrabResult as ResultHandle};
use super::{Event, api, state};
use crate::{
    ErrorKind, GrabOptions, GrabResult, PylonResult, TimeoutHandling, create_device,
    create_first_device, runtime, shim_loader,
};
use std::sync::Mutex;

mod concurrency;
mod memory;
#[cfg(feature = "stream")]
mod stream;

/// The shim and runtime are process-wide. Serialize scenarios, but leave the
/// registry unlocked between calls so a scenario can use multiple threads.
fn run(test: impl FnOnce() -> PylonResult<()>) -> Vec<Event> {
    static SERIAL: Mutex<()> = Mutex::new(());
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    shim_loader::install_mock(api());
    *state() = Default::default();
    let result = test();
    let s = std::mem::take(&mut *state());
    assert!(
        s.violations.is_empty(),
        "{:?}: {:?}",
        s.events,
        s.violations
    );
    for o in s.objects {
        assert!(!o.live, "leaked {:?}: {:?}", o.kind, s.events);
    }
    assert!(!s.initialized, "runtime still initialized: {:?}", s.events);
    assert!(
        s.allocations.is_empty(),
        "leaked {} allocations",
        s.allocations.len()
    );
    assert_eq!(s.fail_next, None, "injected failure was not reached");
    result.unwrap();
    s.events
}

#[test]
fn node_handles_need_neither_an_open_camera_nor_an_image() {
    run(|| {
        let camera = create_first_device()?;
        let result = GrabResult::new()?;
        for map in [
            camera.node_map(),
            camera.tl_node_map(),
            camera.stream_grabber_node_map(),
            camera.event_grabber_node_map(),
            camera.instant_camera_node_map(),
            result.chunk_data_node_map(),
        ] {
            let name = "NoSuchNode";
            assert_eq!(map.boolean_node(name).name(), name);
            assert_eq!(map.integer_node(name).name(), name);
            assert_eq!(map.float_node(name).name(), name);
            assert_eq!(map.enum_node(name).name(), name);
            assert_eq!(map.command_node(name).name(), name);
            assert_eq!(map.string_node(name).name(), name);
        }
        Ok(())
    });
}

#[test]
fn cameras_share_the_runtime_until_the_last_drop() {
    let events = run(|| {
        let first = create_first_device()?;
        let second = create_first_device()?;
        drop(first);
        assert!(state().initialized);
        drop(second);
        assert!(!state().initialized);
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(Camera),
            Create(Camera),
            Destroy(Camera),
            Destroy(Camera),
            Terminate
        ]
    );
}

#[test]
fn guards_keep_the_runtime_alive_between_cameras() {
    let events = run(|| {
        let first = runtime::init()?;
        let second = runtime::init()?;
        drop(create_first_device()?);
        drop(first);
        assert!(state().initialized);
        drop(create_first_device()?);
        drop(second);
        assert!(!state().initialized);
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(Camera),
            Destroy(Camera),
            Create(Camera),
            Destroy(Camera),
            Terminate
        ]
    );
}

#[test]
fn dropping_a_guard_leaves_existing_handles_usable() {
    let events = run(|| {
        let guard = runtime::init()?;
        let camera = create_first_device()?;
        drop(guard);
        drop(camera.device_info()?);
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(Camera),
            Create(DeviceInfo),
            Destroy(DeviceInfo),
            Destroy(Camera),
            Terminate,
        ]
    );
}

#[test]
fn cloned_device_info_outlives_camera_and_is_destroyed_once() {
    let events = run(|| {
        let camera = create_first_device()?;
        let info = camera.device_info()?;
        let clone = info.clone();
        drop(camera);
        drop(info);
        drop(create_device(&clone)?);
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(Camera),
            Create(DeviceInfo),
            Destroy(Camera),
            Create(Camera),
            Destroy(Camera),
            Destroy(DeviceInfo),
            Terminate
        ]
    );
}

#[test]
fn image_outlives_camera() {
    let events = run(|| {
        let camera = create_first_device()?;
        let mut result = GrabResult::new()?;
        camera.start_grabbing(&GrabOptions::default().count(1))?;
        assert!(camera.retrieve_result(1000, &mut result, TimeoutHandling::ThrowException)?);
        drop(camera);
        assert_eq!(result.buffer()?, &[1, 2, 3, 4]);
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(Camera),
            Create(ResultHandle),
            Destroy(Camera),
            Destroy(ResultHandle),
            Terminate
        ]
    );
}

#[test]
fn failed_creation_releases_its_lease() {
    let events = run(|| {
        state().fail_next = Some(Create(Camera));
        let err = create_first_device().err().unwrap();
        assert_eq!(err.kind(), Some(ErrorKind::OutOfMemory));
        assert!(!state().initialized);
        Ok(())
    });
    assert_eq!(events, [Initialize, Create(Camera), Terminate]);
}

#[test]
fn failed_creation_does_not_release_another_handles_lease() {
    let events = run(|| {
        let camera = create_first_device()?;
        state().fail_next = Some(Create(ResultHandle));
        let err = GrabResult::new().err().unwrap();
        assert_eq!(err.kind(), Some(ErrorKind::OutOfMemory));
        assert!(state().initialized);
        drop(camera);
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(Camera),
            Create(ResultHandle),
            Destroy(Camera),
            Terminate
        ]
    );
}

#[test]
fn failed_initialization_can_be_retried() {
    let events = run(|| {
        state().fail_next = Some(Initialize);
        let err = runtime::init().err().unwrap();
        assert_eq!(err.kind(), Some(ErrorKind::OutOfMemory));
        drop(runtime::init()?);
        Ok(())
    });
    assert_eq!(events, [Initialize, Initialize, Terminate]);
}

#[test]
fn registry_detects_wrong_type_stale_handles_and_double_destruction() {
    let mut registry = super::State::default();
    assert!(registry.create::<crate::ffi::Camera>(Camera).is_none());
    registry.initialized = true;
    let camera = registry.create::<crate::ffi::Camera>(Camera).unwrap();
    assert!(registry.lookup(camera, DeviceInfo).is_none());
    registry.destroy(camera, Camera);
    assert!(registry.lookup(camera, Camera).is_none());
    registry.destroy(camera, Camera);
    assert_eq!(registry.violations.len(), 4);
    assert_eq!(registry.events, [Create(Camera), Destroy(Camera)]);
}

#[test]
fn repeated_runtime_cycles() {
    let events = run(|| {
        for _ in 0..3 {
            drop(GrabResult::new()?);
        }
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(ResultHandle),
            Destroy(ResultHandle),
            Terminate
        ]
        .repeat(3)
    );
}

#[cfg(any(unix, windows))]
#[test]
fn feature_file_errors_preserve_non_utf8_paths() {
    use std::ffi::OsString;
    #[cfg(unix)]
    use std::os::unix::ffi::OsStringExt;
    #[cfg(windows)]
    use std::os::windows::ffi::OsStringExt;

    #[cfg(unix)]
    let path = OsString::from_vec(vec![0xff]);
    #[cfg(windows)]
    let path = OsString::from_wide(&[0xd800]);

    run(|| {
        let camera = create_first_device()?;
        let nodes = camera.node_map();
        for result in [nodes.load(&path, true), nodes.save(&path)] {
            let err = result.unwrap_err();
            assert_eq!(err.kind(), None);
            assert!(
                matches!(err, crate::PylonError::NonUtf8Path { path: reported } if reported == path)
            );
        }
        Ok(())
    });
}
