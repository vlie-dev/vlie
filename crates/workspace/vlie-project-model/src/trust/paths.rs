// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical workspace-root normalization, Windows verbatim prefix stripping,
//! case-insensitive volume detection, and ISO-8601 UTC timestamp formatting.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{TRUST_FILE_NAME, TrustError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NormalizedRoot {
    /// Canonicalized path with any Windows `\\?\` prefix stripped.
    pub(super) path: PathBuf,
    /// Whether the filesystem holding `path` is case-insensitive.
    pub(super) case_insensitive: bool,
}

pub(super) fn normalize_existing_root(root: &Path) -> Result<NormalizedRoot, TrustError> {
    let raw = fs::canonicalize(root).map_err(|source| TrustError::InvalidRoot {
        path: root.to_path_buf(),
        source,
    })?;
    let case_insensitive = is_case_insensitive_volume(&raw);
    let path = strip_verbatim_prefix(&raw);
    Ok(NormalizedRoot {
        path,
        case_insensitive,
    })
}

/// Normalize `root` for revocation, falling back to canonicalizing its longest
/// existing ancestor if the workspace directory was already deleted from disk.
pub(super) fn normalize_root_for_revoke(root: &Path) -> Result<NormalizedRoot, TrustError> {
    match normalize_existing_root(root) {
        Ok(normalized) => Ok(normalized),
        Err(TrustError::InvalidRoot { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            let abs = make_absolute(root)?;
            let (resolved, case_insensitive) = canonicalize_longest_ancestor(&abs)?;
            Ok(NormalizedRoot {
                path: resolved,
                case_insensitive,
            })
        }
        Err(err) => Err(err),
    }
}

/// Resolve `<config_dir>/trust.toml` and verify it does not lie inside
/// `workspace`, protecting against repository-controlled `XDG_CONFIG_HOME`
/// values (such as `.envrc` or `mise.toml`) or symlinks into the workspace.
pub(super) fn resolve_trust_file(
    config_dir: &Path,
    workspace: &NormalizedRoot,
) -> Result<PathBuf, TrustError> {
    let abs_dir = make_absolute(config_dir)?;
    let abs_file = abs_dir.join(TRUST_FILE_NAME);
    let lexical_file = normalize_lexical(&abs_file);
    if path_starts_with(&lexical_file, &workspace.path, workspace.case_insensitive) {
        return Err(TrustError::ConfigInsideWorkspace {
            config_path: lexical_file,
            workspace: workspace.path.clone(),
        });
    }
    let resolved_dir = canonicalize_longest_ancestor_path(&abs_dir)?;
    if path_starts_with(&resolved_dir, &workspace.path, workspace.case_insensitive) {
        return Err(TrustError::ConfigInsideWorkspace {
            config_path: resolved_dir.join(TRUST_FILE_NAME),
            workspace: workspace.path.clone(),
        });
    }
    let resolved_file = canonicalize_longest_ancestor_path(&abs_file)?;
    if path_starts_with(&resolved_file, &workspace.path, workspace.case_insensitive) {
        return Err(TrustError::ConfigInsideWorkspace {
            config_path: resolved_file,
            workspace: workspace.path.clone(),
        });
    }
    // Keep the checked directory identity: a later open walks this
    // canonical spelling without following substituted links.
    Ok(resolved_dir.join(TRUST_FILE_NAME))
}

fn make_absolute(path: &Path) -> Result<PathBuf, std::io::Error> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

/// Canonicalize the longest existing ancestor of `abs_path`, following even
/// dangling symbolic links so a dangling link into a workspace cannot bypass
/// containment checks, and return the resolved path along with whether its
/// volume is case-insensitive.
fn canonicalize_longest_ancestor(abs_path: &Path) -> Result<(PathBuf, bool), std::io::Error> {
    let (canonical, missing) = resolve_longest_existing(abs_path)?;
    let case_insensitive = is_case_insensitive_volume(&canonical);
    let mut resolved = strip_verbatim_prefix(&canonical);
    resolved.extend(missing.into_iter().rev());
    Ok((resolved, case_insensitive))
}

/// Like [`canonicalize_longest_ancestor`], skipping the volume case-sensitivity
/// probe when the caller already knows it.
fn canonicalize_longest_ancestor_path(abs_path: &Path) -> Result<PathBuf, std::io::Error> {
    let (canonical, missing) = resolve_longest_existing(abs_path)?;
    let mut resolved = strip_verbatim_prefix(&canonical);
    resolved.extend(missing.into_iter().rev());
    Ok(resolved)
}

fn resolve_longest_existing(
    abs_path: &Path,
) -> Result<(PathBuf, Vec<std::ffi::OsString>), std::io::Error> {
    const MAX_SYMLINK_HOPS: usize = 40;
    // Let the filesystem resolve links before any following `..`. Collapsing
    // them first can check a different directory from the one we open.
    let mut current = abs_path.to_path_buf();
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut hops = 0usize;
    loop {
        match fs::canonicalize(&current) {
            Ok(canonical) => return Ok((canonical, missing)),
            Err(error) => {
                // Only plain, missing names can be appended safely. An
                // unresolved parent component has no known destination.
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(error);
                }
                if fs::symlink_metadata(&current).is_ok_and(|meta| meta.file_type().is_symlink()) {
                    hops += 1;
                    if hops > MAX_SYMLINK_HOPS {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "symbolic link depth exceeded",
                        ));
                    }
                    let target = fs::read_link(&current)?;
                    let next = if target.is_absolute() {
                        target
                    } else if let Some(parent) = current.parent() {
                        vlie_core::join_path(parent, &target)
                    } else {
                        target
                    };
                    current = next;
                    continue;
                }
                let (Some(name), Some(parent)) = (current.file_name(), current.parent()) else {
                    return Err(error);
                };
                missing.push(name.to_os_string());
                current = parent.to_path_buf();
            }
        }
    }
}

