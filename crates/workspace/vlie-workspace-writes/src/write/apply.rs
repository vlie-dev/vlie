// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Four-step atomic write execution and rollback (`REQ-0648`).

use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::ContentHash;
use vlie_runtime::filesystem;

use super::FaultHook;
use super::fs_ops::{
    atomic_move_new, atomic_rename, flush_dir, open_create_new, open_exclusive_temp, restore_copy,
    write_and_sync, write_and_sync_temp,
};
use super::manifest::{
    Manifest, ManifestEntry, backup_path, write_backup_bytes, write_manifest_and_flush_tree,
};
use super::preflight::PreparedBatch;
use super::{WriteBatch, WriteError};

fn canonical_of<'a>(prepared: &'a PreparedBatch, path: &'a Path) -> &'a Path {
    prepared
        .canonical_paths
        .get(path)
        .map_or(path, PathBuf::as_path)
}

/// Step 1: durably copy every file that will be replaced, deleted, or moved
/// into `<run_dir>/files/`, persist `manifest.json`, and flush the backup
/// directory tree before any source file is mutated.
pub(crate) fn stage_backups_and_manifest<H: FaultHook>(
    workspace_root: &Path,
    dir: &Path,
    run_id: &str,
    batch: &WriteBatch,
    prepared: &PreparedBatch,
    hook: &mut H,
) -> Result<Manifest, WriteError> {
    let mut backup_names: FxHashMap<PathBuf, String> = FxHashMap::default();
    let mut next_backup = 0usize;
    let mut ensure_backup = |path: &Path, hook: &mut H| -> Result<String, WriteError> {
        let canon = canonical_of(prepared, path);
        if let Some(existing) = backup_names.get(canon) {
            return Ok(existing.clone());
        }
        // Re-authorize the target handle at staging time so a substitution
        // between preflight and staging (such as during the unsaved-buffer
        // query) fails before any backup or mutation is committed.
        let _authorized =
            filesystem::open_workspace_read(path).map_err(|source| WriteError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        let orig = prepared
            .original_files
            .get(canon)
            .ok_or_else(|| WriteError::Io {
                path: path.to_path_buf(),
                source: io::Error::new(io::ErrorKind::NotFound, "missing verified backup snapshot"),
            })?;
        let name = format!("{next_backup}.bak");
        next_backup += 1;
        write_backup_bytes(&orig.bytes, &orig.permissions, dir, &name, hook).map_err(|source| {
            WriteError::Io {
                path: path.to_path_buf(),
                source,
            }
        })?;
        backup_names.insert(canon.to_path_buf(), name.clone());
        Ok(name)
    };

    let mut entries = Vec::new();
    let mut written_hashes: FxHashMap<&Path, ContentHash> = FxHashMap::default();

    for (rep, temp_path) in batch.replacements.iter().zip(prepared.temp_paths.iter()) {
        let backup = ensure_backup(&rep.path, hook)?;
        let written_hash = ContentHash::of(&rep.new_text);
        written_hashes.insert(canonical_of(prepared, &rep.path), written_hash);
        entries.push(ManifestEntry::Replace {
            path: canonical_of(prepared, &rep.path).to_path_buf(),
            backup,
            original_hash: rep.expected_hash,
            written_hash,
            temp_path: temp_path.clone(),
            encoding: rep.encoding.name().to_owned(),
        });
    }

    for create in &batch.creates {
        entries.push(ManifestEntry::Create {
            path: canonical_of(prepared, &create.path).to_path_buf(),
            written_hash: ContentHash::of(&create.text),
            encoding: create.encoding.name().to_owned(),
        });
    }

    for mv in &batch.moves {
        let backup = ensure_backup(&mv.from, hook)?;
        let written_hash = written_hashes
            .get(canonical_of(prepared, &mv.from))
            .copied()
            .unwrap_or(mv.expected_hash);
        entries.push(ManifestEntry::Move {
            from: canonical_of(prepared, &mv.from).to_path_buf(),
            to: canonical_of(prepared, &mv.to).to_path_buf(),
            backup,
            original_hash: mv.expected_hash,
            written_hash,
            encoding: mv.encoding.name().to_owned(),
        });
    }

    for del in &batch.deletes {
        let backup = ensure_backup(&del.path, hook)?;
        entries.push(ManifestEntry::Delete {
            path: canonical_of(prepared, &del.path).to_path_buf(),
            backup,
            original_hash: del.expected_hash,
            encoding: del.encoding.name().to_owned(),
        });
    }

    let manifest = Manifest {
        run_id: run_id.to_owned(),
        entries,
    };
    write_manifest_and_flush_tree(workspace_root, dir, &manifest, hook).map_err(|source| {
        WriteError::Io {
            path: dir.to_path_buf(),
            source,
        }
    })?;
    Ok(manifest)
}

#[derive(Default)]
pub(crate) struct ApplyState {
    pub temp_files_written: Vec<PathBuf>,
    pub replaced_indices: Vec<usize>,
    pub created_paths: Vec<PathBuf>,
    pub created_dirs: Vec<PathBuf>,
    pub moved_pairs: Vec<(PathBuf, PathBuf)>,
    pub deleted_paths: Vec<PathBuf>,
    pub touched_dirs: FxHashSet<PathBuf>,
}

/// Steps 2 & 3: write sibling temporaries, rename them into place, create new
/// files, move files, delete files last, and flush every touched directory.
pub(crate) fn execute_write<H: FaultHook>(
    batch: &WriteBatch,
    prepared: &PreparedBatch,
    state: &mut ApplyState,
    hook: &mut H,
) -> Result<(), WriteError> {
    // Step 2: exclusively create each sibling temp file, track it immediately,
    // write encoded bytes with original permissions, and flush it.
    for (index, ((rep, temp_path), bytes)) in batch
        .replacements
        .iter()
        .zip(prepared.temp_paths.iter())
        .zip(prepared.replacement_bytes.iter())
        .enumerate()
    {
        hook.on_mutation_start(temp_path);
        let canon = prepared
            .canonical_paths
            .get(&rep.path)
            .map_or(rep.path.as_path(), PathBuf::as_path);
        let perms = match prepared.original_files.get(canon) {
            Some(orig) => orig.permissions.clone(),
            None => filesystem::open_workspace_read(&rep.path)
                .and_then(|file| file.metadata())
                .map_err(|source| WriteError::Io {
                    path: rep.path.clone(),
                    source,
                })?
                .permissions(),
        };
        let mut file = open_exclusive_temp(temp_path).map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                WriteError::TargetExists {
                    path: temp_path.clone(),
                }
            } else {
                WriteError::Io {
                    path: temp_path.clone(),
                    source,
                }
            }
        })?;
        // Track immediately after opening so any subsequent write/sync failure
        // still removes this temporary during rollback.
        state.temp_files_written.push(temp_path.clone());
        record_parent(&mut state.touched_dirs, temp_path);

        hook.after_open_temp(index, temp_path)
            .and_then(|()| write_and_sync_temp(&mut file, bytes, &perms))
            .map_err(|source| WriteError::Io {
                path: temp_path.clone(),
                source,
            })?;
    }

    // Step 3a: rename each temporary into place.
    for (index, (rep, temp_path)) in batch
        .replacements
        .iter()
        .zip(prepared.temp_paths.iter())
        .enumerate()
    {
        hook.on_mutation_start(&rep.path);
        hook.before_rename(index, &rep.path)
            .map_err(|source| WriteError::Io {
                path: rep.path.clone(),
                source,
            })?;
        atomic_rename(temp_path, &rep.path).map_err(|source| WriteError::Io {
            path: rep.path.clone(),
            source,
        })?;
        state.replaced_indices.push(index);
        record_parent(&mut state.touched_dirs, &rep.path);
    }

    // Step 3b: create new files with create-new semantics (REQ-0677), tracking
    // ownership immediately after opening so partial writes roll back cleanly.
    for (index, (create, bytes)) in batch
        .creates
        .iter()
        .zip(prepared.create_bytes.iter())
        .enumerate()
    {
        hook.on_mutation_start(&create.path);
        if let Some(parent) = create.path.parent() {
            ensure_parent_dirs(parent, &mut state.created_dirs, &mut state.touched_dirs).map_err(
                |source| WriteError::Io {
                    path: parent.to_path_buf(),
                    source,
                },
            )?;
        }
        let mut file = open_create_new(&create.path).map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                WriteError::TargetExists {
                    path: create.path.clone(),
                }
            } else {
                WriteError::Io {
                    path: create.path.clone(),
                    source,
                }
            }
        })?;
        state.created_paths.push(create.path.clone());
        record_parent(&mut state.touched_dirs, &create.path);

        hook.after_open_create(index, &create.path)
            .and_then(|()| write_and_sync(&mut file, bytes))
            .map_err(|source| WriteError::Io {
                path: create.path.clone(),
                source,
            })?;
    }

    // Step 3c: create directories needed by moves and move files without
    // overwriting a target created concurrently (REQ-0677).
    for mv in &batch.moves {
        hook.on_mutation_start(&mv.to);
        if let Some(parent) = mv.to.parent() {
            ensure_parent_dirs(parent, &mut state.created_dirs, &mut state.touched_dirs).map_err(
                |source| WriteError::Io {
                    path: parent.to_path_buf(),
                    source,
                },
            )?;
        }
        atomic_move_new(&mv.from, &mv.to).map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                WriteError::TargetExists {
                    path: mv.to.clone(),
                }
            } else {
                WriteError::Io {
                    path: mv.to.clone(),
                    source,
                }
            }
        })?;
        state.moved_pairs.push((mv.from.clone(), mv.to.clone()));
        record_parent(&mut state.touched_dirs, &mv.from);
        record_parent(&mut state.touched_dirs, &mv.to);
    }

    // Step 3d: delete files last.
    for (index, del) in batch.deletes.iter().enumerate() {
        hook.on_mutation_start(&del.path);
        hook.before_delete(index, &del.path)
            .map_err(|source| WriteError::Io {
                path: del.path.clone(),
                source,
            })?;
        filesystem::remove_file(&del.path).map_err(|source| WriteError::Io {
            path: del.path.clone(),
            source,
        })?;
        state.deleted_paths.push(del.path.clone());
        record_parent(&mut state.touched_dirs, &del.path);
    }

    // Step 3e: flush every touched directory (including newly created
    // directories and their pre-existing parents) on Unix.
    for dir in &state.touched_dirs {
        flush_dir(dir).map_err(|source| WriteError::Io {
            path: dir.clone(),
            source,
        })?;
        hook.on_dir_flush(dir);
    }

    Ok(())
}

