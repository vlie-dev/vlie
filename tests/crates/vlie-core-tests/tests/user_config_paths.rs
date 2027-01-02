// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use vlie_core::{Platform, user_config_dir, user_config_dir_in};

const PLATFORMS: [Platform; 2] = [Platform::Unix, Platform::Windows];

/// Values that count as unset.
const UNSET: [Option<&str>; 3] = [None, Some(""), Some("relative")];

/// The configuration directory on `platform` with these variables.
fn resolve(
    platform: Platform,
    xdg: Option<&str>,
    home: Option<&str>,
    profile: Option<&str>,
) -> Option<PathBuf> {
    user_config_dir_in(platform, |key| {
        match key {
            "XDG_CONFIG_HOME" => xdg,
            "HOME" => home,
            "USERPROFILE" => profile,
            _ => panic!("{key} says nothing about the configuration"),
        }
        .map(OsString::from)
    })
}

/// An absolute path of the system the test runs on.
fn absolute(name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    path.to_str().unwrap().to_owned()
}

#[test]
fn user_config_dir_prefers_xdg_config_home() {
    let (xdg, home, profile) = (absolute("xdg"), absolute("home"), absolute("profile"));
    for platform in PLATFORMS {
        assert_eq!(
            resolve(platform, Some(&xdg), Some(&home), Some(&profile)),
            Some(Path::new(&xdg).join("vlie")),
            "{platform:?}"
        );
    }
}

#[test]
fn user_config_dir_falls_back_to_home_dot_config() {
    let (home, profile) = (absolute("home"), absolute("profile"));
    for xdg in UNSET {
        for platform in PLATFORMS {
            assert_eq!(
                resolve(platform, xdg, Some(&home), Some(&profile)),
                Some(Path::new(&home).join(".config").join("vlie")),
                "{platform:?} {xdg:?}"
            );
        }
    }
}

#[test]
fn user_config_dir_uses_userprofile_on_windows_when_home_unset() {
    let profile = absolute("profile");
    for home in UNSET {
        assert_eq!(
            resolve(Platform::Windows, None, home, Some(&profile)),
            Some(Path::new(&profile).join(".config").join("vlie")),
            "{home:?}"
        );
        assert_eq!(
            resolve(Platform::Unix, None, home, Some(&profile)),
            None,
            "{home:?}"
        );
    }
}

#[test]
fn user_config_dir_ignores_empty_and_relative_values() {
    for value in UNSET {
        for platform in PLATFORMS {
            assert_eq!(
                resolve(platform, value, value, value),
                None,
                "{platform:?} {value:?}"
            );
        }
    }
}

/// The harness gives each test process a configuration root of its own.
#[test]
fn the_process_finds_its_directory_in_its_own_environment() {
    let root = std::env::var_os("XDG_CONFIG_HOME").expect("the harness sets a root");
    assert_eq!(user_config_dir(), Some(Path::new(&root).join("vlie")));
}
