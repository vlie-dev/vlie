// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Directory locking, path confinement, regular-file verification, and
//! conflict-aware atomic file operations for Agent Skills (`REQ-6225`).

use std::fs::File;
use std::fs::Metadata;
use std::fs::OpenOptions;
use std::io;
use std::io::Read as _;
use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

use super::SkillsError;
use super::manifest::sha256_hex;

/// Advisory lock file serializing mutating skill operations within one directory.
pub const LOCK_FILE_NAME: &str = ".vlie-skills.lock";

/// Runs `f` while holding an exclusive per-directory advisory lock on
/// `<dir>/.vlie-skills.lock`. The lock file keeps its identity across
/// installations and uninstalls so waiters always acquire the same lock.
pub(super) fn with_dir_lock<T>(
    dir: &Path,
    create_dir: bool,
    f: impl FnOnce() -> Result<T, SkillsError>,
) -> Result<T, SkillsError> {
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(SkillsError::Io {
                path: dir.to_path_buf(),
                source: io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "skills root path is not a directory",
                ),
            });
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !create_dir {
                return f();
            }
            std::fs::create_dir_all(dir).map_err(|source| SkillsError::Io {
                path: dir.to_path_buf(),
                source,
            })?;
        }
        Err(source) => {
            return Err(SkillsError::Io {
                path: dir.to_path_buf(),
                source,
            });
        }
    }

    let lock_path = dir.join(LOCK_FILE_NAME);
    ensure_not_symlink_or_special(&lock_path)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|source| SkillsError::Io {
            path: lock_path.clone(),
            source,
        })?;
    let mut lock = fd_lock::RwLock::new(file);
    let _guard = lock.write().map_err(|source| SkillsError::Io {
        path: lock_path.clone(),
        source,
    })?;
    f()
}

/// Outcome of a conflict-aware tracked file replacement.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ReplaceOutcome {
    /// On-disk bytes already matched the desired payload; no write performed.
    AlreadyMatches,
    /// On-disk bytes differed from the recorded manifest digest; file kept untouched.
    ModifiedLocally,
    /// Untouched (or forced) tracked file was atomically replaced.
    Replaced,
}

/// What replacing `current` with `payload` does to a tracked file whose
/// recorded digest is `expected_sha256` (`None` to overwrite any content).
pub(super) fn classify_replacement(
    current: &[u8],
    expected_sha256: Option<&str>,
    payload: &[u8],
) -> ReplaceOutcome {
    if current == payload {
        ReplaceOutcome::AlreadyMatches
    } else if expected_sha256.is_some_and(|expected| sha256_hex(current) != expected) {
        ReplaceOutcome::ModifiedLocally
    } else {
        ReplaceOutcome::Replaced
    }
}

/// Resolves `rel_path` under `root`, verifying that every existing intermediate
/// component strictly inside `root` is a real directory (never a symlink) and
/// that the resolved path remains confined to `root`.
pub(super) fn resolve_confined_path(root: &Path, rel_path: &str) -> Result<PathBuf, SkillsError> {
    let mut current = root.to_path_buf();
    let segments: Vec<&str> = rel_path.split('/').collect();
    let dir_segments = &segments[..segments.len().saturating_sub(1)];

    for segment in dir_segments {
        current.push(segment);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SkillsError::SymlinkNotAllowed { path: current });
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(SkillsError::NotRegularFile { path: current });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(SkillsError::Io {
                    path: current,
                    source,
                });
            }
        }
    }

    if let Some(file_name) = segments.last() {
        current.push(file_name);
    }

    // Defense in depth: if the parent exists, confirm its canonical path lies
    // within the canonical skills root.
    if let (Ok(canonical_root), Some(parent)) = (std::fs::canonicalize(root), current.parent())
        && let Ok(canonical_parent) = std::fs::canonicalize(parent)
        && !canonical_parent.starts_with(&canonical_root)
    {
        return Err(SkillsError::SymlinkNotAllowed {
            path: parent.to_path_buf(),
        });
    }

    Ok(current)
}

