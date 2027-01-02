// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-user workspace trust list (`trust.toml`) stored outside every workspace.
//!
//! Vlie refuses to execute repository-controlled build scripts (`gradlew`,
//! `mvnw`, Gradle, Maven) until the user explicitly grants trust to the
//! workspace's canonical resolved root (REQ-0756, REQ-0758).

/// Canonicalization and path checks for workspace trust.
pub mod paths;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use self::paths::normalize_existing_root_from;
use self::paths::{
    normalize_root_for_revoke_from, path_starts_with, paths_equal, resolve_trust_file_from,
    utc_now_iso8601,
};
pub use self::paths::{resolved_path, strip_verbatim_prefix};
use crate::discovery::{DiskPathIdentitySource, PathIdentitySource};

/// File name of the per-user trust list inside [`vlie_core::user_config_dir`].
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
/// Persisted trusted workspace list.
pub struct TrustList {
    #[serde(default)]
    pub workspaces: Vec<TrustedWorkspace>,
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
pub struct FileLockGuard(File);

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
    let file = vlie_runtime::filesystem::open_canonical_write(path)?;
    file.lock()?;
    Ok(FileLockGuard(file))
}

/// Authorized storage for the per-user trust list.
pub trait TrustStore {
    /// Update lease held throughout a read/modify/write.
    type Lock;
    /// Path identity observations.
    fn identity(&self) -> &dyn PathIdentitySource;
    /// Check whether the caller can access the store.
    fn require_access(&self) -> Result<(), TrustError>;
    /// Acquire the exclusive update lease.
    fn lock(&self, path: &Path) -> std::io::Result<Self::Lock>;
    /// Read the checked trust file.
    fn read(&self, path: &Path) -> std::io::Result<String>;
    /// Atomically publish the trust file.
    fn write(&self, path: &Path, text: &str) -> std::io::Result<()>;
    /// Check whether the trust file exists.
    fn exists(&self, path: &Path) -> bool;
    /// Current UTC timestamp.
    fn now(&self) -> String;
}

/// Local trust storage with canonical opens and an OS file lock.
pub struct DiskTrustStore;

impl TrustStore for DiskTrustStore {
    type Lock = FileLockGuard;

    fn identity(&self) -> &dyn PathIdentitySource {
        &DiskPathIdentitySource
    }
    fn require_access(&self) -> Result<(), TrustError> {
        require_unconfined()
    }
    fn lock(&self, path: &Path) -> std::io::Result<Self::Lock> {
        lock_exclusive(path)
    }
    fn read(&self, path: &Path) -> std::io::Result<String> {
        let mut file = vlie_runtime::filesystem::open_canonical_read(path)?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(text)
    }
    fn write(&self, path: &Path, text: &str) -> std::io::Result<()> {
        vlie_runtime::fs::write_atomic(path, |file| file.write_all(text.as_bytes()))
    }
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }
    fn now(&self) -> String {
        utc_now_iso8601()
    }
}

/// Returns whether `root` is present in the per-user trust list.
///
/// Fails closed (returns `false`) when no user config directory is known, when
/// `trust.toml` resolves inside `root`, when `root` cannot be canonicalized,
/// or when `trust.toml` is missing or malformed.
pub fn is_workspace_trusted(root: &Path) -> bool {
    let config_dir = vlie_core::user_config_dir();
    is_workspace_trusted_in(root, config_dir.as_deref())
}

/// Like [`is_workspace_trusted`], using an explicit per-user `config_dir`
/// instead of reading environment variables.
pub fn is_workspace_trusted_in(root: &Path, config_dir: Option<&Path>) -> bool {
    !vlie_runtime::filesystem::is_confined()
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
    inspect_workspace_trust_from(&DiskTrustStore, root, config_dir)
}

