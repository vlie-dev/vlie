// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pre-flight refusals for [`crate::write`]: unfinished runs, symlinks,
//! confinement, incompatible/duplicate batch paths, occupied create and move
//! destinations, sibling temp collisions, encoding-aware hash verification on
//! all existing touched files (`REQ-0649`), and dirty-file checks (`REQ-0656`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::fs_ops::{
    encode_create, encode_replacement_bytes, hash_bytes_with_encoding, sibling_temp_path,
    symlink_target,
};
use super::git::{GitDirtyStatus, git_dirty_files_with_trust_dir, normalize_for_dirty_check};
use super::manifest::{list_runs, transactions_root};
use super::{UnsavedBuffer, WriteBatch, WriteError, WriteOptions};

/// Verified on-disk snapshot of one existing touched file, read once during
/// preflight so hashing, encoding, and durable backups share the exact bytes.
pub(crate) struct OriginalFile {
    pub bytes: Vec<u8>,
    pub permissions: fs::Permissions,
}

/// Verified, pre-encoded payloads produced by [`preflight_checks`] before any
/// disk mutation begins.
pub(crate) struct PreparedBatch {
    /// Canonical target path for each touched raw path.
    pub canonical_paths: FxHashMap<PathBuf, PathBuf>,
    /// Verified original bytes and permissions keyed by canonical path.
    pub original_files: FxHashMap<PathBuf, OriginalFile>,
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
        path: transactions_root(workspace_root),
        source,
    })?;
    if !runs.is_empty() {
        return Err(WriteError::UnfinishedRun { runs });
    }
    Ok(())
}

fn read_original_once<'a>(
    original_files: &'a mut FxHashMap<PathBuf, OriginalFile>,
    canonical: &Path,
    display_path: &Path,
) -> Result<&'a OriginalFile, WriteError> {
    use std::io::Read as _;

    if !original_files.contains_key(canonical) {
        let io_err = |source| WriteError::Io {
            path: display_path.to_path_buf(),
            source,
        };
        let mut file = vlie_common::filesystem::open_workspace_read(canonical).map_err(io_err)?;
        let permissions = file.metadata().map_err(io_err)?.permissions();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(io_err)?;
        original_files.insert(canonical.to_path_buf(), OriginalFile { bytes, permissions });
    }
    Ok(&original_files[canonical])
}

