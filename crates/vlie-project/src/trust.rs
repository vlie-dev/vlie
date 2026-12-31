// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-user workspace trust list (`trust.toml`) stored outside every workspace.
//!
//! Vlie refuses to execute repository-controlled build scripts (`gradlew`,
//! `mvnw`, Gradle, Maven) until the user explicitly grants trust to the
//! workspace's canonical resolved root (REQ-0756, REQ-0758).

mod paths;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub(crate) use self::paths::strip_verbatim_prefix;
use self::paths::{
    normalize_existing_root, normalize_root_for_revoke, path_starts_with, paths_equal,
    resolve_trust_file, utc_now_iso8601,
};

/// File name of the per-user trust list inside [`vlie_common::user_config_dir`].
pub const TRUST_FILE_NAME: &str = "trust.toml";

/// File name of the exclusive lock file guarding updates to [`TRUST_FILE_NAME`].
const TRUST_LOCK_NAME: &str = "trust.lock";

/// How a caller's trust context interacts with the per-user trust list.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrustPolicy {
    /// Consult the per-user trust list (`trust.toml`).
    #[default]
    UserList,
    /// The caller explicitly trusted `SyncOptions::project_dir` (for example an
    /// editor sending `initializationOptions.trusted: true` or the corpus
    /// harness).
    ClientTrusted,
    /// The caller explicitly declared the workspace untrusted (for example an
    /// editor in Restricted Mode sending `initializationOptions.trusted: false`).
    ClientUntrusted,
}

/// One trusted workspace entry persisted in `trust.toml` (REQ-0758).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedWorkspace {
    /// The workspace's canonical resolved root path, with any Windows `\\?\`
    /// verbatim prefix stripped.
    pub root: PathBuf,
    /// ISO-8601 UTC timestamp recording when trust was granted.
    pub trusted_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustList {
    #[serde(default)]
    workspaces: Vec<TrustedWorkspace>,
}