/// Apply trust policy to the supplied store.
///
/// # Errors
/// Returns a trust error if the store or workspace cannot be inspected safely.
pub fn inspect_workspace_trust_from(
    store: &impl TrustStore,
    root: &Path,
    config_dir: Option<&Path>,
) -> Result<(PathBuf, bool), TrustError> {
    store.require_access()?;
    let config_dir = config_dir.ok_or(TrustError::NoConfigDir)?;
    let workspace = normalize_existing_root_from(store.identity(), root)?;
    let path = resolve_trust_file_from(store.identity(), config_dir, &workspace)?;
    let list = read_trust_list_from(store, &path)?;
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
    let config_dir = vlie_core::user_config_dir();
    trust_workspace_in(root, config_dir.as_deref())
}

/// Like [`trust_workspace`], using an explicit per-user `config_dir`.
///
/// # Errors
///
/// See [`trust_workspace`].
pub fn trust_workspace_in(root: &Path, config_dir: Option<&Path>) -> Result<PathBuf, TrustError> {
    trust_workspace_in_from(&DiskTrustStore, root, config_dir)
}

/// Apply trust policy to the supplied store.
///
/// # Errors
/// Returns a trust error if the workspace cannot be resolved or the store cannot be updated.
pub fn trust_workspace_in_from(
    store: &impl TrustStore,
    root: &Path,
    config_dir: Option<&Path>,
) -> Result<PathBuf, TrustError> {
    store.require_access()?;
    let config_dir = config_dir.ok_or(TrustError::NoConfigDir)?;
    let workspace = normalize_existing_root_from(store.identity(), root)?;
    let trust_file = resolve_trust_file_from(store.identity(), config_dir, &workspace)?;
    let lock_path = trust_file
        .parent()
        .unwrap_or(config_dir)
        .join(TRUST_LOCK_NAME);
    let _lock = store.lock(&lock_path)?;

    let mut list = read_trust_list_from(store, &trust_file)?;
    let now = store.now();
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
    write_trust_list_atomic(store, &trust_file, &list)?;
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
    let config_dir = vlie_core::user_config_dir();
    revoke_workspace_in(root, config_dir.as_deref())
}

/// Like [`revoke_workspace`], using an explicit per-user `config_dir`.
///
/// # Errors
///
/// See [`revoke_workspace`].
pub fn revoke_workspace_in(root: &Path, config_dir: Option<&Path>) -> Result<bool, TrustError> {
    revoke_workspace_in_from(&DiskTrustStore, root, config_dir)
}

/// Apply trust policy to the supplied store.
///
/// # Errors
/// Returns a trust error if the root cannot be resolved or the store cannot be updated.
pub fn revoke_workspace_in_from(
    store: &impl TrustStore,
    root: &Path,
    config_dir: Option<&Path>,
) -> Result<bool, TrustError> {
    store.require_access()?;
    let config_dir = config_dir.ok_or(TrustError::NoConfigDir)?;
    let workspace = normalize_root_for_revoke_from(store.identity(), root)?;
    let trust_file = resolve_trust_file_from(store.identity(), config_dir, &workspace)?;
    if !store.exists(&trust_file) {
        return Ok(false);
    }
    let lock_path = trust_file
        .parent()
        .unwrap_or(config_dir)
        .join(TRUST_LOCK_NAME);
    let _lock = store.lock(&lock_path)?;

    let mut list = read_trust_list_from(store, &trust_file)?;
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
    write_trust_list_atomic(store, &trust_file, &list)?;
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
    let config_dir = vlie_core::user_config_dir();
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
    list_trusted_workspaces_in_from(&DiskTrustStore, config_dir)
}

/// Apply trust policy to the supplied store.
///
/// # Errors
/// Returns a trust error if the store cannot be accessed or decoded.
pub fn list_trusted_workspaces_in_from(
    store: &impl TrustStore,
    config_dir: Option<&Path>,
) -> Result<Vec<TrustedWorkspace>, TrustError> {
    store.require_access()?;
    let Some(config_dir) = config_dir else {
        return Ok(Vec::new());
    };
    let config_dir = store.identity().absolute(config_dir)?;
    let trust_file = vlie_core::path::canonical_target_from(store.identity(), &config_dir)?
        .join(TRUST_FILE_NAME);
    let list = read_trust_list_from(store, &trust_file)?;
    Ok(list.workspaces)
}

