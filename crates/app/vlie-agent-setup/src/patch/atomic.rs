// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic file replacement, symlink resolution, writer locking, and no-clobber
//! `.bak` backup helpers.

use std::fs::File;
use std::fs::Metadata;
use std::io::Read as _;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

use super::FilePatchResult;
use super::PatchError;
use super::PatchResult;
use super::unified_diff;

/// Maximum symlink indirections followed when resolving a dangling symlink.
const MAX_SYMLINK_DEPTH: usize = 40;

/// Returns the `.bak` backup path for `path` by appending `.bak` to its file
/// name (for example `settings.json` -> `settings.json.bak`).
#[must_use]
pub fn backup_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

#[derive(Debug)]
pub(super) struct ResolvedTarget {
    pub path: PathBuf,
    pub existed: bool,
}

/// Resolves `path` without swallowing metadata errors. If `path` is a symlink,
/// resolves to the symlink's target so atomic rename updates the target rather
/// than replacing the symlink itself.
pub(super) fn resolve_target(path: &Path) -> Result<ResolvedTarget, PatchError> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ResolvedTarget {
                path: path.to_path_buf(),
                existed: false,
            });
        }
        Err(source) => {
            return Err(PatchError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    if !meta.file_type().is_symlink() {
        return Ok(ResolvedTarget {
            path: path.to_path_buf(),
            existed: true,
        });
    }

    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(ResolvedTarget {
            path: canonical,
            existed: true,
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let resolved = resolve_dangling_symlink(path)?;
            Ok(ResolvedTarget {
                path: resolved,
                existed: false,
            })
        }
        Err(source) => Err(PatchError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Resolve a symlink chain even when its final target does not exist.
///
/// # Errors
/// Returns a filesystem error or an error when the symlink depth is exceeded.
pub fn resolve_dangling_symlink(path: &Path) -> Result<PathBuf, PatchError> {
    let mut current = path.to_path_buf();
    for _ in 0..MAX_SYMLINK_DEPTH {
        let meta = match std::fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(current),
            Err(source) => {
                return Err(PatchError::Io {
                    path: current,
                    source,
                });
            }
        };
        if !meta.file_type().is_symlink() {
            return Ok(current);
        }
        let link = std::fs::read_link(&current).map_err(|source| PatchError::Io {
            path: current.clone(),
            source,
        })?;
        current = if link.is_absolute() {
            link
        } else {
            current
                .parent()
                .map_or_else(|| link.clone(), |parent| parent.join(&link))
        };
    }
    Err(PatchError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "too many levels of symbolic links",
        ),
    })
}

/// Applies `patch_fn` to `target` under an exclusive advisory file lock when
/// `target` exists, binding the `.bak` copy to the exact bytes read, verifying
/// no concurrent replacement occurred, and publishing `.bak` without clobber.
pub(super) fn apply_file_write<P, H>(
    target: &ResolvedTarget,
    diff_label: &str,
    backup: bool,
    patch_fn: P,
    before_persist: H,
) -> Result<FilePatchResult, PatchError>
where
    P: FnOnce(&str) -> Result<PatchResult, PatchError>,
    H: FnOnce(&Path) -> std::io::Result<()>,
{
    if target.existed {
        apply_existing_file(&target.path, diff_label, backup, patch_fn, before_persist)
    } else {
        apply_new_file(&target.path, diff_label, patch_fn, before_persist)
    }
}

fn apply_existing_file<P, H>(
    path: &Path,
    diff_label: &str,
    backup: bool,
    patch_fn: P,
    before_persist: H,
) -> Result<FilePatchResult, PatchError>
where
    P: FnOnce(&str) -> Result<PatchResult, PatchError>,
    H: FnOnce(&Path) -> std::io::Result<()>,
{
    let file = File::open(path).map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut lock = fd_lock::RwLock::new(file);
    let mut guard = lock.write().map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    let locked_meta = guard.metadata().map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let snapshot = FileSnapshot::from_metadata(&locked_meta);

    let mut before_bytes = Vec::new();
    guard
        .read_to_end(&mut before_bytes)
        .map_err(|source| PatchError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    let before = String::from_utf8(before_bytes).map_err(|err| PatchError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, err),
    })?;

    let outcome = patch_fn(&before)?;
    if !outcome.changed {
        return Ok(FilePatchResult {
            changed: false,
            diff: String::new(),
            backup_created: None,
        });
    }

    let diff = unified_diff(diff_label, &before, &outcome.content);
    let parent = parent_dir(path);
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|source| PatchError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    temp.write_all(outcome.content.as_bytes())
        .map_err(|source| PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.as_file()
        .set_permissions(locked_meta.permissions())
        .map_err(|source| PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.as_file().sync_all().map_err(|source| PatchError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;

    before_persist(temp.path()).map_err(|source| PatchError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;
    #[cfg(feature = "test-utils")]
    crate::faults::at(crate::faults::Point::BeforePublish, path).map_err(|source| {
        PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        }
    })?;

    // Reject if another writer replaced or modified the path concurrently.
    let current_meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(PatchError::Conflict {
                path: path.to_path_buf(),
            });
        }
        Err(source) => {
            return Err(PatchError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if FileSnapshot::from_metadata(&current_meta) != snapshot {
        return Err(PatchError::Conflict {
            path: path.to_path_buf(),
        });
    }

    let backup_created = if backup {
        let bak = backup_path(path);
        write_backup_noclobber(&bak, before.as_bytes(), &locked_meta.permissions(), parent)?
    } else {
        None
    };

    crate::atomic_output::publish(temp, path).map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    sync_dir(parent);

    drop(guard);
    Ok(FilePatchResult {
        changed: true,
        diff,
        backup_created,
    })
}

fn apply_new_file<P, H>(
    path: &Path,
    diff_label: &str,
    patch_fn: P,
    before_persist: H,
) -> Result<FilePatchResult, PatchError>
where
    P: FnOnce(&str) -> Result<PatchResult, PatchError>,
    H: FnOnce(&Path) -> std::io::Result<()>,
{
    let outcome = patch_fn("")?;
    if !outcome.changed {
        return Ok(FilePatchResult {
            changed: false,
            diff: String::new(),
            backup_created: None,
        });
    }

    let diff = unified_diff(diff_label, "", &outcome.content);
    let parent = parent_dir(path);
    std::fs::create_dir_all(parent).map_err(|source| PatchError::Io {
        path: parent.to_path_buf(),
        source,
    })?;

    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|source| PatchError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    temp.write_all(outcome.content.as_bytes())
        .map_err(|source| PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.as_file().sync_all().map_err(|source| PatchError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;

    before_persist(temp.path()).map_err(|source| PatchError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;
    #[cfg(feature = "test-utils")]
    crate::faults::at(crate::faults::Point::BeforePublish, path).map_err(|source| {
        PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        }
    })?;

    match temp.persist_noclobber(path) {
        Ok(_) => {
            sync_dir(parent);
            Ok(FilePatchResult {
                changed: true,
                diff,
                backup_created: None,
            })
        }
        Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(PatchError::Conflict {
                path: path.to_path_buf(),
            })
        }
        Err(err) => Err(PatchError::Io {
            path: path.to_path_buf(),
            source: err.error,
        }),
    }
}

/// Deletes an existing file under an exclusive advisory lock only if its
/// bytes still equal `expected_before` and its metadata snapshot has not
/// changed concurrently.
pub(super) fn delete_existing_file(path: &Path, expected_before: &str) -> Result<(), PatchError> {
    let file = File::open(path).map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut lock = fd_lock::RwLock::new(file);
    let mut guard = lock.write().map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    let locked_meta = guard.metadata().map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let snapshot = FileSnapshot::from_metadata(&locked_meta);

    let mut current_bytes = Vec::new();
    guard
        .read_to_end(&mut current_bytes)
        .map_err(|source| PatchError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    let current = String::from_utf8(current_bytes).map_err(|err| PatchError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, err),
    })?;
    if current != expected_before {
        return Err(PatchError::Conflict {
            path: path.to_path_buf(),
        });
    }

    #[cfg(feature = "test-utils")]
    crate::faults::at(crate::faults::Point::BeforeRemove, path).map_err(|source| {
        PatchError::Io {
            path: path.to_path_buf(),
            source,
        }
    })?;

    let current_meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(PatchError::Conflict {
                path: path.to_path_buf(),
            });
        }
        Err(source) => {
            return Err(PatchError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if FileSnapshot::from_metadata(&current_meta) != snapshot {
        return Err(PatchError::Conflict {
            path: path.to_path_buf(),
        });
    }

    std::fs::remove_file(path).map_err(|source| PatchError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    drop(guard);
    Ok(())
}

fn write_backup_noclobber(
    bak: &Path,
    original_bytes: &[u8],
    permissions: &std::fs::Permissions,
    parent: &Path,
) -> Result<Option<PathBuf>, PatchError> {
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|source| PatchError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    temp.write_all(original_bytes)
        .map_err(|source| PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.as_file()
        .set_permissions(permissions.clone())
        .map_err(|source| PatchError::Io {
            path: temp.path().to_path_buf(),
            source,
        })?;
    temp.as_file().sync_all().map_err(|source| PatchError::Io {
        path: temp.path().to_path_buf(),
        source,
    })?;

    match temp.persist_noclobber(bak) {
        Ok(_) => Ok(Some(bak.to_path_buf())),
        Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(err) => Err(PatchError::Io {
            path: bak.to_path_buf(),
            source: err.error,
        }),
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
