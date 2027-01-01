// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Platform environment rules for resolving the user's home directory.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HomePlatform {
    Unix,
    Windows,
}

impl HomePlatform {
    const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

/// Vlie's directory in the user's configuration root: `$XDG_CONFIG_HOME/vlie`,
/// or `~/.config/vlie` when `XDG_CONFIG_HOME` is unset, empty or relative
/// (falling back to `%USERPROFILE%` on Windows).
///
/// Returns `None` when no home directory is known, because a relative fallback
/// would land inside the workspace being checked.
pub fn user_config_dir() -> Option<PathBuf> {
    resolve_user_config_dir(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("USERPROFILE").as_deref(),
        HomePlatform::current(),
    )
}

pub fn resolve_user_config_dir(
    xdg_config_home: Option<&OsStr>,
    home: Option<&OsStr>,
    userprofile: Option<&OsStr>,
    platform: HomePlatform,
) -> Option<PathBuf> {
    fn absolute(value: Option<&OsStr>) -> Option<&Path> {
        value.map(Path::new).filter(|path| path.is_absolute())
    }
    if let Some(xdg) = absolute(xdg_config_home) {
        return Some(xdg.join("vlie"));
    }
    let home = absolute(home)
        .or_else(|| (platform == HomePlatform::Windows).then(|| absolute(userprofile))?)?;
    Some(home.join(".config").join("vlie"))
}
