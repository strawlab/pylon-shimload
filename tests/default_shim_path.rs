//! The default shim path is state of the whole process, so this file has only
//! one test. It needs no shim.

use pylon_shimload::{PylonError, set_default_shim_path, shim_info, shim_path};

#[test]
fn default_shim_path_is_loaded_unless_overridden() {
    let given = std::env::temp_dir().join("no-such-directory/no-such-pylon-cabi-shim");
    set_default_shim_path(&given).unwrap();
    set_default_shim_path(&given).unwrap();
    set_default_shim_path("another-shim").unwrap_err();

    if let Some(from_env) = std::env::var_os("PYLON_CABI") {
        assert_eq!(shim_path(), from_env);
        return;
    }
    assert_eq!(shim_path(), given);
    match shim_info() {
        Err(PylonError::DlOpenFailed { path, .. }) => assert_eq!(path, given),
        other => panic!("expected DlOpenFailed, got {other:?}"),
    }
}
