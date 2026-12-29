//! Exercise the real Windows loader with the two DLLs built by CI.
#![cfg(windows)]

use std::{env, fs, process::Command};

use pylon_shimload::{PylonError, ShimError, shim_info};

#[test]
#[ignore = "requires the fixture DLLs from tests/windows"]
fn windows_search_policy() {
    // Use a fresh process for every lookup. Neither our OnceLock nor the
    // Windows loaded-module cache should affect another scenario.
    if let Ok(expected) = env::var("PYLON_TEST_EXPECT") {
        let err = shim_info().unwrap_err();
        match expected.as_str() {
            "loaded" => assert!(
                matches!(err, PylonError::ShimError(ShimError::NullApi { .. })),
                "{err:?}"
            ),
            "blocked" => assert!(matches!(err, PylonError::DlOpenFailed { .. }), "{err:?}"),
            _ => panic!("unexpected loader test case"),
        }
        return;
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = env::temp_dir().join(format!("pylon-loader-{}-{nonce}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let app = root.join("app");
    let cwd = root.join("working dir");
    let path = root.join("path");
    let explicit = root.join("explicit");
    for dir in [&app, &cwd, &path, &explicit] {
        fs::create_dir(dir).unwrap();
    }
    let exe = app.join("probe.exe");
    fs::copy(env::current_exe().unwrap(), &exe).unwrap();
    let shim = "pylon-cabi-2.dll";
    let dep = "pylon_fixture_runtime.dll";
    let fixtures = env::current_dir().unwrap().join("target/loader-fixtures");
    let check = |file: Option<&std::path::Path>, expected: &str| {
        let mut cmd = Command::new(&exe);
        cmd.args(["--ignored", "--exact", "windows_search_policy"])
            .current_dir(&cwd)
            .env("PATH", &path)
            .env_remove("PYLON_CABI")
            .env("PYLON_TEST_EXPECT", expected);
        if let Some(file) = file {
            cmd.env("PYLON_CABI", file);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{file:?} expected {expected}: {output:?}"
        );
    };

    for dir in [&cwd, &path] {
        fs::copy(fixtures.join(shim), dir.join(shim)).unwrap();
        fs::copy(fixtures.join(dep), dir.join(dep)).unwrap();
    }
    check(None, "blocked");
    check(Some(std::path::Path::new(r".\pylon-cabi-2.dll")), "blocked");

    let file = explicit.join(shim);
    fs::copy(fixtures.join(shim), &file).unwrap();
    check(Some(&file), "blocked"); // dependency only in CWD and PATH
    fs::copy(fixtures.join(dep), explicit.join(dep)).unwrap();
    check(Some(&file), "loaded");
    let slashes = file.to_str().unwrap().replace('\\', "/");
    check(Some(slashes.as_ref()), "loaded");

    fs::copy(fixtures.join(shim), app.join(shim)).unwrap();
    fs::copy(fixtures.join(dep), app.join(dep)).unwrap();
    check(None, "loaded");
    fs::remove_dir_all(root).unwrap();
}