/// Run every pre-flight check before writing anything to disk.
pub(crate) fn preflight_checks(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<PreparedBatch, WriteError> {
    let canonical_paths = check_confinement_and_symlinks(workspace_root, batch)?;
    check_batch_compatibility_and_targets(batch, &canonical_paths)?;

    let mut original_files: FxHashMap<PathBuf, OriginalFile> = FxHashMap::default();

    // Verify expected hashes on every replacement (REQ-0649) and pre-encode
    // each replacement in the file's original disk encoding from one read.
    let mut replacement_bytes = Vec::with_capacity(batch.replacements.len());
    let mut temp_paths = Vec::with_capacity(batch.replacements.len());
    for rep in &batch.replacements {
        let canon = canonical_paths
            .get(&rep.path)
            .map_or(rep.path.as_path(), PathBuf::as_path);
        let orig = read_original_once(&mut original_files, canon, &rep.path)?;
        let actual = hash_bytes_with_encoding(&orig.bytes, &rep.encoding);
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
        let encoded = encode_replacement_bytes(&orig.bytes, &rep.encoding, &rep.new_text).map_err(
            |source| WriteError::Io {
                path: rep.path.clone(),
                source,
            },
        )?;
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
        let canon = canonical_paths
            .get(&mv.from)
            .map_or(mv.from.as_path(), PathBuf::as_path);
        let orig = read_original_once(&mut original_files, canon, &mv.from)?;
        let actual = hash_bytes_with_encoding(&orig.bytes, &mv.encoding);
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
        let canon = canonical_paths
            .get(&del.path)
            .map_or(del.path.as_path(), PathBuf::as_path);
        let orig = read_original_once(&mut original_files, canon, &del.path)?;
        let actual = hash_bytes_with_encoding(&orig.bytes, &del.encoding);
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
        check_dirty_paths(
            workspace_root,
            batch.touched_paths(),
            options.trust_config_dir.as_deref(),
        )?;
    }

    Ok(PreparedBatch {
        canonical_paths,
        original_files,
        replacement_bytes,
        temp_paths,
        create_bytes,
    })
}

/// Refuse if an editor holds unsaved changes to a touched file (`REQ-0650`).
pub(crate) fn check_unsaved_buffers(
    batch: &WriteBatch,
    query: impl FnOnce(&[PathBuf]) -> io::Result<Vec<UnsavedBuffer>>,
) -> Result<(), WriteError> {
    let paths: Vec<PathBuf> = batch.touched_paths().map(Path::to_path_buf).collect();
    let buffers = query(&paths).map_err(|source| WriteError::UnsavedQuery { source })?;
    if !buffers.is_empty() {
        return Err(WriteError::UnsavedBuffers { buffers });
    }
    Ok(())
}

fn check_confinement_and_symlinks(
    workspace_root: &Path,
    batch: &WriteBatch,
) -> Result<FxHashMap<PathBuf, PathBuf>, WriteError> {
    let root = workspace_root
        .canonicalize()
        .map_err(|source| WriteError::Io {
            path: workspace_root.to_path_buf(),
            source,
        })?;
    let mut canonical_paths = FxHashMap::default();
    for path in batch.touched_paths() {
        vlie_common::filesystem::validate_workspace_target(path).map_err(|source| {
            WriteError::Io {
                path: path.to_path_buf(),
                source,
            }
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
        canonical_paths.insert(path.to_path_buf(), canonical);
    }
    Ok(canonical_paths)
}

fn canonical_key<'a>(canonical_paths: &'a FxHashMap<PathBuf, PathBuf>, path: &'a Path) -> &'a Path {
    canonical_paths.get(path).map_or(path, PathBuf::as_path)
}

fn check_batch_compatibility_and_targets(
    batch: &WriteBatch,
    canonical_paths: &FxHashMap<PathBuf, PathBuf>,
) -> Result<(), WriteError> {
    let mut replace_paths = FxHashSet::default();
    for rep in &batch.replacements {
        if !replace_paths.insert(canonical_key(canonical_paths, &rep.path)) {
            return Err(WriteError::InvalidBatch {
                path: rep.path.clone(),
                reason: "duplicate replacement target",
            });
        }
    }

    let mut delete_paths = FxHashSet::default();
    for del in &batch.deletes {
        let key = canonical_key(canonical_paths, &del.path);
        if !delete_paths.insert(key) {
            return Err(WriteError::InvalidBatch {
                path: del.path.clone(),
                reason: "duplicate delete target",
            });
        }
        if replace_paths.contains(key) {
            return Err(WriteError::InvalidBatch {
                path: del.path.clone(),
                reason: "file is both replaced and deleted",
            });
        }
    }

    let mut create_targets = FxHashSet::default();
    for create in &batch.creates {
        let key = canonical_key(canonical_paths, &create.path);
        if !create_targets.insert(key) || fs::symlink_metadata(&create.path).is_ok() {
            return Err(WriteError::TargetExists {
                path: create.path.clone(),
            });
        }
        if replace_paths.contains(key) || delete_paths.contains(key) {
            return Err(WriteError::InvalidBatch {
                path: create.path.clone(),
                reason: "create target collides with an existing operation",
            });
        }
    }

    let mut move_sources = FxHashSet::default();
    let mut move_dests = FxHashSet::default();
    for mv in &batch.moves {
        let from_key = canonical_key(canonical_paths, &mv.from);
        let to_key = canonical_key(canonical_paths, &mv.to);
        if from_key == to_key {
            return Err(WriteError::InvalidBatch {
                path: mv.to.clone(),
                reason: "move source and destination are identical",
            });
        }
        if !move_sources.insert(from_key) {
            return Err(WriteError::InvalidBatch {
                path: mv.from.clone(),
                reason: "duplicate move source",
            });
        }
        if delete_paths.contains(from_key) {
            return Err(WriteError::InvalidBatch {
                path: mv.from.clone(),
                reason: "file is both moved and deleted",
            });
        }
        if !move_dests.insert(to_key) || fs::symlink_metadata(&mv.to).is_ok() {
            return Err(WriteError::TargetExists {
                path: mv.to.clone(),
            });
        }
        if create_targets.contains(to_key)
            || replace_paths.contains(to_key)
            || delete_paths.contains(to_key)
        {
            return Err(WriteError::InvalidBatch {
                path: mv.to.clone(),
                reason: "move destination collides with another operation",
            });
        }
    }

    Ok(())
}

/// Refuse uncommitted paths using the writer's Git and trust policy.
/// # Errors
/// Returns the writer's refusal if Git cannot verify clean paths.
pub fn check_dirty_paths<'a>(
    workspace_root: &Path,
    paths: impl IntoIterator<Item = &'a Path>,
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
            for path in paths {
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
