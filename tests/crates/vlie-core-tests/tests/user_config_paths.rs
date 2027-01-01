// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use vlie_core::user_config_path::{HomePlatform, resolve_user_config_dir};

#[test]
fn user_config_dir_prefers_xdg_config_home() {
    let xdg = std::env::temp_dir().join("xdg");
    let home = std::env::temp_dir().join("home");
    assert_eq!(
        resolve_user_config_dir(
            Some(xdg.as_os_str()),
            Some(home.as_os_str()),
            None,
            HomePlatform::Unix
        ),
        Some(xdg.join("vlie"))
    );
}

#[test]
fn user_config_dir_falls_back_to_home_dot_config() {
    let home = std::env::temp_dir().join("home");
    for xdg in [None, Some(OsStr::new("")), Some(OsStr::new("relative"))] {
        assert_eq!(
            resolve_user_config_dir(xdg, Some(home.as_os_str()), None, HomePlatform::Unix),
            Some(home.join(".config").join("vlie"))
        );
    }
}

#[test]
fn user_config_dir_uses_userprofile_on_windows_when_home_unset() {
    let profile = std::env::temp_dir().join("profile");
    for home in [None, Some(OsStr::new("")), Some(OsStr::new("relative"))] {
        assert_eq!(
            resolve_user_config_dir(
                None,
                home,
                Some(profile.as_os_str()),
                HomePlatform::Windows
            ),
            Some(profile.join(".config").join("vlie"))
        );
        assert_eq!(
            resolve_user_config_dir(None, home, Some(profile.as_os_str()), HomePlatform::Unix),
            None
        );
    }
}

#[test]
fn user_config_dir_ignores_empty_and_relative_values() {
    for value in [None, Some(OsStr::new("")), Some(OsStr::new("relative"))] {
        for platform in [HomePlatform::Unix, HomePlatform::Windows] {
            assert_eq!(resolve_user_config_dir(value, value, value, platform), None);
        }
    }
}
