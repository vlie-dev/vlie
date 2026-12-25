// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Logical workspace paths for source-file / module attribution, and the
//! user-level cache and configuration directories.

use std::borrow::Cow;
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

/// The path spelled by `bytes`, as `OsStr::as_encoded_bytes` gives them,
/// which need not be UTF-8 on Unix.
#[cfg(unix)]
pub fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(OsStr::from_bytes(bytes))
}

/// The path spelled by `bytes`, with invalid UTF-8 replaced.
#[cfg(not(unix))]
pub fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// `text` with the directory `root` replaced by `marker` wherever a path in
/// it lies at or below that directory, so text that differs between two
/// checkouts by their location alone becomes equal.
///
/// Only a whole path matches: `root` starts one, not continuing a longer
/// path, and ends at a separator, a quote or the end of a path list entry. A
/// missed match leaves the text naming its checkout, which is never wrong.
///
/// A Windows directory matches each way a tool spells it: with or without
/// the verbatim prefix `\\?\`, with either separator, and in any case. `text`
/// must hold its paths as they are, since a backslash doubled by an escape is
/// no separator.
pub fn replace_root<'a>(text: &'a str, root: &str, marker: &str) -> Cow<'a, str> {
    let Some(root) = RootSpelling::of(root) else {
        return Cow::Borrowed(text);
    };
    let starts = |before: Option<char>| {
        before.is_none_or(|c| !c.is_alphanumeric() && !"/\\._-~".contains(c))
    };
    let ends = |after: Option<char>| after.is_none_or(|c| "/\\\":;,".contains(c));
    let mut out = String::new();
    let mut copied = 0;
    while let Some((at, end)) = root.find(text, copied, |at, end| {
        starts(text[..at].chars().next_back()) && ends(text[end..].chars().next())
    }) {
        out.push_str(&text[copied..at]);
        out.push_str(marker);
        copied = end;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// How paths in a text may name one directory.
enum RootSpelling<'a> {
    /// The directory's exact text, which Unix paths have one of.
    Exact(&'a str),
    /// A Windows directory: `path` with either separator and in any case,
    /// after one of `prefixes`, the longest first.
    Windows {
        prefixes: &'static [&'static str],
        path: &'a str,
    },
}

impl<'a> RootSpelling<'a> {
    /// The spellings of the directory `root`, or `None` for the root of a
    /// whole filesystem or drive, which stands for no checkout.
    fn of(root: &'a str) -> Option<Self> {
        const SEPARATORS: [char; 2] = ['/', '\\'];
        let root = root.trim_end_matches(SEPARATORS);
        let (verbatim, rest) = match root.strip_prefix(r"\\?\") {
            Some(rest) => (true, rest),
            None => (false, root),
        };
        let share = if verbatim {
            rest.strip_prefix(r"UNC\")
        } else {
            rest.strip_prefix(r"\\")
        };
        if let Some(path) = share {
            return Some(Self::Windows {
                prefixes: &[r"\\?\UNC\", r"\\"],
                path,
            });
        }
        if let [drive, b':', after @ ..] = rest.as_bytes()
            && drive.is_ascii_alphabetic()
        {
            return matches!(after, [b'/' | b'\\', ..]).then_some(Self::Windows {
                prefixes: &[r"\\?\", ""],
                path: rest,
            });
        }
        (!root.is_empty()).then_some(Self::Exact(root))
    }

    /// The first range of `text` from `from` on that names the directory and
    /// that `whole` accepts.
    fn find(
        &self,
        text: &str,
        from: usize,
        whole: impl Fn(usize, usize) -> bool,
    ) -> Option<(usize, usize)> {
        match self {
            Self::Exact(path) => text[from..]
                .match_indices(path)
                .map(|(at, found)| (from + at, from + at + found.len()))
                .find(|&(at, end)| whole(at, end)),
            Self::Windows { prefixes, path } => text[from..]
                .char_indices()
                .map(|(at, _)| from + at)
                .find_map(|at| {
                    prefixes.iter().find_map(|prefix| {
                        let rest = strip_windows_prefix(&text[at..], prefix)?;
                        let rest = strip_windows_prefix(rest, path)?;
                        let end = text.len() - rest.len();
                        whole(at, end).then_some((at, end))
                    })
                }),
        }
    }
}

/// `text` after `prefix`, with the two compared as Windows compares paths.
fn strip_windows_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(prefix.len())?;
    let same =
        |a: u8, b: u8| a.eq_ignore_ascii_case(&b) || matches!((a, b), (b'/' | b'\\', b'/' | b'\\'));
    start
        .bytes()
        .zip(prefix.bytes())
        .all(|(a, b)| same(a, b))
        .then_some(rest)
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

    /// Each path of a path list and of quoted debug output is replaced, and a
    /// path that only shares the root's spelling is not.
    #[test]
    fn a_root_is_replaced_only_as_a_whole_path() {
        let cases = [
            ("/w/main", "@"),
            ("/w/main/src/A.java", "@/src/A.java"),
            ("[\"/w/main/a\", \"/w/main\"]", "[\"@/a\", \"@\"]"),
            (
                "-cp=/w/main/a.jar:/w/main:/m2/b.jar",
                "-cp=@/a.jar:@:/m2/b.jar",
            ),
            ("/w/main2/A.java", "/w/main2/A.java"),
            ("/home/w/main/A.java", "/home/w/main/A.java"),
        ];
        for (text, expected) in cases {
            assert_eq!(replace_root(text, "/w/main", "@"), expected, "{text}");
        }
        assert_eq!(replace_root("/a", "/", "@"), "/a", "the whole filesystem");
        assert_eq!(replace_root("/a\\b/c", "/a\\b", "@"), "@/c", "a Unix name");
        assert_eq!(replace_root("/W/main", "/w/main", "@"), "/W/main");
    }

    /// The canonical form of a Windows directory has a verbatim prefix, and a
    /// build tool writes the drive-letter form of it, with either separator.
    #[test]
    fn a_windows_root_is_replaced_in_each_spelling() {
        let drive = [
            (r"\\?\C:\w\main\src", r"@\src"),
            (r"C:\w\main\src\A.java", r"@\src\A.java"),
            (r"c:/w/Main/build", "@/build"),
            (r"\\?\C:/w/main/A.java", "@/A.java"),
            (
                r"-cp=C:\w\main\a.jar;C:\m2\b.jar",
                r"-cp=@\a.jar;C:\m2\b.jar",
            ),
            (r"C:\w\main", "@"),
            (r"C:\w\main2\A.java", r"C:\w\main2\A.java"),
            (r"D:\w\main\A.java", r"D:\w\main\A.java"),
        ];
        for root in [r"\\?\C:\w\main", r"C:\w\main\", r"\\?\C:/w/main"] {
            for (text, expected) in drive {
                assert_eq!(replace_root(text, root, "@"), expected, "{text} in {root}");
            }
        }
        let share = [
            (r"\\?\UNC\host\w\main\src", r"@\src"),
            (r"\\host\w\main\src", r"@\src"),
            (r"\\other\w\main\src", r"\\other\w\main\src"),
        ];
        for root in [r"\\?\UNC\host\w\main", r"\\host\w\main"] {
            for (text, expected) in share {
                assert_eq!(replace_root(text, root, "@"), expected, "{text} in {root}");
            }
        }
        assert_eq!(replace_root(r"C:\a", r"C:\", "@"), r"C:\a", "a whole drive");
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
