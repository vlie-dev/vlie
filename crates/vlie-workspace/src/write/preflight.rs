// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pre-flight refusals for [`crate::write`]: unfinished runs, symlinks,
//! confinement, incompatible/duplicate batch paths, occupied create and move
//! destinations, sibling temp collisions, encoding-aware hash verification on
//! all existing touched files (`REQ-0649`), and dirty-file checks (`REQ-0656`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use super::fs_ops::{
    encode_create, encode_replacement, hash_file_on_disk, sibling_temp_path, symlink_target,
};
use super::git::{GitDirtyStatus, git_dirty_files_with_trust_dir, normalize_for_dirty_check};
use super::manifest::list_runs;
use super::{UnsavedBuffer, WriteBatch, WriteError, WriteOptions};

/// Verified, pre-encoded payloads produced by [`preflight_checks`] before any
/// disk mutation begins.
pub(crate) struct PreparedBatch {
    /// Encoded bytes for each replacement, parallel to `batch.replacements`.
    pub replacement_bytes: Vec<Vec<u8>>,
    /// Sibling temporary path for each replacement, parallel to
    /// `batch.replacements`.
    pub temp_paths: Vec<PathBuf>,
    /// Encoded bytes for each create, parallel to `batch.creates`.
    pub create_bytes: Vec<Vec<u8>>,
}

/// Refuse if any unfinished run directory exists under `.vlie/transactions/`.
pub(crate) fn check_unfinished_runs(workspace_root: &Path) -> Result<(), WriteError> {
    let runs = list_runs(workspace_root).map_err(|source| WriteError::Io {
        path: workspace_root.join(super::TRANSACTIONS_DIR),
        source,
    })?;
    if !runs.is_empty() {
        return Err(WriteError::UnfinishedRun { runs });
    }
    Ok(())
}

