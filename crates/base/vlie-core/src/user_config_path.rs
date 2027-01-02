// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The user-level configuration directory.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::path::Platform;

/// Vlie's directory in the user's configuration root: `$XDG_CONFIG_HOME/vlie`,
/// or `~/.config/vlie` when `XDG_CONFIG_HOME` is unset, empty or relative
/// (falling back to `%USERPROFILE%` on Windows).
///
/// Returns `None` when no home directory is known, because a relative fallback
/// would land inside the workspace being checked.
pub fn user_config_dir() -> Option<PathBuf> {
    user_config_dir_in(Platform::current(), |key| std::env::var_os(key))
}

/// The configuration directory `platform`'s conventions give for the
/// environment `var` reads, as [`user_config_dir`] gives it for the process.
pub fn user_config_dir_in(
    platform: Platform,
    var: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let set = |key: &str| {
        var(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let root = set("XDG_CONFIG_HOME").or_else(|| {
        let home = match platform {
            Platform::Windows => set("HOME").or_else(|| set("USERPROFILE")),
            Platform::Unix => set("HOME"),
        };
        home.map(|home| home.join(".config"))
    })?;
    Some(root.join("vlie"))
}