/// Directory or file markers indicating a standalone VCS repository root
/// (including Git worktrees and submodules, where `.git` is a file).
const VCS_ROOT_MARKERS: [&str; 4] = [".git", ".hg", ".svn", ".jj"];

/// Returns whether `dir` itself carries a VCS root marker.
pub fn has_vcs_root_marker(dir: &Path) -> bool {
    has_vcs_root_marker_from(&DiskPathIdentitySource, dir)
}

/// Apply repository root policy using supplied identity observations.
pub fn has_vcs_root_marker_from(identity: &dyn PathIdentitySource, dir: &Path) -> bool {
    VCS_ROOT_MARKERS
        .iter()
        .any(|marker| identity.entry_exists(&dir.join(marker)).is_ok())
}

/// Returns whether `a` and `b` canonicalize to the same directory.
pub fn same_canonical_root(a: &Path, b: &Path) -> bool {
    same_canonical_root_from(&DiskPathIdentitySource, a, b)
}

/// Apply repository root policy using supplied identity observations.
pub fn same_canonical_root_from(identity: &dyn PathIdentitySource, a: &Path, b: &Path) -> bool {
    let Ok(na) = normalize_existing_root_from(identity, a) else {
        return false;
    };
    let Ok(nb) = normalize_existing_root_from(identity, b) else {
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
pub fn is_nested_under_canonical(child: &Path, parent: &Path) -> bool {
    is_nested_under_canonical_from(&DiskPathIdentitySource, child, parent)
}

/// Apply repository root policy using supplied identity observations.
pub fn is_nested_under_canonical_from(
    identity: &dyn PathIdentitySource,
    child: &Path,
    parent: &Path,
) -> bool {
    let Ok(nc) = normalize_existing_root_from(identity, child) else {
        return false;
    };
    let Ok(np) = normalize_existing_root_from(identity, parent) else {
        return false;
    };
    path_starts_with(&nc.path, &np.path, np.case_insensitive)
}

/// Returns whether `child`'s canonical path crosses any nested VCS root
/// strictly beneath `parent`'s canonical path.
pub fn has_nested_vcs_root(child: &Path, parent: &Path) -> bool {
    has_nested_vcs_root_from(&DiskPathIdentitySource, child, parent)
}

/// Apply repository root policy using supplied identity observations.
pub fn has_nested_vcs_root_from(
    identity: &dyn PathIdentitySource,
    child: &Path,
    parent: &Path,
) -> bool {
    let Ok(nc) = normalize_existing_root_from(identity, child) else {
        return true;
    };
    let Ok(np) = normalize_existing_root_from(identity, parent) else {
        return true;
    };
    if !path_starts_with(&nc.path, &np.path, np.case_insensitive) {
        return true;
    }
    let mut cursor = nc.path.as_path();
    while !paths_equal(cursor, &np.path, np.case_insensitive) {
        if has_vcs_root_marker_from(identity, cursor) {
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
    if vlie_runtime::filesystem::is_confined() {
        return Err(TrustError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "workspace trust list is unavailable inside a confined worker",
        )));
    }
    Ok(())
}

pub fn read_trust_list(path: &Path) -> Result<TrustList, TrustError> {
    read_trust_list_from(&DiskTrustStore, path)
}

/// Decode the trust list through the authorized store.
///
/// # Errors
/// Returns a trust error if the file cannot be read or its TOML is invalid.
pub fn read_trust_list_from(store: &impl TrustStore, path: &Path) -> Result<TrustList, TrustError> {
    let text = match store.read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(TrustList::default()),
        Err(e) => return Err(TrustError::Io(e)),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    toml::from_str(text).map_err(|source| TrustError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn write_trust_list_atomic(
    store: &impl TrustStore,
    path: &Path,
    list: &TrustList,
) -> Result<(), TrustError> {
    let encoded = toml::to_string_pretty(list)?;
    store.write(path, &encoded)?;
    Ok(())
}
