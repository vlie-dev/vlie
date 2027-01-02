// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applying a patch operation, or an approved change, to a file on disk.

use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;

use crate::atomic_output::AtomicFileOps;
use crate::atomic_output::NativeFileOps;

use super::Format;
use super::PatchError;
use super::PatchResult;
use super::atomic;
use super::remove;
use super::remove_segments;
use super::remove_yaml_named_seq;
use super::unified_diff;
use super::upsert;
use super::upsert_segments;
use super::upsert_yaml_named_seq;

/// Whether [`apply_file`] previews a change or writes it to disk.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ApplyMode {
    /// Compute the patch and unified diff without touching the filesystem.
    DryRun,
    /// Back up the file on first change and atomically write the patched content.
    Write,
}

/// Operation applied by [`apply_file`].
#[derive(Copy, Clone, Debug)]
pub enum PatchOp<'a> {
    /// Insert or update the entry at `key_path`.
    Upsert {
        /// Dotted key path to set.
        key_path: &'a str,
        /// Entry value to write.
        entry: &'a Value,
    },
    /// Remove the entry at `key_path`, leaving existing parent containers intact.
    Remove {
        /// Dotted key path to remove.
        key_path: &'a str,
    },
    /// Insert or update the entry at literal key `segments` (supporting keys
    /// that contain `.`, such as `"amp.mcpServers"`).
    UpsertSegments {
        /// Ordered path of literal object or table keys.
        segments: &'a [&'a str],
        /// Entry value to write.
        entry: &'a Value,
    },
    /// Remove the entry at literal key `segments`, leaving existing parent
    /// containers intact.
    RemoveSegments {
        /// Ordered path of literal object or table keys.
        segments: &'a [&'a str],
    },
    /// Insert or update a named item inside a YAML sequence at `seq_segments`,
    /// matching items whose `match_field` equals `match_value`.
    UpsertYamlNamedSeq {
        /// Ordered path of literal mapping keys leading to the YAML sequence.
        seq_segments: &'a [&'a str],
        /// Field name used to identify the entry inside the sequence.
        match_field: &'a str,
        /// Field value identifying the target entry.
        match_value: &'a str,
        /// Sequence element value to insert or replace.
        entry: &'a Value,
        /// Top-level scalar metadata defaults written only when creating a new
        /// empty YAML document (for example Continue's `name`/`version`/`schema`).
        empty_doc_defaults: &'a [(&'a str, &'a str)],
    },
    /// Remove a named item from a YAML sequence at `seq_segments`.
    RemoveYamlNamedSeq {
        /// Ordered path of literal mapping keys leading to the YAML sequence.
        seq_segments: &'a [&'a str],
        /// Field name used to identify the entry inside the sequence.
        match_field: &'a str,
        /// Field value identifying the target entry.
        match_value: &'a str,
    },
}

/// Result of applying a patch to a file on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePatchResult {
    /// Whether the file content changed (or would change in [`ApplyMode::DryRun`]).
    pub changed: bool,
    /// Unified diff of the change, or empty when unchanged.
    pub diff: String,
    /// Path of the `.bak` backup created before the first modification, if any.
    pub backup_created: Option<PathBuf>,
}

/// Reads `path` (treating a missing file as empty, following symlinks without
/// replacing the symlink itself), applies `op`, and in [`ApplyMode::Write`]
/// atomically replaces the target with a `.bak` backup before the first
/// modification.
///
/// # Errors
///
/// Returns any parsing, key-path, value, conflict, or filesystem error
/// encountered. If an I/O error or concurrent conflict occurs while writing,
/// the original file is left untouched.
pub fn apply_file(
    path: &Path,
    format: Format,
    op: PatchOp<'_>,
    mode: ApplyMode,
) -> Result<FilePatchResult, PatchError> {
    let target = atomic::resolve_target(path)?;
    let label = path.to_string_lossy();

    match mode {
        ApplyMode::DryRun => {
            let before = if target.existed {
                std::fs::read_to_string(&target.path).map_err(|source| PatchError::Io {
                    path: target.path.clone(),
                    source,
                })?
            } else {
                String::new()
            };
            let outcome = apply_op(format, &before, op)?;
            let diff = if outcome.changed {
                unified_diff(&label, &before, &outcome.content)
            } else {
                String::new()
            };
            Ok(FilePatchResult {
                changed: outcome.changed,
                diff,
                backup_created: None,
            })
        }
        ApplyMode::Write => atomic::apply_file_write(
            &target,
            &NativeFileOps,
            &label,
            true,
            |before| apply_op(format, before, op),
            |_| Ok(()),
        ),
    }
}

