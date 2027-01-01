// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recovery operations (`restore` and `discard`) for interrupted runs under
//! `.vlie/transactions/<run>/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use vlie_runtime::filesystem;

use rustc_hash::FxHashSet;
use vlie_vfs::SourceEncoding;

use super::FaultHook;
use super::apply::record_parent;
use super::fs_ops::{flush_dir, hash_file_on_disk, restore_copy, symlink_target};
use super::manifest::{
    Manifest, ManifestEntry, backup_path, check_recovery_path, read_manifest, run_dir,
    validate_backup_name, validate_run_id,
};
use super::{RestoreOutcome, WriteError};

fn check_run_dir(workspace_root: &Path, run_id: &str) -> Result<PathBuf, WriteError> {
    validate_run_id(run_id).map_err(|source| WriteError::Io {
        path: run_dir(workspace_root, run_id),
        source,
    })?;
    let dir = run_dir(workspace_root, run_id);
    check_recovery_path(workspace_root, &dir).map_err(|source| WriteError::Io {
        path: dir.clone(),
        source,
    })?;
    if filesystem::is_confined() {
        if !exists(&dir)?
            || !filesystem::workspace_metadata(&dir)
                .map_err(|source| WriteError::Io {
                    path: dir.clone(),
                    source,
                })?
                .is_dir()
        {
            return Err(WriteError::RunNotFound {
                run_id: run_id.to_owned(),
            });
        }
        return Ok(dir);
    }
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = fs::read_link(&dir).map_err(|source| WriteError::Io {
                path: dir.clone(),
                source,
            })?;
            Err(WriteError::Symlink { path: dir, target })
        }
        Ok(meta) if meta.file_type().is_dir() => Ok(dir),
        Ok(_) => Err(WriteError::RunNotFound {
            run_id: run_id.to_owned(),
        }),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(WriteError::RunNotFound {
            run_id: run_id.to_owned(),
        }),
        Err(source) => Err(WriteError::Io { path: dir, source }),
    }
}

