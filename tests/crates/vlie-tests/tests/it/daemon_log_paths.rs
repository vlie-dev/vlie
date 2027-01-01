// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::PathBuf;
use vlie::daemon::{Platform, log_directory, log_name};
use vlie_ipc::DIRECTORY_VAR;

#[test]
fn the_log_is_in_the_platform_state_directory() {
    let root = if cfg!(windows) { r"C:\" } else { "/" };
    let at = |path: &str| PathBuf::from(format!("{root}{path}"));
    let find = |platform, set: &[(&str, &str)]| {
        log_directory(platform, |key| {
            set.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| match *value {
                    "" | "relative" => OsString::from(*value),
                    path => at(path).into_os_string(),
                })
        })
    };
    let home = [("HOME", "h")];
    assert_eq!(
        find(Platform::Linux, &home),
        Some(at("h").join(".local/state"))
    );
    assert_eq!(
        find(Platform::MacOs, &home),
        Some(at("h").join("Library/Logs"))
    );
    let state = [("HOME", "h"), ("XDG_STATE_HOME", "state")];
    assert_eq!(find(Platform::Linux, &state), Some(at("state")));
    let relative = [("HOME", "h"), ("XDG_STATE_HOME", "relative")];
    assert_eq!(
        find(Platform::Linux, &relative),
        Some(at("h").join(".local/state"))
    );
    let local = [("LOCALAPPDATA", "local"), ("USERPROFILE", "u")];
    assert_eq!(find(Platform::Windows, &local), Some(at("local")));
    assert_eq!(
        find(Platform::Windows, &local[1..]),
        Some(at("u").join("AppData/Local"))
    );
    let own = [("HOME", "h"), (DIRECTORY_VAR, "own")];
    assert_eq!(find(Platform::Linux, &own), Some(at("own")));
    assert_eq!(find(Platform::Linux, &[("HOME", "")]), None);
}

#[test]
fn a_build_id_names_one_file() {
    assert_eq!(
        log_name("1.0+a-b.dist.store2"),
        "vlied-1.0+a-b.dist.store2.log"
    );
    assert_eq!(log_name("../a\\b"), "vlied-.._a_b.log");
}