/// Errors returned when reading or updating the per-user trust list.
#[derive(Debug, Error)]
pub enum TrustError {
    /// No per-user configuration directory could be determined.
    #[error("cannot determine per-user config directory; set XDG_CONFIG_HOME or HOME")]
    NoConfigDir,
    /// The trust list path resolves inside the workspace being granted or checked.
    #[error(
        "trust list path `{}` resolves inside workspace `{}`",
        config_path.display(),
        workspace.display()
    )]
    ConfigInsideWorkspace {
        /// Resolved path of `trust.toml`.
        config_path: PathBuf,
        /// Canonical root of the workspace.
        workspace: PathBuf,
    },
    /// The workspace root path could not be resolved on disk.
    #[error("cannot resolve workspace root `{}`", path.display())]
    InvalidRoot {
        /// Path supplied by the caller.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// The trust list file contains invalid TOML or unknown fields.
    #[error("cannot parse trust list `{}`", path.display())]
    Parse {
        /// Path to `trust.toml`.
        path: PathBuf,
        /// Underlying TOML parse error.
        #[source]
        source: toml::de::Error,
    },
    /// The trust list could not be serialized to TOML.
    #[error("cannot serialize trust list")]
    Serialize(#[from] toml::ser::Error),
    /// Filesystem I/O failure while reading, locking, or writing the trust list.
    #[error("trust list I/O error")]
    Io(#[from] std::io::Error),
}

/// Guard releasing an exclusive OS file lock on drop.
struct FileLockGuard(File);

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Acquire an exclusive OS lock on `path`, creating parent directories and the
/// lock file as needed.
fn lock_exclusive(path: &Path) -> Result<FileLockGuard, std::io::Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = vlie_common::filesystem::open_canonical_write(path)?;
    file.lock()?;
    Ok(FileLockGuard(file))
}

/// Returns whether `root` is present in the per-user trust list.
///
/// Fails closed (returns `false`) when no user config directory is known, when
/// `trust.toml` resolves inside `root`, when `root` cannot be canonicalized,
/// or when `trust.toml` is missing or malformed.
pub fn is_workspace_trusted(root: &Path) -> bool {
    let config_dir = vlie_common::user_config_dir();
    is_workspace_trusted_in(root, config_dir.as_deref())
}

/// Like [`is_workspace_trusted`], using an explicit per-user `config_dir`
/// instead of reading environment variables.
pub fn is_workspace_trusted_in(root: &Path, config_dir: Option<&Path>) -> bool {
    !vlie_common::filesystem::is_confined()
        && inspect_workspace_trust(root, config_dir).is_ok_and(|(_, trusted)| trusted)
}

/// Return the resolved trust-list path and whether it trusts this workspace.
///
/// # Errors
/// Returns the reason when the trust path cannot be resolved safely or its
/// contents cannot be read or parsed.
pub fn inspect_workspace_trust(
    root: &Path,
    config_dir: Option<&Path>,
) -> Result<(PathBuf, bool), TrustError> {
    require_unconfined()?;
    let config_dir = config_dir.ok_or(TrustError::NoConfigDir)?;
    let workspace = normalize_existing_root(root)?;
    let path = resolve_trust_file(config_dir, &workspace)?;
    let list = read_trust_list(&path)?;
    let trusted = list.workspaces.iter().any(|entry| {
        paths_equal(
            &strip_verbatim_prefix(&entry.root),
            &workspace.path,
            workspace.case_insensitive,
        )
    });
    Ok((path, trusted))
}

/// Record `root`'s canonical resolved path in the per-user trust list and
/// return the normalized path written.
///
/// # Errors
///
/// Returns [`TrustError`] if no user config directory is known, if `root`
/// cannot be canonicalized, if `trust.toml` resolves inside `root`, or if
/// reading or writing `trust.toml` fails.
pub fn trust_workspace(root: &Path) -> Result<PathBuf, TrustError> {
    let config_dir = vlie_common::user_config_dir();
    trust_workspace_in(root, config_dir.as_deref())
}

/// Like [`trust_workspace`], using an explicit per-user `config_dir`.
///
/// # Errors
///
/// See [`trust_workspace`].
pub fn trust_workspace_in(root: &Path, config_dir: Option<&Path>) -> Result<PathBuf, TrustError> {
    require_unconfined()?;
    let config_dir = config_dir.ok_or(TrustError::NoConfigDir)?;
    let workspace = normalize_existing_root(root)?;
    let trust_file = resolve_trust_file(config_dir, &workspace)?;
    let lock_path = trust_file
        .parent()
        .unwrap_or(config_dir)
        .join(TRUST_LOCK_NAME);
    let _lock = lock_exclusive(&lock_path)?;

    let mut list = read_trust_list(&trust_file)?;
    let now = utc_now_iso8601();
    if let Some(existing) = list.workspaces.iter_mut().find(|entry| {
        paths_equal(
            &strip_verbatim_prefix(&entry.root),
            &workspace.path,
            workspace.case_insensitive,
        )
    }) {
        existing.root = workspace.path.clone();
        existing.trusted_at = now;
    } else {
        list.workspaces.push(TrustedWorkspace {
            root: workspace.path.clone(),
            trusted_at: now,
        });
    }
    write_trust_list_atomic(&trust_file, &list)?;
    Ok(workspace.path)
}

/// Remove `root`'s resolved path from the per-user trust list.
///
/// Returns `Ok(true)` if an entry was removed, or `Ok(false)` if `root` was
/// not trusted.
///
/// # Errors
///
/// Returns [`TrustError`] if no user config directory is known, if `trust.toml`
/// resolves inside `root`, or if reading or writing `trust.toml` fails.
pub fn revoke_workspace(root: &Path) -> Result<bool, TrustError> {
    let config_dir = vlie_common::user_config_dir();
    revoke_workspace_in(root, config_dir.as_deref())
}

/// Like [`revoke_workspace`], using an explicit per-user `config_dir`.
///
/// # Errors
///
/// See [`revoke_workspace`].
pub fn revoke_workspace_in(root: &Path, config_dir: Option<&Path>) -> Result<bool, TrustError> {
    require_unconfined()?;
    let config_dir = config_dir.ok_or(TrustError::NoConfigDir)?;
    let workspace = normalize_root_for_revoke(root)?;
    let trust_file = resolve_trust_file(config_dir, &workspace)?;
    if !trust_file.exists() {
        return Ok(false);
    }
    let lock_path = trust_file
        .parent()
        .unwrap_or(config_dir)
        .join(TRUST_LOCK_NAME);
    let _lock = lock_exclusive(&lock_path)?;

    let mut list = read_trust_list(&trust_file)?;
    let before = list.workspaces.len();
    list.workspaces.retain(|entry| {
        !paths_equal(
            &strip_verbatim_prefix(&entry.root),
            &workspace.path,
            workspace.case_insensitive,
        )
    });
    if list.workspaces.len() == before {
        return Ok(false);
    }
    write_trust_list_atomic(&trust_file, &list)?;
    Ok(true)
}

/// Return all entries recorded in the per-user trust list.
///
/// Returns an empty list when no per-user config directory is known or when
/// `trust.toml` does not exist yet.
///
/// # Errors
///
/// Returns [`TrustError`] if `trust.toml` exists but cannot be read or parsed.
pub fn list_trusted_workspaces() -> Result<Vec<TrustedWorkspace>, TrustError> {
    let config_dir = vlie_common::user_config_dir();
    list_trusted_workspaces_in(config_dir.as_deref())
}

/// Like [`list_trusted_workspaces`], using an explicit per-user `config_dir`.
///
/// # Errors
///
/// See [`list_trusted_workspaces`].
pub fn list_trusted_workspaces_in(
    config_dir: Option<&Path>,
) -> Result<Vec<TrustedWorkspace>, TrustError> {
    require_unconfined()?;
    let Some(config_dir) = config_dir else {
        return Ok(Vec::new());
    };
    let config_dir = std::path::absolute(config_dir)?;
    let trust_file = vlie_common::filesystem::canonical_target(&config_dir)?.join(TRUST_FILE_NAME);
    let list = read_trust_list(&trust_file)?;
    Ok(list.workspaces)
}

/// Directory or file markers indicating a standalone VCS repository root
/// (including Git worktrees and submodules, where `.git` is a file).
const VCS_ROOT_MARKERS: [&str; 4] = [".git", ".hg", ".svn", ".jj"];

/// Returns whether `dir` itself carries a VCS root marker.
pub(crate) fn has_vcs_root_marker(dir: &Path) -> bool {
    VCS_ROOT_MARKERS
        .iter()
        .any(|marker| dir.join(marker).symlink_metadata().is_ok())
}

/// Returns whether `child` and `parent` canonicalize to the same directory.
pub(crate) fn same_canonical_root(a: &Path, b: &Path) -> bool {
    let Ok(na) = normalize_existing_root(a) else {
        return false;
    };
    let Ok(nb) = normalize_existing_root(b) else {
        return false;
    };
    paths_equal(
        &na.path,
        &nb.path,
        na.case_insensitive || nb.case_insensitive,
    )
}

/// Returns whether `child`'s canonical path lies at or inside `parent`'s
/// canonical path (after following symbolic links on both).
pub(crate) fn is_nested_under_canonical(child: &Path, parent: &Path) -> bool {
    let Ok(nc) = normalize_existing_root(child) else {
        return false;
    };
    let Ok(np) = normalize_existing_root(parent) else {
        return false;
    };
    path_starts_with(&nc.path, &np.path, np.case_insensitive)
}

/// Returns whether `child`'s canonical path crosses any nested VCS root
/// strictly beneath `parent`'s canonical path.
pub(crate) fn has_nested_vcs_root(child: &Path, parent: &Path) -> bool {
    let Ok(nc) = normalize_existing_root(child) else {
        return true;
    };
    let Ok(np) = normalize_existing_root(parent) else {
        return true;
    };
    if !path_starts_with(&nc.path, &np.path, np.case_insensitive) {
        return true;
    }
    let mut cursor = nc.path.as_path();
    while !paths_equal(cursor, &np.path, np.case_insensitive) {
        if has_vcs_root_marker(cursor) {
            return true;
        }
        let Some(next) = cursor.parent() else {
            break;
        };
        if next == cursor {
            break;
        }
        cursor = next;
    }
    false
}

fn require_unconfined() -> Result<(), TrustError> {
    if vlie_common::filesystem::is_confined() {
        return Err(TrustError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "workspace trust list is unavailable inside a confined worker",
        )));
    }
    Ok(())
}