/// Reads a regular file strictly confined inside `root`, returning `Ok(None)` if
/// absent and rejecting symlinks or non-regular files.
pub(super) fn read_confined_regular_file_if_exists(
    root: &Path,
    target: &Path,
) -> Result<Option<Vec<u8>>, SkillsError> {
    if !target.starts_with(root) {
        return Err(SkillsError::SymlinkNotAllowed {
            path: target.to_path_buf(),
        });
    }
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(SkillsError::SymlinkNotAllowed {
                path: target.to_path_buf(),
            });
        }
        Ok(meta) if !meta.is_file() => {
            return Err(SkillsError::NotRegularFile {
                path: target.to_path_buf(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(SkillsError::Io {
                path: target.to_path_buf(),
                source,
            });
        }
    }

    std::fs::read(target)
        .map(Some)
        .map_err(|source| SkillsError::Io {
            path: target.to_path_buf(),
            source,
        })
}

/// Returns whether a confined target exists as a regular file, rejecting
/// symlinks and non-regular files.
pub(super) fn inspect_confined_target(
    root: &Path,
    rel_path: &str,
) -> Result<(PathBuf, bool), SkillsError> {
    let target = resolve_confined_path(root, rel_path)?;
    match std::fs::symlink_metadata(&target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(SkillsError::SymlinkNotAllowed { path: target })
        }
        Ok(meta) if !meta.is_file() => Err(SkillsError::NotRegularFile { path: target }),
        Ok(_) => Ok((target, true)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((target, false)),
        Err(source) => Err(SkillsError::Io {
            path: target,
            source,
        }),
    }
}

/// Creates a new confined skill file atomically using `persist_noclobber`,
/// returning [`SkillsError::Conflict`] if another writer created it concurrently.
pub(super) fn create_confined_file(
    root: &Path,
    rel_path: &str,
    payload: &[u8],
) -> Result<(), SkillsError> {
    let target = ensure_confined_parent_dirs(root, rel_path)?;
    ensure_target_absent_and_safe(&target)?;

    let parent = parent_dir(&target);
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|source| SkillsError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    temp.write_all(payload).map_err(|source| SkillsError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;
    temp.as_file()
        .sync_all()
        .map_err(|source| SkillsError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;

    #[cfg(feature = "test-utils")]
    crate::faults::at(crate::faults::Point::BeforePublish, &target).map_err(|source| {
        SkillsError::Io {
            path: target.clone(),
            source,
        }
    })?;

    match temp.persist_noclobber(&target) {
        Ok(_) => {
            sync_dir(parent);
            Ok(())
        }
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            Err(SkillsError::Conflict { path: target })
        }
        Err(error) => Err(SkillsError::Io {
            path: target,
            source: error.error,
        }),
    }
}

/// Replaces an existing tracked confined file atomically under an exclusive file
/// lock with snapshot verification, preventing silent clobbering of concurrent
/// local edits.
///
/// When `expected_sha256` is `Some(digest)` and the locked file's bytes do not
/// match `digest` (and differ from `payload`), returns
/// [`ReplaceOutcome::ModifiedLocally`] without modifying the file.
pub(super) fn replace_confined_file(
    root: &Path,
    rel_path: &str,
    expected_sha256: Option<&str>,
    payload: &[u8],
) -> Result<ReplaceOutcome, SkillsError> {
    let (target, exists) = inspect_confined_target(root, rel_path)?;
    if !exists {
        return Err(SkillsError::Conflict { path: target });
    }

    let file = File::open(&target).map_err(|source| SkillsError::Io {
        path: target.clone(),
        source,
    })?;
    let mut lock = fd_lock::RwLock::new(file);
    let mut guard = lock.write().map_err(|source| SkillsError::Io {
        path: target.clone(),
        source,
    })?;

    let locked_meta = guard.metadata().map_err(|source| SkillsError::Io {
        path: target.clone(),
        source,
    })?;
    let snapshot = FileSnapshot::from_metadata(&locked_meta);

    let mut current_bytes = Vec::new();
    guard
        .read_to_end(&mut current_bytes)
        .map_err(|source| SkillsError::Io {
            path: target.clone(),
            source,
        })?;

    let outcome = classify_replacement(&current_bytes, expected_sha256, payload);
    if outcome != ReplaceOutcome::Replaced {
        return Ok(outcome);
    }

    let parent = parent_dir(&target);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    let mode = {
        let mode = locked_meta.permissions().mode() & 0o777;
        options.mode(mode);
        mode
    };

    let mut temp = tempfile::Builder::new()
        .make_in(parent, |temp_path| options.open(temp_path))
        .map_err(|source| SkillsError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    temp.write_all(payload).map_err(|source| SkillsError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    temp.as_file()
        .set_permissions(std::fs::Permissions::from_mode(mode))
        .map_err(|source| SkillsError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.as_file()
        .sync_all()
        .map_err(|source| SkillsError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;

    #[cfg(feature = "test-utils")]
    crate::faults::at(crate::faults::Point::BeforePublish, &target).map_err(|source| {
        SkillsError::Io {
            path: target.clone(),
            source,
        }
    })?;

    // Reject if another writer modified, removed, or replaced the path concurrently.
    let current_meta = match std::fs::symlink_metadata(&target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(SkillsError::SymlinkNotAllowed { path: target });
        }
        Ok(meta) if !meta.is_file() => {
            return Err(SkillsError::NotRegularFile { path: target });
        }
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(SkillsError::Conflict { path: target });
        }
        Err(source) => {
            return Err(SkillsError::Io {
                path: target,
                source,
            });
        }
    };
    if FileSnapshot::from_metadata(&current_meta) != snapshot {
        return Err(SkillsError::Conflict { path: target });
    }

    crate::atomic_output::publish(temp, &target).map_err(|source| SkillsError::Io {
        path: target.clone(),
        source,
    })?;
    sync_dir(parent);
    drop(guard);
    Ok(ReplaceOutcome::Replaced)
}

/// Removes a confined regular file (ignoring `NotFound`) and prunes now-empty
/// real parent directories strictly inside `root`.
///
/// When `expected_sha256` is `Some(digest)`, acquires an exclusive advisory
/// lock on the target, verifies that its raw bytes match `digest` and that its
/// metadata snapshot has not changed concurrently before unlinking.
pub(super) fn remove_confined_file(
    root: &Path,
    rel_path: &str,
    expected_sha256: Option<&str>,
) -> Result<bool, SkillsError> {
    let (target, exists) = inspect_confined_target(root, rel_path)?;
    if !exists {
        prune_empty_parents(root, target.parent());
        return Ok(false);
    }

    if let Some(expected) = expected_sha256 {
        let file = match File::open(&target) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                prune_empty_parents(root, target.parent());
                return Ok(false);
            }
            Err(source) => {
                return Err(SkillsError::Io {
                    path: target,
                    source,
                });
            }
        };
        let mut lock = fd_lock::RwLock::new(file);
        let mut guard = lock.write().map_err(|source| SkillsError::Io {
            path: target.clone(),
            source,
        })?;

        let locked_meta = guard.metadata().map_err(|source| SkillsError::Io {
            path: target.clone(),
            source,
        })?;
        let snapshot = FileSnapshot::from_metadata(&locked_meta);

        let mut current_bytes = Vec::new();
        guard
            .read_to_end(&mut current_bytes)
            .map_err(|source| SkillsError::Io {
                path: target.clone(),
                source,
            })?;
        if sha256_hex(&current_bytes) != expected {
            return Err(SkillsError::Conflict { path: target });
        }

        #[cfg(feature = "test-utils")]
        crate::faults::at(crate::faults::Point::BeforeRemove, &target).map_err(|source| {
            SkillsError::Io {
                path: target.clone(),
                source,
            }
        })?;

        let current_meta = match std::fs::symlink_metadata(&target) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SkillsError::SymlinkNotAllowed { path: target });
            }
            Ok(meta) if !meta.is_file() => {
                return Err(SkillsError::NotRegularFile { path: target });
            }
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SkillsError::Conflict { path: target });
            }
            Err(source) => {
                return Err(SkillsError::Io {
                    path: target,
                    source,
                });
            }
        };
        if FileSnapshot::from_metadata(&current_meta) != snapshot {
            return Err(SkillsError::Conflict { path: target });
        }

        std::fs::remove_file(&target).map_err(|source| SkillsError::Io {
            path: target.clone(),
            source,
        })?;
        drop(guard);
        prune_empty_parents(root, target.parent());
        return Ok(true);
    }

    match std::fs::remove_file(&target) {
        Ok(()) => {
            prune_empty_parents(root, target.parent());
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            prune_empty_parents(root, target.parent());
            Ok(false)
        }
        Err(source) => Err(SkillsError::Io {
            path: target,
            source,
        }),
    }
}