/// Roll back every applied change in reverse order. If any restore, cleanup, or
/// flush step fails, stop immediately, preserve `.vlie/transactions/<run>/`,
/// and return [`WriteError::RestoreIncomplete`].
pub(crate) fn rollback<H: FaultHook>(
    dir: &Path,
    run_id: &str,
    manifest: &Manifest,
    state: &ApplyState,
    hook: &mut H,
) -> Result<(), WriteError> {
    let mut touched_dirs = state.touched_dirs.clone();

    // 1. Restore deleted files from their backup copies.
    let delete_backups: FxHashMap<&Path, &str> = manifest
        .entries
        .iter()
        .filter_map(|entry| match entry {
            ManifestEntry::Delete { path, backup, .. } => Some((path.as_path(), backup.as_str())),
            _ => None,
        })
        .collect();
    for deleted in state.deleted_paths.iter().rev() {
        if let Some(&backup_name) = delete_backups.get(deleted.as_path()) {
            let src = backup_path(dir, backup_name);
            hook.before_rollback_restore(deleted)
                .and_then(|()| restore_copy(&src, deleted))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: deleted.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            record_parent(&mut touched_dirs, deleted);
        }
    }

    // 2. Move moved files back.
    for (from, to) in state.moved_pairs.iter().rev() {
        hook.before_rollback_restore(from)
            .and_then(|()| atomic_rename(to, from))
            .map_err(|source| WriteError::RestoreIncomplete {
                path: to.clone(),
                run_id: run_id.to_owned(),
                source,
            })?;
        record_parent(&mut touched_dirs, from);
        record_parent(&mut touched_dirs, to);
    }

    // 3. Remove created files.
    for created in state.created_paths.iter().rev() {
        hook.before_rollback_restore(created)
            .and_then(|()| filesystem::remove_file(created))
            .map_err(|source| WriteError::RestoreIncomplete {
                path: created.clone(),
                run_id: run_id.to_owned(),
                source,
            })?;
        record_parent(&mut touched_dirs, created);
    }

    // 4. Restore replaced files from their backup copies.
    let replace_entries: Vec<(&Path, &str)> = manifest
        .entries
        .iter()
        .filter_map(|entry| match entry {
            ManifestEntry::Replace { path, backup, .. } => Some((path.as_path(), backup.as_str())),
            _ => None,
        })
        .collect();
    for &index in state.replaced_indices.iter().rev() {
        if let Some(&(path, backup_name)) = replace_entries.get(index) {
            let src = backup_path(dir, backup_name);
            hook.before_rollback_restore(path)
                .and_then(|()| restore_copy(&src, path))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: path.to_path_buf(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            record_parent(&mut touched_dirs, path);
        }
    }

    // 5. Remove any remaining sibling temporaries; preserve recovery copies if
    // removal fails.
    for temp in &state.temp_files_written {
        if filesystem::workspace_path_exists(temp).map_err(|source| {
            WriteError::RestoreIncomplete {
                path: temp.clone(),
                run_id: run_id.to_owned(),
                source,
            }
        })? {
            hook.before_rollback_temp_remove(temp)
                .and_then(|()| filesystem::remove_file(temp))
                .map_err(|source| WriteError::RestoreIncomplete {
                    path: temp.clone(),
                    run_id: run_id.to_owned(),
                    source,
                })?;
            record_parent(&mut touched_dirs, temp);
        }
    }

    // 6. Remove any empty directories created during this run, deepest first.
    for created_dir in state.created_dirs.iter().rev() {
        if filesystem::workspace_path_exists(created_dir).map_err(|source| {
            WriteError::RestoreIncomplete {
                path: created_dir.clone(),
                run_id: run_id.to_owned(),
                source,
            }
        })? {
            filesystem::remove_directory(created_dir).map_err(|source| {
                WriteError::RestoreIncomplete {
                    path: created_dir.clone(),
                    run_id: run_id.to_owned(),
                    source,
                }
            })?;
            record_parent(&mut touched_dirs, created_dir);
        }
    }

    // 7. Flush every existing touched directory; preserve recovery copies if
    // flushing fails.
    for touched in &touched_dirs {
        if filesystem::workspace_path_exists(touched).map_err(|source| {
            WriteError::RestoreIncomplete {
                path: touched.clone(),
                run_id: run_id.to_owned(),
                source,
            }
        })? {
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

    Ok(())
}

/// Create missing directories along `dir`, recording each newly created
/// directory in `created` and both the pre-existing parent and every created
/// directory in `touched_dirs` so all changed directory entries are flushed.
fn ensure_parent_dirs(
    dir: &Path,
    created: &mut Vec<PathBuf>,
    touched_dirs: &mut FxHashSet<PathBuf>,
) -> io::Result<()> {
    if dir.as_os_str().is_empty() || filesystem::workspace_path_exists(dir)? {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = dir;
    while !cur.as_os_str().is_empty() && !filesystem::workspace_path_exists(cur)? {
        missing.push(cur.to_path_buf());
        match cur.parent() {
            Some(parent) => cur = parent,
            None => break,
        }
    }
    if !cur.as_os_str().is_empty() && filesystem::workspace_path_exists(cur)? {
        touched_dirs.insert(cur.to_path_buf());
    }
    for subdir in missing.into_iter().rev() {
        filesystem::create_directory(&subdir)?;
        touched_dirs.insert(subdir.clone());
        created.push(subdir);
    }
    Ok(())
}

pub(crate) fn record_parent(dirs: &mut FxHashSet<PathBuf>, path: &Path) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        dirs.insert(parent.to_path_buf());
    }
}
