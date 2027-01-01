// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public foundational data, language, and pure algorithm tests.

use vlie_test_support as _;

use std::ffi::OsString;
#[cfg(windows)]
use std::path::PathBuf;
use vlie_core::path::{Platform, cache_dir};

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |key| {
        pairs
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| OsString::from(value))
    }
}

#[test]
fn xdg_cache_home_wins_on_every_platform() {
    let base = std::env::temp_dir();
    let xdg = base.join("xdg");
    let home = base.join("home");
    let local = base.join("local");
    let vars = |key: &str| match key {
        "XDG_CACHE_HOME" => Some(xdg.clone().into_os_string()),
        "HOME" => Some(home.clone().into_os_string()),
        "LOCALAPPDATA" => Some(local.clone().into_os_string()),
        _ => None,
    };
    for platform in [Platform::Unix, Platform::Windows] {
        assert_eq!(cache_dir(platform, vars), Some(xdg.join("vlie")));
    }
}

#[test]
fn unix_uses_home_cache_when_xdg_is_relative() {
    let home = std::env::temp_dir().join("home");
    let env = |key: &str| match key {
        "HOME" => Some(home.clone().into_os_string()),
        "XDG_CACHE_HOME" => Some("relative".into()),
        _ => None,
    };
    assert_eq!(
        cache_dir(Platform::Unix, env),
        Some(home.join(".cache").join("vlie"))
    );
}

#[cfg(windows)]
#[test]
fn windows_prefers_local_app_data_then_user_profile() {
    let both = [
        ("LOCALAPPDATA", "C:/Users/u/AppData/Local"),
        ("USERPROFILE", "C:/Users/u"),
    ];
    assert_eq!(
        cache_dir(Platform::Windows, env(&both)),
        Some(PathBuf::from("C:/Users/u/AppData/Local/vlie"))
    );
    let profile = [("USERPROFILE", "C:/Users/u"), ("HOME", "/h")];
    assert_eq!(
        cache_dir(Platform::Windows, env(&profile)),
        Some(PathBuf::from("C:/Users/u/.cache/vlie"))
    );
}

#[test]
fn empty_variables_count_as_unset() {
    let vars = [("XDG_CACHE_HOME", ""), ("HOME", "")];
    assert_eq!(cache_dir(Platform::Unix, env(&vars)), None);
    assert_eq!(cache_dir(Platform::Windows, env(&vars)), None);
}
