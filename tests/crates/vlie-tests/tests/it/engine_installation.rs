// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie::engine::{Broken, check_build};

#[test]
fn broken_display_formats_every_variant_with_installation_guidance() {
    let unlocated = Broken::Unlocated(std::io::Error::other("exe vanished")).to_string();
    assert!(
        unlocated.contains("cannot locate the vlie executable"),
        "{unlocated}"
    );
    assert!(unlocated.contains("exe vanished"), "{unlocated}");

    let missing = Broken::Missing(PathBuf::from("/opt/vlied")).to_string();
    assert!(
        missing.contains("the engine is missing at /opt/vlied"),
        "{missing}"
    );

    let unrunnable = Broken::Unrunnable(
        PathBuf::from("/opt/vlied"),
        std::io::Error::other("permission denied"),
    )
    .to_string();
    assert!(
        unrunnable.contains("cannot run the engine at /opt/vlied"),
        "{unrunnable}"
    );
    assert!(unrunnable.contains("permission denied"), "{unrunnable}");

    let mismatched =
        Broken::Mismatched(PathBuf::from("/opt/vlied"), "0.0.0+other".to_owned()).to_string();
    assert!(mismatched.contains("/opt/vlied"), "{mismatched}");
    assert!(mismatched.contains("0.0.0+other"), "{mismatched}");
    assert!(mismatched.contains(vlie::BUILD_ID), "{mismatched}");
}

#[cfg(unix)]
#[test]
fn check_build_reports_missing_unrunnable_empty_mismatched_and_matching_engines() {
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join("no-such-vlied");
    assert!(matches!(check_build(&absent), Err(Broken::Missing(_))));

    // Executing a directory fails with permission/access error -> Unrunnable.
    assert!(matches!(
        check_build(dir.path()),
        Err(Broken::Unrunnable(_, _))
    ));

    let write_script = |name: &str, body: &str| {
        let path = dir.path().join(name);
        vlie_test_support::write_executable(&path, body).unwrap();
        path
    };

    let empty = write_script("empty-vlied", "#!/bin/sh\nexit 1\n");
    let err = check_build(&empty).expect_err("empty output must fail");
    assert!(err.to_string().contains("it reported no build"), "{err}");

    let wrong = write_script("wrong-vlied", "#!/bin/sh\necho '0.0.0+wrong'\n");
    assert!(matches!(
        check_build(&wrong),
        Err(Broken::Mismatched(_, ref theirs)) if theirs == "0.0.0+wrong"
    ));

    let good = write_script(
        "good-vlied",
        &format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", vlie::BUILD_ID),
    );
    assert!(check_build(&good).is_ok());
}
