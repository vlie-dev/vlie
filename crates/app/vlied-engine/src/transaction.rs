// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host-layer bridge between [`vlie_ide_edit::transaction::RefactoringTransaction`]
//! and [`vlie_workspace_writes::write::WriteBatch`], plus the shared unified-diff
//! preview (`REQ-8755`, `SPC-0350`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{ContentHash, FileId, path_from_logical};
use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_salsa::Db;
use vlie_vfs::DiskReader;
use vlie_workspace_writes::write::{
    self, FileCreate, FileDelete, FileMove, FileReplacement, WriteBatch, WriteError, WriteOptions,
    WriteOutcome,
};

use crate::editor_session::unsaved_buffers;
use vlied_format::{write_unified_diff, write_unified_diff_headers};

/// Apply `batch` to disk under `workspace_root`, as
/// [`vlie_workspace_writes::write::write_batch`] does, refusing a file an editor
/// session of this user's daemon holds with unsaved changes (`REQ-0650`).
///
/// # Errors
/// Returns [`WriteError`] on any refusal of the writer, and when a running
/// daemon can't be asked.
pub fn write_batch(
    workspace_root: &Path,
    batch: &WriteBatch,
    options: &WriteOptions,
) -> Result<WriteOutcome, WriteError> {
    write::write_batch(workspace_root, batch, options, |paths| {
        unsaved_buffers(&vlie::daemon::endpoint()?, paths)
    })
}

/// Why a [`RefactoringTransaction`] could not be converted for writing or
/// previewing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConvertError {
    /// The transaction references a file the database no longer has.
    #[error("a file the edit needs is gone")]
    MissingFile(FileId),
    /// The file's current text in the database does not match the hash the
    /// transaction's edits were computed on.
    #[error("a file changed since the edit was computed")]
    StaleContent(FileId),
}

/// Convert a validated [`RefactoringTransaction`] into a [`WriteBatch`],
/// carrying each file's source-root [`vlie_vfs::SourceEncoding`] from `reader`.
///
/// # Errors
///
/// Returns [`ConvertError::MissingFile`] if any referenced [`FileId`] is
/// absent from `db`, or [`ConvertError::StaleContent`] if an edited file's
/// current text in `db` no longer matches its recorded [`ContentHash`].
pub fn to_write_batch_with_reader(
    db: &dyn Db,
    tx: &RefactoringTransaction,
    reader: &DiskReader,
) -> Result<WriteBatch, ConvertError> {
    let mut replacements = Vec::with_capacity(tx.file_edits.len());
    for file_edit in &tx.file_edits {
        if file_edit.edits.is_empty() {
            continue;
        }
        let source = db
            .lookup_file(file_edit.file)
            .ok_or(ConvertError::MissingFile(file_edit.file))?;
        let old_text = source.content(db);
        if ContentHash::of(old_text) != file_edit.content_hash {
            return Err(ConvertError::StaleContent(file_edit.file));
        }
        let new_text = apply(old_text, &file_edit.edits);
        let path = path_from_logical(source.path(db).as_str());
        let encoding = reader.encoding_for(&path);
        replacements.push(FileReplacement {
            path,
            expected_hash: file_edit.content_hash,
            new_text,
            encoding,
        });
    }

    let creates = tx
        .creates
        .iter()
        .map(|(path, text)| {
            let path = path_from_logical(path);
            let encoding = reader.encoding_for(&path);
            FileCreate {
                path,
                text: text.clone(),
                encoding,
            }
        })
        .collect();

    let mut deletes = Vec::with_capacity(tx.deletes.len());
    for &file in &tx.deletes {
        let source = db
            .lookup_file(file)
            .ok_or(ConvertError::MissingFile(file))?;
        let path = path_from_logical(source.path(db).as_str());
        let encoding = reader.encoding_for(&path);
        deletes.push(FileDelete {
            path,
            expected_hash: ContentHash::of(source.content(db)),
            encoding,
        });
    }

    let mut moves = Vec::with_capacity(tx.moves.len());
    for (file, new_name) in &tx.moves {
        let source = db
            .lookup_file(*file)
            .ok_or(ConvertError::MissingFile(*file))?;
        let from = path_from_logical(source.path(db).as_str());
        let to = from.with_file_name(new_name);
        let encoding = reader.encoding_for(&from);
        moves.push(FileMove {
            from,
            to,
            expected_hash: ContentHash::of(source.content(db)),
            encoding,
        });
    }

    Ok(WriteBatch {
        replacements,
        creates,
        deletes,
        moves,
    })
}