/// Resolve `.` and `..` segments lexically without touching the filesystem.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    strip_verbatim_prefix(&out)
}

/// Strip Windows verbatim path prefixes (`\\?\UNC\` -> `\\`, `\\?\` -> ``).
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    PathBuf::from(strip_windows_verbatim_str(text))
}

/// Resolve `path` by canonicalizing its deepest existing prefix, stripping any
/// Windows verbatim prefix, and reattaching any remaining non-existent suffix.
#[must_use]
pub fn resolved_path(path: &Path) -> PathBuf {
    let path = strip_verbatim_prefix(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize() {
            let mut out = strip_verbatim_prefix(&canonical);
            for part in rest.into_iter().rev() {
                match part {
                    std::path::Component::ParentDir => {
                        out.pop();
                    }
                    std::path::Component::CurDir => {}
                    other => out.push(other),
                }
            }
            return out;
        }
        let mut components = existing.components();
        let Some(last) = components.next_back() else {
            return path;
        };
        rest.push(last);
        existing = components.as_path();
    }
}

fn strip_windows_verbatim_str(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

/// Probe whether the volume holding `canonical` is case-insensitive (such as
/// APFS or NTFS by default) without writing to disk.
fn is_case_insensitive_volume(canonical: &Path) -> bool {
    #[cfg(unix)]
    let root_dev = {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(canonical).ok().map(|m| m.dev())
    };

    let mut current = canonical;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Some(name) = current.file_name().and_then(|n| n.to_str())
            && let Some(flipped_name) = flip_ascii_case(name)
            && let Some(parent) = current.parent()
        {
            let flipped_prefix = parent.join(&flipped_name);
            let is_symlink =
                fs::symlink_metadata(&flipped_prefix).is_ok_and(|m| m.file_type().is_symlink());
            if !is_symlink {
                let mut probe = flipped_prefix;
                for segment in tail.iter().rev() {
                    probe.push(segment);
                }
                if fs::canonicalize(&probe).is_ok_and(|resolved| resolved == canonical) {
                    return true;
                }
            }
            return false;
        }
        let Some(parent) = current.parent() else {
            return false;
        };
        if parent == current {
            return false;
        }
        #[cfg(unix)]
        if let Some(dev) = root_dev {
            use std::os::unix::fs::MetadataExt;
            if fs::metadata(parent).ok().map(|m| m.dev()) != Some(dev) {
                return false;
            }
        }
        if let Some(name) = current.file_name() {
            tail.push(name.to_os_string());
        }
        current = parent;
    }
}

/// Toggle ASCII letter case in `segment`, returning `None` if it has no ASCII
/// letters.
fn flip_ascii_case(segment: &str) -> Option<String> {
    if !segment.bytes().any(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let flipped: String = segment
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect();
    Some(flipped)
}

pub(super) fn paths_equal(a: &Path, b: &Path, case_insensitive: bool) -> bool {
    if !case_insensitive {
        return a == b;
    }
    let mut ca = a.components();
    let mut cb = b.components();
    loop {
        match (ca.next(), cb.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                if !components_equal_ci(x, y) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

pub(super) fn path_starts_with(path: &Path, base: &Path, case_insensitive: bool) -> bool {
    if !case_insensitive {
        return path.starts_with(base);
    }
    let mut cp = path.components();
    for base_comp in base.components() {
        let Some(path_comp) = cp.next() else {
            return false;
        };
        if !components_equal_ci(path_comp, base_comp) {
            return false;
        }
    }
    true
}

fn components_equal_ci(a: Component<'_>, b: Component<'_>) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

pub(super) fn utc_now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_unix_seconds_iso8601(secs)
}

/// Format Unix epoch seconds as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
fn format_unix_seconds_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hour = sod / 3_600;
    let minute = (sod % 3_600) / 60;
    let second = sod % 60;

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_verbatim_prefix_stripping_and_case_folding_helpers() {
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\Users\dev\repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\UNC\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(
            strip_windows_verbatim_str("/Users/dev/repo"),
            "/Users/dev/repo"
        );

        assert!(paths_equal(
            Path::new("/Users/Alice/Repo"),
            Path::new("/users/alice/repo"),
            true
        ));
        assert!(!paths_equal(
            Path::new("/Users/Alice/Repo"),
            Path::new("/users/alice/repo"),
            false
        ));
        assert!(path_starts_with(
            Path::new("/Users/Alice/Repo/.config/vlie/trust.toml"),
            Path::new("/users/alice/repo"),
            true
        ));
        assert!(!path_starts_with(
            Path::new("/Users/Alice/Repo-other/trust.toml"),
            Path::new("/users/alice/repo"),
            true
        ));
        assert_eq!(flip_ascii_case("AbC12"), Some("aBc12".into()));
        assert_eq!(flip_ascii_case("12345"), None);
    }

    #[test]
    fn iso8601_utc_timestamp_formats_known_dates() {
        assert_eq!(format_unix_seconds_iso8601(0), "1970-01-01T00:00:00Z");
        // 2000-02-29T12:34:56Z (leap year)
        assert_eq!(
            format_unix_seconds_iso8601(951_827_696),
            "2000-02-29T12:34:56Z"
        );
        // 2026-12-19T23:42:12Z
        assert_eq!(
            format_unix_seconds_iso8601(1_797_723_732),
            "2026-12-19T23:42:12Z"
        );
    }
}
