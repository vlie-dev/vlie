// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Logical workspace paths for source-file / module attribution, and the
//! user-level cache and configuration directories.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use smol_str::SmolStr;

/// Vlie's directory in the user's cache: where what Vlie keeps across
/// projects lives, such as decoded library stubs, extracted library sources
/// and a downloaded JDK, outside any repository.
///
/// The directory is `$XDG_CACHE_HOME/vlie` when that variable is set. Otherwise
/// it is `%LOCALAPPDATA%\vlie`, then `%USERPROFILE%\.cache\vlie` on Windows,
/// and `$HOME/.cache/vlie` elsewhere. With none of those set it falls back to
/// `vlie` under [`std::env::temp_dir`], so the result is always absolute and
/// never lands in the current directory. Empty and relative values count as unset.
pub fn user_cache_dir() -> PathBuf {
    cache_dir(Platform::current(), |key| std::env::var_os(key))
        .unwrap_or_else(|| std::env::temp_dir().join("vlie"))
}

/// The directory under `cache_root` where the worktrees of one repository
/// share what they cache: `<cache_root>/repos/<group_hex>`. `group_hex` is the
/// hexadecimal repository group id (`vlie_workspace::RepoGroupId`).
pub fn repo_group_cache_dir(cache_root: &Path, group_hex: &str) -> PathBuf {
    cache_root.join("repos").join(group_hex)
}

/// The conventions [`user_cache_dir`] follows for the operating system.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Platform {
    /// `%LOCALAPPDATA%`, then `%USERPROFILE%\.cache`.
    Windows,
    /// `$HOME/.cache`.
    Unix,
}

impl Platform {
    /// The platform this build runs on.
    fn current() -> Platform {
        if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Unix
        }
    }
}

