use pylon_shimload::{CRATE_VERSION, PylonError, ShimConfig, shim_info, version};

#[test]
#[ignore = "needs a shim"]
fn all_versions_can_be_read() {
    assert!(CRATE_VERSION.starts_with("0."));

    let shim = shim_info().unwrap();
    assert!(matches!(
        ShimConfig::new().install(),
        Err(PylonError::ShimLoadStarted { path, .. }) if path == shim.path
    ));
    let field = |name| shim.build_info_field(name).unwrap();
    assert_eq!(field("abi"), shim.abi_version.to_string());
    assert!(!field("source").is_empty());
    assert_eq!(shim.build_info_field("pylon"), None);

    // The shim was compiled with a pylon of the same major version.
    let pylon = version().unwrap();
    let sdk = field("pylon-sdk");
    assert_eq!(sdk.split('.').next(), pylon.to_string().split('.').next());
}
