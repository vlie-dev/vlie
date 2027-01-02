// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Logical workspace paths for source-file / module attribution, and the
//! user-level cache and configuration directories.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};

use smol_str::SmolStr;

/// The user's configured cache directory (`$XDG_CACHE_HOME/vlie`,
/// `%LOCALAPPDATA%\vlie`, `%USERPROFILE%\.cache\vlie`, or `$HOME/.cache/vlie`),
/// without falling back to the shared system temporary directory.
///
/// Empty and relative values count as unset. Returns `None` when no private
/// user cache root is configured.
pub fn configured_user_cache_dir() -> Option<PathBuf> {
    cache_dir(Platform::current(), |key| std::env::var_os(key))
}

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
    configured_user_cache_dir().unwrap_or_else(|| std::env::temp_dir().join("vlie"))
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
    use std::ffi::OsStr;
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
/// the verbatim prefix `\\?\`, with either separator, and with its ASCII
/// letters in any case. `text` must hold its paths as they are, since a
/// backslash doubled by an escape is no separator.
pub fn replace_root<'a>(text: &'a str, root: &str, marker: &str) -> Cow<'a, str> {
    let Some(root) = RootSpelling::of(root).filter(|root| !root.is_volume()) else {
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
///
/// A Unix directory has one name. A Windows directory is named with or without
/// the verbatim prefix `\\?\`, with either separator between any two parts, as
/// in the logical path `\\?\UNC\server\share/dir`, and with its ASCII letters
/// in any case.
#[derive(Clone, Copy, Debug)]
pub struct RootSpelling<'a> {
    /// What a Windows directory may start with, the longest first, and nothing
    /// for a Unix one.
    prefixes: &'static [&'static str],
    /// What follows the prefix, without a separator at the end.
    path: &'a str,
}

/// How a text writes the backslashes of its paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backslash {
    /// As they are.
    Plain,
    /// Doubled, as in a JSON string.
    Escaped,
}

impl Backslash {
    /// How the text writes one backslash.
    pub fn text(self) -> &'static str {
        match self {
            Self::Plain => "\\",
            Self::Escaped => "\\\\",
        }
    }
}

impl<'a> RootSpelling<'a> {
    /// The spellings of the absolute directory `root`, or `None` for a path
    /// relative to a drive.
    pub fn of(root: &'a str) -> Option<Self> {
        let windows = |prefixes, path: &'a str| Self {
            prefixes,
            path: path.trim_end_matches(['/', '\\']),
        };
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
            return Some(windows(&[r"\\?\UNC\", r"\\"], path));
        }
        if let [drive, b':', after @ ..] = rest.as_bytes()
            && drive.is_ascii_alphabetic()
        {
            return matches!(after, [b'/' | b'\\', ..]).then(|| windows(&[r"\\?\", ""], rest));
        }
        Some(Self {
            prefixes: &[],
            path: root.trim_end_matches('/'),
        })
    }

    /// Whether this is a Windows directory.
    pub fn is_windows(&self) -> bool {
        !self.prefixes.is_empty()
    }

    /// Whether this is a whole filesystem or drive. Only a separator after its
    /// spelling makes that the name of a directory.
    pub fn is_volume(&self) -> bool {
        self.path.is_empty() || self.is_windows() && self.path.ends_with(':')
    }

    /// The rest of `text` after the directory that it starts by naming. The
    /// rest may still continue the last name, so the caller checks its start.
    pub fn strip<'t>(&self, text: &'t str, backslash: Backslash) -> Option<&'t str> {
        if !self.is_windows() {
            return text.strip_prefix(self.path);
        }
        self.prefixes.iter().find_map(|prefix| {
            let rest = strip_windows_prefix(text, prefix, backslash)?;
            strip_windows_prefix(rest, self.path, backslash)
        })
    }

    /// The first range of `text` from `from` on that names the directory and
    /// that `whole` accepts.
    fn find(
        &self,
        text: &str,
        from: usize,
        whole: impl Fn(usize, usize) -> bool,
    ) -> Option<(usize, usize)> {
        text[from..]
            .char_indices()
            .map(|(at, _)| from + at)
            .find_map(|at| {
                let rest = self.strip(&text[at..], Backslash::Plain)?;
                let end = text.len() - rest.len();
                whole(at, end).then_some((at, end))
            })
    }
}

/// `text` after `prefix`, with the two compared as Windows compares paths.
fn strip_windows_prefix<'t>(text: &'t str, prefix: &str, backslash: Backslash) -> Option<&'t str> {
    let mut rest = text;
    for expected in prefix.chars() {
        rest = if matches!(expected, '/' | '\\') {
            rest.strip_prefix('/')
                .or_else(|| rest.strip_prefix(backslash.text()))?
        } else {
            let found = rest.chars().next()?;
            if !found.eq_ignore_ascii_case(&expected) {
                return None;
            }
            &rest[found.len_utf8()..]
        };
    }
    Some(rest)
}