fn validate_manifest_paths(
    workspace_root: &Path,
    dir: &Path,
    manifest: &Manifest,
) -> Result<(), WriteError> {
    let check_target = |path: &Path| -> Result<(), WriteError> {
        check_recovery_path(workspace_root, path).map_err(|source| WriteError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if !filesystem::is_confined()
            && let Some(target) = symlink_target(path).map_err(|source| WriteError::Io {
                path: path.to_path_buf(),
                source,
            })?
        {
            return Err(WriteError::Symlink {
                path: path.to_path_buf(),
                target,
            });
        }
        Ok(())
    };
    let check_backup = |path: &Path, backup: &str| -> Result<(), WriteError> {
        validate_backup_name(backup).map_err(|source| WriteError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let backup_file = backup_path(dir, backup);
        check_recovery_path(workspace_root, &backup_file).map_err(|source| WriteError::Io {
            path: backup_file,
            source,
        })
    };
    for entry in &manifest.entries {
        match entry {
            ManifestEntry::Replace {
                path,
                backup,
                temp_path,
                ..
            } => {
                check_target(path)?;
                check_target(temp_path)?;
                check_backup(path, backup)?;
            }
            ManifestEntry::Create { path, .. } => {
                check_target(path)?;
            }
            ManifestEntry::Move {
                from, to, backup, ..
            } => {
                check_target(from)?;
                check_target(to)?;
                check_backup(from, backup)?;
            }
            ManifestEntry::Delete { path, backup, .. } => {
                check_target(path)?;
                check_backup(path, backup)?;
            }
        }
    }
    Ok(())
}

/// Restore an interrupted run from `.vlie/transactions/<run_id>/`.
///
/// Restores only files whose on-disk state matches what the run wrote, spares
/// any file edited, recreated, or deleted after the interruption and lists it
/// in [`RestoreOutcome::skipped`]. Removes the run directory when no conflicts
/// remain; when `skipped` is non-empty, keeps the run directory so backups
/// remain available until the caller invokes [`discard_unlocked`].
pub(crate) fn restore_unlocked<H: FaultHook>(
    workspace_root: &Path,
    run_id: &str,
    hook: &mut H,
) -> Result<RestoreOutcome, WriteError> {
    let dir = check_run_dir(workspace_root, run_id)?;
    let manifest = read_manifest(&dir).map_err(|source| WriteError::Io {
        path: dir.clone(),
        source,
    })?;
    validate_manifest_paths(workspace_root, &dir, &manifest)?;

    let mut outcome = RestoreOutcome::default();
    let mut touched_dirs = FxHashSet::default();
    let mut handled_by_move: FxHashSet<PathBuf> = FxHashSet::default();
    let replace_paths: FxHashSet<&Path> = manifest
        .entries
        .iter()
        .filter_map(|e| match e {
            ManifestEntry::Replace { path, .. } => Some(path.as_path()),
            _ => None,
        })
        .collect();

    // 1. Undo moves first so a file that was both replaced and moved is
    // verified against both `from` and `to`.
    for entry in &manifest.entries {
        let ManifestEntry::Move {
            from,
            to,
            backup,
            original_hash,
            written_hash,
            encoding,
        } = entry
        else {
            continue;
        };
        let enc = SourceEncoding::javac(Some(encoding));
        let from_exists = exists(from)?;
        let to_exists = exists(to)?;

        match (from_exists, to_exists) {
            (false, true) => {
                // Expected post-move state: `to` exists and `from` is absent.
                let current = hash_file_on_disk(to, &enc).map_err(|source| WriteError::Io {
                    path: to.clone(),
                    source,
                })?;
                if current == *written_hash {
                    let src = backup_path(&dir, backup);
                    hook.before_rollback_restore(from)
                        .and_then(|()| restore_copy(&src, from))
                        .and_then(|()| filesystem::remove_file(to))
                        .map_err(|source| WriteError::RestoreIncomplete {
                            path: to.clone(),
                            run_id: run_id.to_owned(),
                            source,
                        })?;
                    outcome.restored.push(from.clone());
                    record_parent(&mut touched_dirs, from);
                    record_parent(&mut touched_dirs, to);
                } else {
                    outcome.skipped.push(to.clone());
                }
                handled_by_move.insert(from.clone());
            }
            (true, true) => {
                // Conflict: `from` was recreated or modified after the move.
                // Never overwrite `from` or delete `to`; report both paths as skipped.
                outcome.skipped.push(from.clone());
                outcome.skipped.push(to.clone());
                handled_by_move.insert(from.clone());
            }
            (false, false) => {
                // Conflict: both `from` and `to` are missing.
                outcome.skipped.push(from.clone());
                handled_by_move.insert(from.clone());
            }
            (true, false) => {
                // Stopped before the move executed. If `from` also has a
                // Replace entry, step 2 handles it; otherwise verify `from`
                // still matches `original_hash`.
                if !replace_paths.contains(from.as_path()) {
                    let current =
                        hash_file_on_disk(from, &enc).map_err(|source| WriteError::Io {
                            path: from.clone(),
                            source,
                        })?;
                    if current != *original_hash {
                        outcome.skipped.push(from.clone());
                    }
                    handled_by_move.insert(from.clone());
                }
            }
        }
    }

    // 2. Undo replacements whose on-disk hash still equals `written_hash`.
    for entry in &manifest.entries {
        let ManifestEntry::Replace {
            path,
            backup,
            original_hash,
            written_hash,
            temp_path,
            encoding,
        } = entry
        else {
            continue;
        };
        let temp_exists = filesystem::workspace_path_exists(temp_path).map_err(|source| {
            WriteError::RestoreIncomplete {
                path: temp_path.clone(),
                run_id: run_id.to_owned(),
                source,
            }
        })?;
        if temp_exists {
            hook.before_rollback_temp_remove(temp_path)
                .and_then(|()| filesystem::remove_file(temp_path))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: temp_path.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            record_parent(&mut touched_dirs, temp_path);
        }
        if handled_by_move.contains(path) {
            continue;
        }
        if !exists(path)? {
            // Missing replacement path is a conflict, never silently ignored.
            outcome.skipped.push(path.clone());
            continue;
        }
        let enc = SourceEncoding::javac(Some(encoding));
        let current = hash_file_on_disk(path, &enc).map_err(|source| WriteError::Io {
            path: path.clone(),
            source,
        })?;
        if current == *written_hash {
            let src = backup_path(&dir, backup);
            hook.before_rollback_restore(path)
                .and_then(|()| restore_copy(&src, path))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: path.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            outcome.restored.push(path.clone());
            record_parent(&mut touched_dirs, path);
        } else if current != *original_hash {
            outcome.skipped.push(path.clone());
        }
    }

    // 3. Remove created files whose on-disk hash still equals `written_hash`.
    for entry in &manifest.entries {
        let ManifestEntry::Create {
            path,
            written_hash,
            encoding,
        } = entry
        else {
            continue;
        };
        if !exists(path)? {
            continue;
        }
        let enc = SourceEncoding::javac(Some(encoding));
        let current = hash_file_on_disk(path, &enc).map_err(|source| WriteError::Io {
            path: path.clone(),
            source,
        })?;
        if current == *written_hash {
            hook.before_rollback_restore(path)
                .and_then(|()| filesystem::remove_file(path))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: path.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            outcome.restored.push(path.clone());
            record_parent(&mut touched_dirs, path);
        } else {
            outcome.skipped.push(path.clone());
        }
    }

    // 4. Restore deleted files if the path is still absent.
    for entry in &manifest.entries {
        let ManifestEntry::Delete {
            path,
            backup,
            original_hash,
            encoding,
        } = entry
        else {
            continue;
        };
        if !exists(path)? {
            let src = backup_path(&dir, backup);
            hook.before_rollback_restore(path)
                .and_then(|()| restore_copy(&src, path))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: path.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            outcome.restored.push(path.clone());
            record_parent(&mut touched_dirs, path);
        } else {
            let enc = SourceEncoding::javac(Some(encoding));
            let current = hash_file_on_disk(path, &enc).map_err(|source| WriteError::Io {
                path: path.clone(),
                source,
            })?;
            if current != *original_hash {
                outcome.skipped.push(path.clone());
            }
        }
    }

    for touched in &touched_dirs {
        let touched_exists = filesystem::workspace_path_exists(touched).map_err(|source| {
            WriteError::RestoreIncomplete {
                path: touched.clone(),
                run_id: run_id.to_owned(),
                source,
            }
        })?;
        if touched_exists {
            hook.before_rollback_flush(touched)
                .and_then(|()| flush_dir(touched))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: touched.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            hook.on_dir_flush(touched);
        }
    }

    // Remove the run directory only when every entry resolved cleanly without
    // conflicts; otherwise keep the backups until the caller calls `discard`.
    if outcome.skipped.is_empty() {
        filesystem::remove_directory_tree(&dir)
            .map_err(|source| WriteError::Io { path: dir, source })?;
    }

    Ok(outcome)
}

/// Delete `.vlie/transactions/<run_id>/`.
pub(crate) fn discard_unlocked(workspace_root: &Path, run_id: &str) -> Result<(), WriteError> {
    let dir = check_run_dir(workspace_root, run_id)?;
    filesystem::remove_directory_tree(&dir).map_err(|source| WriteError::Io { path: dir, source })
}

fn exists(path: &Path) -> Result<bool, WriteError> {
    filesystem::workspace_path_exists(path).map_err(|source| WriteError::Io {
        path: path.to_path_buf(),
        source,
    })
}