fn read_trust_list(path: &Path) -> Result<TrustList, TrustError> {
    let mut file = match vlie_common::filesystem::open_canonical_read(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(TrustList::default()),
        Err(e) => return Err(TrustError::Io(e)),
    };
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    toml::from_str(text).map_err(|source| TrustError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn write_trust_list_atomic(path: &Path, list: &TrustList) -> Result<(), TrustError> {
    let encoded = toml::to_string_pretty(list)?;
    vlie_common::fs::write_atomic(path, |file| file.write_all(encoded.as_bytes()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_grant_lookup_list_and_revoke_roundtrip() {
        let cfg = tempfile::tempdir().unwrap();
        let ws = tempfile::tempdir().unwrap();

        assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
        assert!(
            list_trusted_workspaces_in(Some(cfg.path()))
                .unwrap()
                .is_empty()
        );

        let granted = trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
        assert!(is_workspace_trusted_in(ws.path(), Some(cfg.path())));
        assert!(is_workspace_trusted_in(&granted, Some(cfg.path())));
        assert!(is_workspace_trusted_in(
            &granted,
            Some(&cfg.path().join("."))
        ));
        assert!(
            list_trusted_workspaces_in(Some(&cfg.path().join("missing")))
                .unwrap()
                .is_empty()
        );

        // Re-trusting updates in place without creating duplicates.
        trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
        let listed = list_trusted_workspaces_in(Some(cfg.path())).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].root, granted);
        assert!(listed[0].trusted_at.ends_with('Z'));

        assert!(revoke_workspace_in(ws.path(), Some(cfg.path())).unwrap());
        assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
        assert!(!revoke_workspace_in(ws.path(), Some(cfg.path())).unwrap());
        let mut files: Vec<_> = fs::read_dir(cfg.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(files, [TRUST_LOCK_NAME, TRUST_FILE_NAME]);
    }

    #[test]
    fn missing_config_dir_trusts_nothing_and_refuses_grant() {
        let ws = tempfile::tempdir().unwrap();
        assert!(!is_workspace_trusted_in(ws.path(), None));
        assert!(list_trusted_workspaces_in(None).unwrap().is_empty());
        assert!(matches!(
            trust_workspace_in(ws.path(), None),
            Err(TrustError::NoConfigDir)
        ));
        assert!(matches!(
            revoke_workspace_in(ws.path(), None),
            Err(TrustError::NoConfigDir)
        ));
    }

    #[test]
    fn trust_file_inside_workspace_is_ignored_on_lookup_and_rejected_on_grant() {
        let ws = tempfile::tempdir().unwrap();
        let inside_cfg = ws.path().join(".config/vlie");
        fs::create_dir_all(&inside_cfg).unwrap();
        let canonical_ws = strip_verbatim_prefix(&fs::canonicalize(ws.path()).unwrap());
        // Even if the repository commits a trust.toml naming itself, lookup ignores it.
        let forged = toml::to_string_pretty(&TrustList {
            workspaces: vec![TrustedWorkspace {
                root: canonical_ws,
                trusted_at: "2026-12-19T00:00:00Z".into(),
            }],
        })
        .unwrap();
        fs::write(inside_cfg.join(TRUST_FILE_NAME), forged).unwrap();

        assert!(!is_workspace_trusted_in(ws.path(), Some(&inside_cfg)));
        assert!(matches!(
            trust_workspace_in(ws.path(), Some(&inside_cfg)),
            Err(TrustError::ConfigInsideWorkspace { .. })
        ));
    }

    #[test]
    fn exact_root_only_nested_clone_and_sibling_clone_stay_untrusted() {
        let cfg = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let outer = base.path().join("outer");
        let nested = outer.join("nested-clone");
        let sibling = base.path().join("outer-second-clone");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&sibling).unwrap();

        trust_workspace_in(&outer, Some(cfg.path())).unwrap();
        assert!(is_workspace_trusted_in(&outer, Some(cfg.path())));
        assert!(
            !is_workspace_trusted_in(&nested, Some(cfg.path())),
            "a clone nested under a trusted root must need its own grant"
        );
        assert!(
            !is_workspace_trusted_in(&sibling, Some(cfg.path())),
            "a second clone of the same repository must need its own grant"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_untrusted_directory_is_untrusted_even_at_previously_trusted_path() {
        let cfg = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let trusted_path = base.path().join("workspace");
        let untrusted_target = base.path().join("untrusted");
        fs::create_dir_all(&trusted_path).unwrap();
        fs::create_dir_all(&untrusted_target).unwrap();

        trust_workspace_in(&trusted_path, Some(cfg.path())).unwrap();
        assert!(is_workspace_trusted_in(&trusted_path, Some(cfg.path())));

        // Replace the trusted path with a symlink to an untrusted directory.
        fs::remove_dir(&trusted_path).unwrap();
        std::os::unix::fs::symlink(&untrusted_target, &trusted_path).unwrap();
        assert!(
            !is_workspace_trusted_in(&trusted_path, Some(cfg.path())),
            "a symlink pointing to an untrusted target must never inherit trust"
        );

        // Conversely, a symlink pointing to a trusted real target resolves to that target.
        let real_trusted = base.path().join("real-trusted");
        fs::create_dir_all(&real_trusted).unwrap();
        trust_workspace_in(&real_trusted, Some(cfg.path())).unwrap();
        let link_to_trusted = base.path().join("link-to-trusted");
        std::os::unix::fs::symlink(&real_trusted, &link_to_trusted).unwrap();
        assert!(is_workspace_trusted_in(&link_to_trusted, Some(cfg.path())));
    }

    #[cfg(unix)]
    #[test]
    fn config_parent_is_resolved_after_following_a_directory_link() {
        let base = tempfile::tempdir().unwrap();
        let workspace = base.path().join("repo");
        let child = workspace.join("child");
        fs::create_dir_all(&child).unwrap();
        let link = base.path().join("link");
        std::os::unix::fs::symlink(&child, &link).unwrap();
        let config = link.join("../vlie");

        // Check a missing directory as well as a list already present on disk.
        assert!(matches!(
            trust_workspace_in(&workspace, Some(&config)),
            Err(TrustError::ConfigInsideWorkspace { .. })
        ));
        assert!(!workspace.join("vlie").exists());
        let outside = base.path().join("user-config");
        trust_workspace_in(&workspace, Some(&outside)).unwrap();
        fs::rename(outside, workspace.join("vlie")).unwrap();
        assert!(!is_workspace_trusted_in(&workspace, Some(&config)));
        assert!(matches!(
            revoke_workspace_in(&workspace, Some(&config)),
            Err(TrustError::ConfigInsideWorkspace { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_config_dir_pointing_inside_workspace_is_ignored() {
        let base = tempfile::tempdir().unwrap();
        let ws = base.path().join("repo");
        let inside = ws.join("forged-config");
        fs::create_dir_all(&inside).unwrap();
        let canonical_ws = strip_verbatim_prefix(&fs::canonicalize(&ws).unwrap());
        let forged = toml::to_string_pretty(&TrustList {
            workspaces: vec![TrustedWorkspace {
                root: canonical_ws,
                trusted_at: "2026-12-19T00:00:00Z".into(),
            }],
        })
        .unwrap();
        fs::write(inside.join(TRUST_FILE_NAME), forged).unwrap();

        let outside_link = base.path().join("external-config");
        std::os::unix::fs::symlink(&inside, &outside_link).unwrap();

        assert!(!is_workspace_trusted_in(&ws, Some(&outside_link)));
        assert!(matches!(
            trust_workspace_in(&ws, Some(&outside_link)),
            Err(TrustError::ConfigInsideWorkspace { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn trust_read_refuses_a_directory_link_substituted_after_resolution() {
        let base = tempfile::tempdir().unwrap();
        let workspace = base.path().join("workspace");
        let config = base.path().join("config");
        let forged = workspace.join("config");
        fs::create_dir_all(&forged).unwrap();
        fs::create_dir(&config).unwrap();
        let root = normalize_existing_root(&workspace).unwrap();
        let list = TrustList {
            workspaces: vec![TrustedWorkspace {
                root: root.path.clone(),
                trusted_at: "2026-12-19T00:00:00Z".into(),
            }],
        };
        let encoded = toml::to_string_pretty(&list).unwrap();
        fs::write(config.join(TRUST_FILE_NAME), &encoded).unwrap();
        fs::write(forged.join(TRUST_FILE_NAME), &encoded).unwrap();
        let path = resolve_trust_file(&config, &root).unwrap();
        assert_eq!(read_trust_list(&path).unwrap(), list);
        fs::rename(&config, base.path().join("saved-config")).unwrap();
        std::os::unix::fs::symlink(&forged, &config).unwrap();
        assert!(read_trust_list(&path).is_err());
        assert!(!is_workspace_trusted_in(&workspace, Some(&config)));
    }

    #[test]
    fn unknown_fields_in_trust_toml_are_rejected() {
        let cfg = tempfile::tempdir().unwrap();
        let ws = tempfile::tempdir().unwrap();
        fs::write(
            cfg.path().join(TRUST_FILE_NAME),
            "unknown_key = true\n[[workspaces]]\nroot = \"/tmp\"\ntrusted_at = \"2026-01-01T00:00:00Z\"\n",
        )
        .unwrap();
        assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
        assert!(matches!(
            list_trusted_workspaces_in(Some(cfg.path())),
            Err(TrustError::Parse { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_trust_file_and_symlinked_lock_are_rejected() {
        let base = tempfile::tempdir().unwrap();
        let ws = base.path().join("repo");
        fs::create_dir_all(&ws).unwrap();
        let cfg = base.path().join("cfg");
        fs::create_dir_all(&cfg).unwrap();

        // Dangling symlink at `<cfg>/trust.toml` pointing inside workspace.
        let dangling_target = ws.join("nonexistent-trust.toml");
        std::os::unix::fs::symlink(&dangling_target, cfg.join(TRUST_FILE_NAME)).unwrap();
        assert!(matches!(
            trust_workspace_in(&ws, Some(&cfg)),
            Err(TrustError::ConfigInsideWorkspace { .. })
        ));
        fs::remove_file(cfg.join(TRUST_FILE_NAME)).unwrap();

        // Symlinked `trust.lock` must be refused.
        let outside = base.path().join("victim.lock");
        std::os::unix::fs::symlink(&outside, cfg.join(TRUST_LOCK_NAME)).unwrap();
        assert!(matches!(
            trust_workspace_in(&ws, Some(&cfg)),
            Err(TrustError::Io(ref e)) if e.kind() == std::io::ErrorKind::PermissionDenied
        ));
    }
}