/// Render a unified-diff preview of `tx` without writing anything to disk
/// (`REQ-8755`).
///
/// Reuses the shared unified-diff renderer (backed by `similar`) for text
/// diffs, and emits resource headers even when a created or deleted file is
/// empty. When `base_dir` is `Some`, displayed paths are stripped relative to
/// it where possible.
///
/// # Errors
///
/// Returns [`ConvertError::MissingFile`] or [`ConvertError::StaleContent`] if
/// the transaction cannot be resolved against `db`.
pub fn render_unified_diff(
    db: &dyn Db,
    tx: &RefactoringTransaction,
    base_dir: Option<&Path>,
) -> Result<String, ConvertError> {
    let mut out = String::new();

    // Map moved files so a file that is both edited and moved renders once
    // with `--- <old>` / `+++ <new>` headers.
    let mut moved_to: FxHashMap<FileId, PathBuf> = FxHashMap::default();
    for (file, new_name) in &tx.moves {
        let source = db
            .lookup_file(*file)
            .ok_or(ConvertError::MissingFile(*file))?;
        let from = path_from_logical(source.path(db).as_str());
        moved_to.insert(*file, from.with_file_name(new_name));
    }

    let mut diffed_moves: FxHashSet<FileId> = FxHashSet::default();
    for file_edit in &tx.file_edits {
        if file_edit.edits.is_empty() {
            continue;
        }
        let source = db
            .lookup_file(file_edit.file)
            .ok_or(ConvertError::MissingFile(file_edit.file))?;
        let old_text = source.content(db);
        if ContentHash::of(old_text) != file_edit.content_hash {
            return Err(ConvertError::StaleContent(file_edit.file));
        }
        let new_text = apply(old_text, &file_edit.edits);
        let old_path = path_from_logical(source.path(db).as_str());
        let old_label = display_path(&old_path, base_dir);
        if let Some(new_path) = moved_to.get(&file_edit.file) {
            let new_label = display_path(new_path, base_dir);
            let _ = writeln!(out, "rename from {old_label}\nrename to {new_label}");
            write_unified_diff_headers(&mut out, &old_label, &new_label, old_text, &new_text);
            diffed_moves.insert(file_edit.file);
        } else {
            write_unified_diff(&mut out, &old_label, old_text, &new_text);
        }
    }

    for (file, new_name) in &tx.moves {
        if diffed_moves.contains(file) {
            continue;
        }
        let source = db
            .lookup_file(*file)
            .ok_or(ConvertError::MissingFile(*file))?;
        let old_path = path_from_logical(source.path(db).as_str());
        let new_path = old_path.with_file_name(new_name);
        let old_label = display_path(&old_path, base_dir);
        let new_label = display_path(&new_path, base_dir);
        let _ = writeln!(out, "rename from {old_label}\nrename to {new_label}");
    }

    for (path, text) in &tx.creates {
        let label = display_path(&path_from_logical(path), base_dir);
        if text.is_empty() {
            let _ = writeln!(out, "--- /dev/null\n+++ {label}");
        } else {
            write_unified_diff_headers(&mut out, "/dev/null", &label, "", text);
        }
    }

    for &file in &tx.deletes {
        let source = db
            .lookup_file(file)
            .ok_or(ConvertError::MissingFile(file))?;
        let label = display_path(&path_from_logical(source.path(db).as_str()), base_dir);
        let old_text = source.content(db);
        if old_text.is_empty() {
            let _ = writeln!(out, "--- {label}\n+++ /dev/null");
        } else {
            write_unified_diff_headers(&mut out, &label, "/dev/null", old_text, "");
        }
    }

    Ok(out)
}

fn display_path(path: &Path, base_dir: Option<&Path>) -> String {
    let shown = base_dir
        .and_then(|dir| path.strip_prefix(dir).ok())
        .unwrap_or(path);
    vlie_core::logical_path(shown).to_string()
}