/// Run every pre-flight check before writing anything to disk.
pub(crate) fn preflight_checks(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<PreparedBatch, WriteError> {
    check_confinement_and_symlinks(workspace_root, batch)?;
    check_batch_compatibility_and_targets(batch)?;

    // Verify expected hashes on every replacement (REQ-0649) and pre-encode
    // each replacement in the file's original disk encoding.
    let mut replacement_bytes = Vec::with_capacity(batch.replacements.len());
    let mut temp_paths = Vec::with_capacity(batch.replacements.len());
    for rep in &batch.replacements {
        let actual =
            hash_file_on_disk(&rep.path, &rep.encoding).map_err(|source| WriteError::Io {
                path: rep.path.clone(),
                source,
            })?;
        if actual != rep.expected_hash {
            return Err(WriteError::HashMismatch {
                path: rep.path.clone(),
                expected: rep.expected_hash,
                actual,
            });
        }
        let temp_path = sibling_temp_path(&rep.path).map_err(|source| WriteError::Io {
            path: rep.path.clone(),
            source,
        })?;
        if fs::symlink_metadata(&temp_path).is_ok() {
            return Err(WriteError::TargetExists { path: temp_path });
        }
        let encoded =
            encode_replacement(&rep.path, &rep.encoding, &rep.new_text).map_err(|source| {
                WriteError::Io {
                    path: rep.path.clone(),
                    source,
                }
            })?;
        replacement_bytes.push(encoded);
        temp_paths.push(temp_path);
    }

    // Pre-encode every new file before any mutation begins.
    let mut create_bytes = Vec::with_capacity(batch.creates.len());
    for create in &batch.creates {
        let encoded =
            encode_create(&create.encoding, &create.text).map_err(|source| WriteError::Io {
                path: create.path.clone(),
                source,
            })?;
        create_bytes.push(encoded);
    }

    // Verify expected hashes on every move source (REQ-0649).
    for mv in &batch.moves {
        let actual =
            hash_file_on_disk(&mv.from, &mv.encoding).map_err(|source| WriteError::Io {
                path: mv.from.clone(),
                source,
            })?;
        if actual != mv.expected_hash {
            return Err(WriteError::HashMismatch {
                path: mv.from.clone(),
                expected: mv.expected_hash,
                actual,
            });
        }
    }

    // Verify expected hashes on every deleted file (REQ-0649).
    for del in &batch.deletes {
        let actual =
            hash_file_on_disk(&del.path, &del.encoding).map_err(|source| WriteError::Io {
                path: del.path.clone(),
                source,
            })?;
        if actual != del.expected_hash {
            return Err(WriteError::HashMismatch {
                path: del.path.clone(),
                expected: del.expected_hash,
                actual,
            });
        }
    }

    // Dirty check (REQ-0656).
    if !options.allow_dirty {
        check_dirty(workspace_root, batch, options.trust_config_dir.as_deref())?;
    }

    Ok(PreparedBatch {
        replacement_bytes,
        temp_paths,
        create_bytes,
    })
}

/// Every path the batch writes, removes or moves to.
fn touched_paths(batch: &WriteBatch) -> impl Iterator<Item = &Path> {
    batch
        .replacements
        .iter()
        .map(|r| r.path.as_path())
        .chain(batch.creates.iter().map(|c| c.path.as_path()))
        .chain(batch.deletes.iter().map(|d| d.path.as_path()))
        .chain(
            batch
                .moves
                .iter()
                .flat_map(|m| [m.from.as_path(), m.to.as_path()]),
        )
}

/// Refuse if an editor holds unsaved changes to a touched file (`REQ-0650`).
pub(crate) fn check_unsaved_buffers(
    batch: &WriteBatch,
    query: impl FnOnce(&[PathBuf]) -> io::Result<Vec<UnsavedBuffer>>,
) -> Result<(), WriteError> {
    let paths: Vec<PathBuf> = touched_paths(batch).map(Path::to_path_buf).collect();
    let buffers = query(&paths).map_err(|source| WriteError::UnsavedQuery { source })?;
    if !buffers.is_empty() {
        return Err(WriteError::UnsavedBuffers { buffers });
    }
    Ok(())
}

fn check_confinement_and_symlinks(
    workspace_root: &Path,
    batch: &WriteBatch,
) -> Result<(), WriteError> {
    let root = workspace_root
        .canonicalize()
        .map_err(|source| WriteError::Io {
            path: workspace_root.to_path_buf(),
            source,
        })?;
    for path in touched_paths(batch) {
        vlie_common::filesystem::check_workspace(path).map_err(|source| WriteError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if let Some(target) = symlink_target(path).map_err(|source| WriteError::Io {
            path: path.to_path_buf(),
            source,
        })? {
            return Err(WriteError::Symlink {
                path: path.to_path_buf(),
                target,
            });
        }
        let canonical =
            vlie_common::filesystem::canonical_target(path).map_err(|source| WriteError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        vlie_common::filesystem::require_under(&canonical, [&*root]).map_err(|source| {
            WriteError::Io {
                path: path.to_path_buf(),
                source,
            }
        })?;
    }
    Ok(())
}

fn check_batch_compatibility_and_targets(batch: &WriteBatch) -> Result<(), WriteError> {
    let mut replace_paths = FxHashSet::default();
    for rep in &batch.replacements {
        if !replace_paths.insert(&rep.path) {
            return Err(WriteError::InvalidBatch {
                path: rep.path.clone(),
                reason: "duplicate replacement target",
            });
        }
    }

    let mut delete_paths = FxHashSet::default();
    for del in &batch.deletes {
        if !delete_paths.insert(&del.path) {
            return Err(WriteError::InvalidBatch {
                path: del.path.clone(),
                reason: "duplicate delete target",
            });
        }
        if replace_paths.contains(&del.path) {
            return Err(WriteError::InvalidBatch {
                path: del.path.clone(),
                reason: "file is both replaced and deleted",
            });
        }
    }

    let mut create_targets = FxHashSet::default();
    for create in &batch.creates {
        if !create_targets.insert(&create.path) || fs::symlink_metadata(&create.path).is_ok() {
            return Err(WriteError::TargetExists {
                path: create.path.clone(),
            });
        }
        if replace_paths.contains(&create.path) || delete_paths.contains(&create.path) {
            return Err(WriteError::InvalidBatch {
                path: create.path.clone(),
                reason: "create target collides with an existing operation",
            });
        }
    }

    let mut move_sources = FxHashSet::default();
    let mut move_dests = FxHashSet::default();
    for mv in &batch.moves {
        if mv.from == mv.to {
            return Err(WriteError::InvalidBatch {
                path: mv.to.clone(),
                reason: "move source and destination are identical",
            });
        }
        if !move_sources.insert(&mv.from) {
            return Err(WriteError::InvalidBatch {
                path: mv.from.clone(),
                reason: "duplicate move source",
            });
        }
        if delete_paths.contains(&mv.from) {
            return Err(WriteError::InvalidBatch {
                path: mv.from.clone(),
                reason: "file is both moved and deleted",
            });
        }
        if !move_dests.insert(&mv.to) || fs::symlink_metadata(&mv.to).is_ok() {
            return Err(WriteError::TargetExists {
                path: mv.to.clone(),
            });
        }
        if create_targets.contains(&mv.to)
            || replace_paths.contains(&mv.to)
            || delete_paths.contains(&mv.to)
        {
            return Err(WriteError::InvalidBatch {
                path: mv.to.clone(),
                reason: "move destination collides with another operation",
            });
        }
    }

    Ok(())
}

fn check_dirty(
    workspace_root: &Path,
    batch: &WriteBatch,
    trust_config_dir: Option<&Path>,
) -> Result<(), WriteError> {
    let status =
        git_dirty_files_with_trust_dir(workspace_root, trust_config_dir).map_err(|source| {
            WriteError::Io {
                path: workspace_root.to_path_buf(),
                source,
            }
        })?;

    match status {
        GitDirtyStatus::NotVersionControlled => Err(WriteError::NotVersionControlled {
            workspace_root: workspace_root.to_path_buf(),
        }),
        GitDirtyStatus::Untrusted => Err(WriteError::UntrustedWorkspace {
            workspace_root: workspace_root.to_path_buf(),
        }),
        GitDirtyStatus::TrustedRepo { dirty, .. } => {
            let mut dirty_touched = Vec::new();
            let mut seen = FxHashSet::default();
            for path in touched_paths(batch) {
                let normalized = normalize_for_dirty_check(path);
                if (dirty.contains(&normalized) || dirty.contains(path))
                    && seen.insert(path.to_path_buf())
                {
                    dirty_touched.push(path.to_path_buf());
                }
            }
            if !dirty_touched.is_empty() {
                return Err(WriteError::DirtyFiles {
                    paths: dirty_touched,
                });
            }
            Ok(())
        }
    }
}