/// The cache directory `platform`'s conventions give for the environment
/// `var` reads, or `None` when no variable they consult is set.
fn cache_dir(platform: Platform, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |key: &str| {
        var(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = set("XDG_CACHE_HOME").or_else(|| match platform {
        Platform::Windows => {
            set("LOCALAPPDATA").or_else(|| set("USERPROFILE").map(|home| home.join(".cache")))
        }
        Platform::Unix => set("HOME").map(|home| home.join(".cache")),
    })?;
    Some(base.join("vlie"))
}

/// Platform environment rules for resolving the user's home directory.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum HomePlatform {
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
/// or `~/.config/vlie` when `XDG_CONFIG_HOME` is unset or empty (falling back
/// to `%USERPROFILE%` on Windows).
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

fn resolve_user_config_dir(
    xdg_config_home: Option<&OsStr>,
    home: Option<&OsStr>,
    userprofile: Option<&OsStr>,
    platform: HomePlatform,
) -> Option<PathBuf> {
    fn non_empty(value: Option<&OsStr>) -> Option<&OsStr> {
        value.filter(|v| !v.is_empty())
    }
    if let Some(xdg) = non_empty(xdg_config_home) {
        return Some(PathBuf::from(xdg).join("vlie"));
    }
    let home = non_empty(home)
        .or_else(|| (platform == HomePlatform::Windows).then(|| non_empty(userprofile))?)?;
    Some(PathBuf::from(home).join(".config").join("vlie"))
}

/// Turns an on-disk file path into the `/`-separated logical path stored on
/// `SourceFile::path` and used for source-root / module attribution.
///
/// The path's components are joined with `/` (a leading `/` and a Windows drive
/// prefix are preserved), so an absolute on-disk path is used verbatim rather
/// than being made workspace-relative. Module attribution is purely
/// prefix-based — a `module-info.java` at `<dir>/module-info.java` owns every
/// file whose logical path starts with `<dir>/` — so any convention works as
/// long as every file in a single database shares it. Both the initial
/// workspace bootstrap and the incremental change pipeline call this, keeping
/// bootstrap-interned and later-created files mutually consistent.
///
/// `.` / `..` components (which never appear in canonicalized VFS paths) are
/// dropped.
pub fn logical_path(path: &Path) -> SmolStr {
    use std::path::Component;
    let mut out = String::new();
    for comp in path.components() {
        match comp {
            Component::RootDir => out.push('/'),
            Component::Prefix(p) => out.push_str(&p.as_os_str().to_string_lossy()),
            Component::Normal(s) => {
                if !out.is_empty() && !out.ends_with('/') {
                    out.push('/');
                }
                out.push_str(&s.to_string_lossy());
            }
            Component::CurDir | Component::ParentDir => {}
        }
    }
    SmolStr::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn repo_group_cache_dir_is_under_repos() {
        assert_eq!(
            repo_group_cache_dir(Path::new("/c/vlie"), "ab12"),
            Path::new("/c/vlie/repos/ab12")
        );
    }

    #[test]
    fn user_cache_dir_is_absolute() {
        assert!(user_cache_dir().is_absolute());
    }

    #[test]
    fn absolute_path_joined_with_slashes() {
        let p = logical_path(Path::new("/project/moduleA/com/Foo.java"));
        assert_eq!(p.as_str(), "/project/moduleA/com/Foo.java");
    }

    #[test]
    fn module_info_is_prefix_of_members() {
        let mi = logical_path(Path::new("/p/moduleA/module-info.java"));
        let member = logical_path(Path::new("/p/moduleA/com/Foo.java"));
        let dir = mi.strip_suffix("/module-info.java").unwrap();
        assert!(member.starts_with(&format!("{dir}/")));
    }

    #[test]
    fn relative_path_no_leading_slash() {
        let p = logical_path(Path::new("moduleA/com/Foo.java"));
        assert_eq!(p.as_str(), "moduleA/com/Foo.java");
    }

    #[test]
    fn user_config_dir_prefers_xdg_config_home() {
        let dir = resolve_user_config_dir(
            Some(OsStr::new("/xdg/cfg")),
            Some(OsStr::new("/home/alice")),
            Some(OsStr::new("C:\\Users\\alice")),
            HomePlatform::Unix,
        );
        assert_eq!(dir, Some(PathBuf::from("/xdg/cfg").join("vlie")));
    }

    #[test]
    fn user_config_dir_falls_back_to_home_dot_config() {
        let dir = resolve_user_config_dir(
            None,
            Some(OsStr::new("/home/alice")),
            None,
            HomePlatform::Unix,
        );
        assert_eq!(
            dir,
            Some(PathBuf::from("/home/alice").join(".config").join("vlie"))
        );
    }

    #[test]
    fn user_config_dir_uses_userprofile_on_windows_when_home_unset() {
        let win = resolve_user_config_dir(
            None,
            None,
            Some(OsStr::new("C:\\Users\\alice")),
            HomePlatform::Windows,
        );
        assert_eq!(
            win,
            Some(
                PathBuf::from("C:\\Users\\alice")
                    .join(".config")
                    .join("vlie")
            )
        );
        let unix = resolve_user_config_dir(
            None,
            None,
            Some(OsStr::new("C:\\Users\\alice")),
            HomePlatform::Unix,
        );
        assert_eq!(unix, None);
    }

    #[test]
    fn user_config_dir_ignores_empty_values_and_returns_none_without_home() {
        let from_home = resolve_user_config_dir(
            Some(OsStr::new("")),
            Some(OsStr::new("/home/alice")),
            None,
            HomePlatform::Unix,
        );
        assert_eq!(
            from_home,
            Some(PathBuf::from("/home/alice").join(".config").join("vlie"))
        );

        let none_unix = resolve_user_config_dir(
            Some(OsStr::new("")),
            Some(OsStr::new("")),
            Some(OsStr::new("/ignored")),
            HomePlatform::Unix,
        );
        assert_eq!(none_unix, None);

        let none_windows = resolve_user_config_dir(
            None,
            Some(OsStr::new("")),
            Some(OsStr::new("")),
            HomePlatform::Windows,
        );
        assert_eq!(none_windows, None);
    }
}
