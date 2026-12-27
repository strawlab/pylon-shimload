use super::run;
use crate::mock_shim::memory::{Free, List, Property};
use crate::mock_shim::{Event::*, Image, Kind::DeviceInfo, State, state};
use crate::{
    ErrorKind, GrabOptions, GrabResult, PylonError, TimeoutHandling, create_first_device,
    enumerate_devices,
};

#[test]
fn enumeration_frees_the_list_but_keeps_each_device() {
    run(|| {
        let mut devices = enumerate_devices()?;
        assert_eq!(devices.len(), 3);
        assert!(state().allocations.is_empty());
        let last = devices.pop().unwrap();
        drop(devices);
        assert_eq!(last.model_name()?, "Mock camera");
        drop(last);
        Ok(())
    });
}

#[test]
fn empty_lists_are_still_freed() {
    run(|| {
        state().list = List::Empty;
        assert!(enumerate_devices()?.is_empty());
        let info = create_first_device()?.device_info()?;
        state().list = List::Empty;
        assert!(info.property_names()?.is_empty());
        assert!(state().allocations.is_empty());
        Ok(())
    });
}

#[test]
fn null_device_in_middle_releases_devices_on_both_sides() {
    let events = run(|| {
        state().list = List::NullElement;
        assert!(matches!(
            enumerate_devices(),
            Err(PylonError::InvalidShimOutput {
                op: "enumerate_devices",
                ..
            })
        ));
        Ok(())
    });
    assert_eq!(
        events,
        [
            Initialize,
            Create(DeviceInfo),
            Create(DeviceInfo),
            Destroy(DeviceInfo),
            Destroy(DeviceInfo),
            Terminate,
        ]
    );
}

#[test]
fn strings_are_copied_lossily_before_freeing() {
    run(|| {
        let info = create_first_device()?.device_info()?;
        state().property = Property::Value(c"cam\xff");
        let value = info.model_name()?;
        let names = info.property_names()?;
        assert!(state().allocations.is_empty());
        drop(info);
        assert_eq!(value, "cam\u{fffd}");
        assert_eq!(names, ["ModelName", "SerialNumber", "Vendor\u{fffd}"]);
        Ok(())
    });
}

#[test]
fn null_outputs_are_rejected_without_freeing_null() {
    run(|| {
        state().list = List::Null;
        assert!(matches!(
            enumerate_devices(),
            Err(PylonError::InvalidShimOutput { .. })
        ));
        let info = create_first_device()?.device_info()?;
        state().list = List::Null;
        assert!(matches!(
            info.property_names(),
            Err(PylonError::InvalidShimOutput { .. })
        ));
        state().property = Property::Null;
        assert!(matches!(
            info.model_name(),
            Err(PylonError::InvalidShimOutput { .. })
        ));
        Ok(())
    });
}

#[test]
fn null_string_in_middle_still_frees_the_entire_list() {
    run(|| {
        let info = create_first_device()?.device_info()?;
        state().list = List::NullElement;
        assert!(matches!(
            info.property_names(),
            Err(PylonError::InvalidShimOutput {
                op: "device_info_get_property_names",
                ..
            })
        ));
        assert!(state().allocations.is_empty());
        Ok(())
    });
}

#[test]
fn error_strings_are_freed_even_for_unknown_status_codes() {
    run(|| {
        let info = create_first_device()?.device_info()?;
        for (code, message, expected, kind) in [
            (7, Some(c"missing"), "missing", ErrorKind::NotFound),
            (
                999,
                Some(c"unknown\xff"),
                "unknown\u{fffd}",
                ErrorKind::Other,
            ),
            (2, None, "no message", ErrorKind::OutOfMemory),
        ] {
            state().property = Property::Error(code, message);
            let error = info.model_name().unwrap_err();
            assert!(state().allocations.is_empty());
            assert_eq!(error.kind(), Some(kind));
            assert!(matches!(error, PylonError::ShimCallFailed {
                op: "device_info_get_property_value", err_str, ..
            } if err_str == expected));
        }
        Ok(())
    });
}

#[test]
fn registry_detects_wrong_and_repeated_frees() {
    let mut registry = State::default();
    let address = registry.string(c"value").addr();
    registry.free(address, Free::Strings(1));
    assert_eq!(registry.violations.len(), 1);
    assert_eq!(registry.allocations.len(), 1);
    registry.free(address, Free::String);
    assert!(registry.allocations.is_empty());
    registry.free(address, Free::String);
    assert_eq!(registry.violations.len(), 2);
}

#[test]
fn reusing_a_result_replaces_its_image_even_on_a_failed_grab() {
    run(|| {
        let camera = create_first_device()?;
        camera.start_grabbing(&GrabOptions::default())?;
        let mut result = GrabResult::new()?;
        assert!(result.buffer().is_err());
        for image in [Image::Normal, Image::Failed, Image::Empty, Image::Normal] {
            let failed = matches!(image, Image::Failed);
            let empty = matches!(image, Image::Empty);
            state().next_image = image;
            assert!(camera.retrieve_result(100, &mut result, TimeoutHandling::ThrowException)?);
            if failed {
                assert!(matches!(
                    result.buffer(),
                    Err(PylonError::ShimCallFailed { .. })
                ));
            } else if empty {
                assert!(result.buffer()?.is_empty());
            } else {
                assert_eq!(result.buffer()?, &[1, 2, 3, 4]);
            }
        }
        Ok(())
    });
}

#[test]
fn malformed_image_is_rejected_before_borrowing() {
    run(|| {
        let camera = create_first_device()?;
        camera.start_grabbing(&GrabOptions::default())?;
        let mut result = GrabResult::new()?;
        for image in [Image::Null, Image::Oversized] {
            state().next_image = image;
            assert!(camera.retrieve_result(100, &mut result, TimeoutHandling::ThrowException)?);
            assert!(matches!(
                result.buffer(),
                Err(PylonError::InvalidShimOutput {
                    op: "grab_result_buffer",
                    ..
                })
            ));
        }
        Ok(())
    });
}