/// The conventions [`user_cache_dir`] follows for the operating system.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Platform {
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
pub fn cache_dir(platform: Platform, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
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
/// `.` and `..` components, which no canonical VFS path has, are dropped, so a
/// path that may hold `..` is resolved on the file system first. A name that
/// isn't Unicode keeps its place with the replacement character for each part
/// of it that isn't.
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

/// What is left of the logical `path` below the logical directory `root`:
/// nothing for `root` itself, and `None` for a path outside it.
///
/// [`Path`] can't compare logical paths: after a Windows verbatim prefix it
/// takes `/` for a part of the name, so no logical path is below another.
pub fn below_logical_root<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(root)?;
    if rest.is_empty() || root.is_empty() || root.ends_with('/') {
        Some(rest)
    } else {
        rest.strip_prefix('/')
    }
}

/// Convert a slash-separated logical path back to a native filesystem path.
/// Windows verbatim paths require backslashes even when their logical form
/// uses slashes between components.
pub fn path_from_logical(path: &str) -> PathBuf {
    path_from_logical_for(Platform::current(), path)
}

fn path_from_logical_for(platform: Platform, path: &str) -> PathBuf {
    if platform == Platform::Windows && path.starts_with(r"\\?\") {
        return PathBuf::from(path.replace('/', "\\"));
    }
    PathBuf::from(path)
}

/// Joins `sub` onto `base`, normalizing relative `/`-separated paths only when
/// `base` is a Windows verbatim (`\\?\`) path.
///
/// Ordinary Unix and Windows paths delegate directly to [`Path::join`],
/// preserving native filesystem symlink and `..` resolution (for example,
/// `link/../module` resolves through `link`). Under a Windows verbatim prefix,
/// where Win32 disables separator and dot-segment normalization, relative
/// components are pushed with native separators, `.` is skipped, and `..` pops
/// a preceding normal component.
pub fn join_path(base: &Path, sub: &Path) -> PathBuf {
    join_path_for(base, sub, cfg!(windows))
}

fn join_path_for(base: &Path, sub: &Path, windows: bool) -> PathBuf {
    use std::path::Component;
    if !windows
        || !base.to_string_lossy().starts_with(r"\\?\")
        || sub.is_absolute()
        || sub.has_root()
    {
        return base.join(sub);
    }
    let mut out = base.to_path_buf();
    for comp in sub.components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(comp);
                }
            }
            Component::RootDir | Component::Prefix(_) => out.push(comp),
        }
    }
    out
}

/// Join a path to a base for later filesystem resolution, preserving parent
/// components even on Windows verbatim paths. Relative path separators are
/// converted to native separators under verbatim bases.
pub fn join_target_path(base: &Path, sub: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        if let Some(Component::Prefix(prefix)) = base.components().next()
            && prefix.kind().is_verbatim()
            && !matches!(sub.components().next(), Some(Component::Prefix(_)))
            && !sub.as_os_str().is_empty()
        {
            let start = if sub.has_root() {
                prefix.as_os_str()
            } else {
                base.as_os_str()
            };
            let mut joined: Vec<u16> = start.encode_wide().collect();
            let separator = u16::from(b'\\');
            if sub.has_root() && joined.last() != Some(&separator) {
                joined.push(separator);
            }
            for part in sub
                .components()
                .filter(|part| matches!(part, Component::Normal(_) | Component::ParentDir))
            {
                if joined.last() != Some(&separator) {
                    joined.push(separator);
                }
                joined.extend(part.as_os_str().encode_wide());
            }
            return PathBuf::from(OsString::from_wide(&joined));
        }
    }
    base.join(sub)
}