/// The `.bak` file a write to `path` backs it up to, beside the file a
/// symbolic link points at.
///
/// # Errors
///
/// Returns [`PatchError::Io`] when the link can't be resolved.
pub fn backup_target(path: &Path) -> Result<PathBuf, PatchError> {
    Ok(atomic::backup_path(&atomic::resolve_target(path)?.path))
}

/// Changes the file at `path` from exactly `before` to `after`, `None` being
/// an absent file, and returns the `.bak` backup it created. `backup` asks for
/// the first-change backup of an existing file that is rewritten.
///
/// # Errors
///
/// Returns [`PatchError::Conflict`] when the file no longer holds `before`, so
/// a change approved from a preview never overwrites a later edit, and any
/// filesystem error.
pub fn commit(
    path: &Path,
    before: Option<&str>,
    after: Option<&str>,
    backup: bool,
) -> Result<Option<PathBuf>, PatchError> {
    commit_with(path, before, after, backup, &NativeFileOps)
}

/// Changes a file from its approved snapshot using the supplied atomic
/// publication adapter.
///
/// # Errors
/// Returns any error described by [`commit`].
pub fn commit_with(
    path: &Path,
    before: Option<&str>,
    after: Option<&str>,
    backup: bool,
    operations: &dyn AtomicFileOps,
) -> Result<Option<PathBuf>, PatchError> {
    commit_with_ops(path, before, after, backup, false, operations)
}

/// Installs a new hook script with executable permissions before publishing it.
pub(crate) fn commit_with_permissions(
    path: &Path,
    before: Option<&str>,
    after: Option<&str>,
    backup: bool,
    executable: bool,
    publication: &dyn AtomicFileOps,
) -> Result<Option<PathBuf>, PatchError> {
    commit_with_ops(path, before, after, backup, executable, publication)
}

fn commit_with_ops(
    path: &Path,
    before: Option<&str>,
    after: Option<&str>,
    backup: bool,
    executable: bool,
    operations: &dyn AtomicFileOps,
) -> Result<Option<PathBuf>, PatchError> {
    let target = atomic::resolve_target(path)?;
    let conflict = || PatchError::Conflict {
        path: path.to_path_buf(),
    };
    if target.existed != before.is_some() {
        return Err(conflict());
    }
    let Some(after) = after else {
        let Some(expected_before) = before else {
            return Err(conflict());
        };
        atomic::delete_existing_file(&target.path, expected_before, operations)?;
        return Ok(None);
    };
    let written = atomic::apply_file_write(
        &target,
        operations,
        &path.to_string_lossy(),
        backup,
        |current| {
            if current == before.unwrap_or_default() {
                Ok(PatchResult {
                    content: after.to_owned(),
                    changed: true,
                    diff: String::new(),
                })
            } else {
                Err(conflict())
            }
        },
        |temporary| {
            if executable {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(temporary, std::fs::Permissions::from_mode(0o700))?;
                    std::fs::File::open(temporary)?.sync_all()?;
                }
                #[cfg(not(unix))]
                let _ = temporary;
            }
            Ok(())
        },
    )?;
    Ok(written.backup_created)
}

fn apply_op(format: Format, doc: &str, op: PatchOp<'_>) -> Result<PatchResult, PatchError> {
    match op {
        PatchOp::Upsert { key_path, entry } => upsert(format, doc, key_path, entry),
        PatchOp::Remove { key_path } => remove(format, doc, key_path),
        PatchOp::UpsertSegments { segments, entry } => {
            upsert_segments(format, doc, segments, entry)
        }
        PatchOp::RemoveSegments { segments } => remove_segments(format, doc, segments),
        PatchOp::UpsertYamlNamedSeq {
            seq_segments,
            match_field,
            match_value,
            entry,
            empty_doc_defaults,
        } => upsert_yaml_named_seq(
            doc,
            seq_segments,
            match_field,
            match_value,
            entry,
            empty_doc_defaults,
        ),
        PatchOp::RemoveYamlNamedSeq {
            seq_segments,
            match_field,
            match_value,
        } => remove_yaml_named_seq(doc, seq_segments, match_field, match_value),
    }
}
