//! Each scenario needs a fresh process. Set PYLON_CABI on the child so the
//! tests never mutate their environment or load a developer's real shim.
use std::{env, path::PathBuf, process::Command};

use pylon_shimload::{GrabResult, PylonError, ShimConfig, shim_info, shim_path};

fn missing(name: &str) -> PathBuf {
    // The executable is a file, so these paths cannot exist.
    env::current_exe().unwrap().join(name)
}

#[test]
fn shim_selection() {
    let given = missing("program");
    let from_env = missing("env");
    let Ok(case) = env::var("PYLON_TEST_SELECTION") else {
        for case in ["implicit", "default", "override", "locked", "race"] {
            let mut child = Command::new(env::current_exe().unwrap());
            child
                .args(["--exact", "shim_selection"])
                .env("PYLON_TEST_SELECTION", case);
            if case == "default" {
                child.env_remove("PYLON_CABI");
            } else {
                child.env("PYLON_CABI", &from_env);
            }
            let output = child.output().unwrap();
            assert!(output.status.success(), "{case}: {output:?}");
        }
        return;
    };

    let config = ShimConfig::new().path(&given);
    let expected = match case.as_str() {
        "implicit" => from_env,
        "default" => {
            config.install().unwrap();
            given
        }
        "override" => {
            config.install().unwrap();
            from_env
        }
        "locked" => {
            assert_eq!(shim_path(), from_env);
            for invalid in [ShimConfig::default(), ShimConfig::new().path("relative")] {
                assert!(matches!(
                    invalid.allow_env_override(false).install(),
                    Err(PylonError::AbsoluteShimPathRequired { .. })
                ));
            }
            config.allow_env_override(false).install().unwrap();
            assert!(matches!(
                ShimConfig::new().install(),
                Err(PylonError::ShimConfigAlreadyInstalled { path, .. }) if path == given
            ));
            given
        }
        "race" => {
            let barrier = std::sync::Barrier::new(2);
            let install = |path: PathBuf| {
                barrier.wait();
                let result = ShimConfig::new()
                    .path(&path)
                    .allow_env_override(false)
                    .install();
                (path, result)
            };
            let (mut first, mut second) = std::thread::scope(|scope| {
                let worker = scope.spawn(|| install(missing("other")));
                (install(given), worker.join().unwrap())
            });
            if first.1.is_err() {
                std::mem::swap(&mut first, &mut second);
            }
            first.1.unwrap();
            assert!(
                matches!(second.1, Err(PylonError::ShimConfigAlreadyInstalled { path, .. }) if path == first.0)
            );
            first.0
        }
        _ => panic!("unknown test case"),
    };
    assert_eq!(shim_path(), expected);
    assert!(matches!(shim_info(), Err(PylonError::DlOpenFailed { path, .. }) if path == expected));
    assert!(matches!(
        ShimConfig::new().install(),
        Err(PylonError::ShimLoadStarted { path, .. }) if path == expected
    ));
    // A retry through another API must not fall back to another library.
    assert!(
        matches!(GrabResult::new(), Err(PylonError::DlOpenFailed { path, .. }) if path == expected)
    );
}
