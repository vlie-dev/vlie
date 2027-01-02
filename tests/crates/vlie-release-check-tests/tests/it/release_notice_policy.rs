// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::PathBuf;

use vlie_release_check::{enabled, enabled_from, environment_enabled};
use vlie_test_mocks::MemoryConfigSource;

const OPT_OUTS: [&str; 3] = ["CI", "VLIE_NO_RELEASE_CHECK", "VLIE_BUNDLED_SERVER"];

/// Whatever a variable holds, its presence turns the worker off.
#[test]
fn a_variable_opts_out_before_the_configuration_is_read() {
    for key in OPT_OUTS {
        for value in ["1", "", "0", "false"] {
            let var = |name: &str| {
                assert!(OPT_OUTS.contains(&name), "{name} is read after an opt-out");
                (name == key).then(|| OsString::from(value))
            };
            assert!(!environment_enabled(var), "{key}={value:?}");
            assert!(!enabled(var), "{key}={value:?}");
            assert!(!enabled_from(var, &MemoryConfigSource::default()));
        }
    }
    assert!(environment_enabled(|_| None));
    let near = |name: &str| (name == "ci" || name == "VLIE_RELEASE_CHECK").then(OsString::new);
    assert!(environment_enabled(near));
}

/// Only an explicit `false` opts out, and a file that can't be read may hold
/// one.
#[test]
fn release_notice_opt_outs_are_absolute() {
    let home = if cfg!(windows) {
        PathBuf::from(r"C:\users\vlie-test")
    } else {
        PathBuf::from("/users/vlie-test")
    };
    let file = home.join("vlie").join(vlie_config::USER_CONFIG_FILE_NAME);
    for (text, expected) in [
        (None, true),
        (Some(&b""[..]), true),
        (Some(b"release_check = true"), true),
        (Some(b"[daemon]\nenabled = false"), true),
        (Some(b"release_check = false"), false),
        (Some(b"release_check = 0"), false),
        (Some(b"release_check = false\n["), false),
        (Some(b"\xff"), false),
    ] {
        let mut source = MemoryConfigSource::default();
        if let Some(text) = text {
            source.insert(&file, text);
        }
        let var = |key: &str| (key == "XDG_CONFIG_HOME").then(|| home.as_os_str().into());
        assert_eq!(enabled_from(var, &source), expected, "{text:?}");
    }
    assert!(enabled(|_| None), "a user without a configuration");
}
