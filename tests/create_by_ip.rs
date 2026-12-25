use pylon_shimload::{PylonError, create_device_by_ip};

/// There is no camera at this address, which is reserved for documentation.
#[test]
#[ignore = "needs a shim"]
fn address_without_a_camera_is_an_error() {
    match create_device_by_ip([192, 0, 2, 1].into()).err() {
        Some(PylonError::ShimCallFailed { err_str, .. }) => {
            assert!(err_str.contains("192.0.2.1"), "{err_str}");
        }
        other => panic!("expected ShimCallFailed, got {other:?}"),
    }
}