/// Make a target path absolute without resolving its parent components.
///
/// # Errors
/// Returns a filesystem error if the current directory cannot be determined.
pub fn absolute_target_path(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    #[cfg(windows)]
    {
        let mut components = path.components();
        if let Some(Component::Prefix(prefix)) = components.next() {
            // Resolve a drive-relative path's base directory alone, before
            // joining its remaining components.
            let base = std::path::absolute(Path::new(prefix.as_os_str()))?;
            return Ok(join_target_path(&base, components.as_path()));
        }
    }
    Ok(join_target_path(&std::env::current_dir()?, path))
}

/// Canonicalize an existing path, resolving symlinks before following each
/// parent component on every platform.
///
/// # Errors
/// Returns a filesystem error, including `NotFound` if a directory
/// preceding a parent component is missing.
pub fn canonical_existing_target(path: &Path) -> io::Result<PathBuf> {
    resolve_target_parents(path)?.canonicalize()
}

/// Resolve each parent component through the existing directory it follows.
/// In particular, Win32 normalizes ordinary dot segments before looking up
/// the file and verbatim paths bypass that normalization entirely. Returns
/// the spelling with its remaining suffix intact, even if that suffix is
/// missing or ends in a dangling symbolic link.
///
/// # Errors
/// Returns a filesystem error if a directory preceding a parent component
/// cannot be resolved, or rejects an invalid path component.
pub fn resolve_target_parents(path: &Path) -> io::Result<Cow<'_, Path>> {
    if !path.components().any(|part| part == Component::ParentDir) {
        return Ok(Cow::Borrowed(path));
    }
    let path = if path.is_absolute() {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(absolute_target_path(path)?)
    };
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unresolved path {}", path.display()),
        )
    };
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                let directory = resolved.canonicalize()?;
                if !directory.metadata()?.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotADirectory,
                        format!("unresolved path {}", path.display()),
                    ));
                }
                resolved = directory;
                resolved.pop();
            }
            Component::CurDir => {}
            Component::Normal(name) if is_path_name(name) => resolved.push(name),
            Component::Normal(_) => return Err(invalid()),
            other => resolved.push(other.as_os_str()),
        }
    }
    Ok(Cow::Owned(resolved))
}

/// A normal component interpreted alone must still be a single name. On
/// Windows, a drive-like name may otherwise replace the entire PathBuf.
pub fn is_path_name(name: &OsStr) -> bool {
    Path::new(name)
        .components()
        .eq(std::iter::once(Component::Normal(name)))
}

/// Resolve the name of a target even if the final file or directory has yet
/// to be created. Existing symbolic links, including dangling links, must
/// resolve successfully.
///
/// This derives a name and authorizes nothing: whatever opens the result
/// authorizes its own handle through `vlie_runtime::filesystem`.
///
/// # Errors
/// Returns the filesystem error or rejects a relative path or a path with
/// `..` after a missing directory.
pub fn canonical_target(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid absolute path {}", path.display()),
        ));
    }
    let resolved = resolve_target_parents(path).map_err(|error| {
        if matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ) {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unresolved path {}", path.display()),
            )
        } else {
            error
        }
    })?;
    let mut existing = resolved.as_ref();
    let mut missing = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut canonical) => {
                canonical.extend(missing.into_iter().rev());
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match existing.symlink_metadata() {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                    Ok(_) => return Err(error),
                }
                // Only plain, missing suffix names may be appended after
                // the existing prefix has resolved.
                let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("unresolved path {}", path.display()),
                    ));
                };
                if !is_path_name(name) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("invalid path component in {}", path.display()),
                    ));
                }
                missing.push(name);
                existing = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Require a canonical name to lie under one of the canonical roots. Like
/// [`canonical_target`], it judges a name and authorizes no open.
///
/// # Errors
/// Returns permission denied if no root contains the name.
pub fn require_under<'a>(path: &Path, roots: impl IntoIterator<Item = &'a Path>) -> io::Result<()> {
    if roots.into_iter().any(|root| path.starts_with(root)) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("path {} is outside the allowed roots", path.display()),
        ))
    }
}