/// Atomically writes `.vlie-skills.manifest.json` inside `root`, rejecting
/// symlinks and non-regular files.
pub(super) fn atomic_write_manifest_file(
    root: &Path,
    path: &Path,
    payload: &[u8],
) -> Result<(), SkillsError> {
    std::fs::create_dir_all(root).map_err(|source| SkillsError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    ensure_not_symlink_or_special(path)?;

    let parent = parent_dir(path);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    let mut existing_mode = None;

    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(SkillsError::SymlinkNotAllowed {
                path: path.to_path_buf(),
            });
        }
        if !meta.is_file() {
            return Err(SkillsError::NotRegularFile {
                path: path.to_path_buf(),
            });
        }
        #[cfg(unix)]
        {
            let mode = meta.permissions().mode() & 0o777;
            options.mode(mode);
            existing_mode = Some(mode);
        }
    }

    let mut temp = tempfile::Builder::new()
        .make_in(parent, |temp_path| options.open(temp_path))
        .map_err(|source| SkillsError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    temp.write_all(payload).map_err(|source| SkillsError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    if let Some(mode) = existing_mode {
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(mode))
            .map_err(|source| SkillsError::Io {
                path: temp.path().to_path_buf(),
                source,
            })?;
    }
    temp.as_file()
        .sync_all()
        .map_err(|source| SkillsError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    crate::atomic_output::publish(temp, path).map_err(|source| SkillsError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    sync_dir(parent);
    Ok(())
}

fn ensure_confined_parent_dirs(root: &Path, rel_path: &str) -> Result<PathBuf, SkillsError> {
    let mut current = root.to_path_buf();
    let segments: Vec<&str> = rel_path.split('/').collect();
    let dir_segments = &segments[..segments.len().saturating_sub(1)];

    for segment in dir_segments {
        current.push(segment);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SkillsError::SymlinkNotAllowed { path: current });
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(SkillsError::NotRegularFile { path: current });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                std::fs::create_dir(&current).map_err(|source| SkillsError::Io {
                    path: current.clone(),
                    source,
                })?;
            }
            Err(source) => {
                return Err(SkillsError::Io {
                    path: current,
                    source,
                });
            }
        }
    }

    if let Some(file_name) = segments.last() {
        current.push(file_name);
    }

    if let (Ok(canonical_root), Some(parent)) = (std::fs::canonicalize(root), current.parent())
        && let Ok(canonical_parent) = std::fs::canonicalize(parent)
        && !canonical_parent.starts_with(&canonical_root)
    {
        return Err(SkillsError::SymlinkNotAllowed {
            path: parent.to_path_buf(),
        });
    }

    Ok(current)
}

fn ensure_target_absent_and_safe(target: &Path) -> Result<(), SkillsError> {
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() => Err(SkillsError::SymlinkNotAllowed {
            path: target.to_path_buf(),
        }),
        Ok(meta) if !meta.is_file() => Err(SkillsError::NotRegularFile {
            path: target.to_path_buf(),
        }),
        Ok(_) => Err(SkillsError::Conflict {
            path: target.to_path_buf(),
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(SkillsError::Io {
            path: target.to_path_buf(),
            source,
        }),
    }
}

fn ensure_not_symlink_or_special(path: &Path) -> Result<(), SkillsError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(SkillsError::SymlinkNotAllowed {
            path: path.to_path_buf(),
        }),
        Ok(meta) if !meta.is_file() => Err(SkillsError::NotRegularFile {
            path: path.to_path_buf(),
        }),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(SkillsError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

pub(super) fn prune_empty_parents(root: &Path, mut current: Option<&Path>) {
    while let Some(dir) = current {
        if dir == root || !dir.starts_with(root) {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(dir) else {
            break;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FileSnapshot {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl FileSnapshot {
    fn from_metadata(meta: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;

        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            dev: meta.dev(),
            #[cfg(unix)]
            ino: meta.ino(),
        }
    }
}
