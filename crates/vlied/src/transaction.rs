// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host-layer bridge between [`vlie_service::transaction::RefactoringTransaction`]
//! and [`vlie_workspace::write::WriteBatch`], plus the shared unified-diff
//! preview (`REQ-8755`, `SPC-0350`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{ContentHash, FileId, path_from_logical};
use vlie_salsa::Db;
use vlie_service::transaction::{RefactoringTransaction, apply};
use vlie_vfs::{DiskReader, SourceEncoding};
use vlie_workspace::write::{
    self, FileCreate, FileDelete, FileMove, FileReplacement, WriteBatch, WriteError, WriteOptions,
    WriteOutcome,
};

use crate::editor_session::unsaved_buffers;
use crate::fmt::{write_unified_diff, write_unified_diff_headers};

/// Apply `batch` to disk under `workspace_root`, as
/// [`vlie_workspace::write::write_batch`] does, refusing a file an editor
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

/// Convert a validated [`RefactoringTransaction`] into the owned [`WriteBatch`]
/// consumed by [`vlie_workspace::write::write_batch`], using UTF-8 encoding.
///
/// Use [`to_write_batch_with_reader`] when a workspace's [`DiskReader`] carries
/// non-UTF-8 source-root encodings.
///
/// # Errors
///
/// Returns [`ConvertError::MissingFile`] if any referenced [`FileId`] is
/// absent from `db`, or [`ConvertError::StaleContent`] if an edited file's
/// current text in `db` no longer matches its recorded [`ContentHash`].
pub fn to_write_batch(
    db: &dyn Db,
    tx: &RefactoringTransaction,
) -> Result<WriteBatch, ConvertError> {
    to_write_batch_with_encoding(db, tx, |_| SourceEncoding::utf8())
}

/// Convert a validated [`RefactoringTransaction`] into a [`WriteBatch`],
/// carrying each file's source-root [`SourceEncoding`] from `reader`.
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
    to_write_batch_with_encoding(db, tx, |path| reader.encoding_for(path))
}

fn to_write_batch_with_encoding(
    db: &dyn Db,
    tx: &RefactoringTransaction,
    encoding_for: impl Fn(&Path) -> SourceEncoding,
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
        let encoding = encoding_for(&path);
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
            let encoding = encoding_for(&path);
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
        let encoding = encoding_for(&path);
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
        let encoding = encoding_for(&from);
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
    vlie_common::logical_path(shown).to_string()
}

#[cfg(test)]
mod tests {
    use rowan::{TextRange, TextSize};
    use vlie_common::Language;
    use vlie_salsa::TestDb;
    use vlie_vfs::Vfs;
    use vlie_workspace::write::{WriteError, WriteOptions};

    use super::*;

    /// The writer with no editor holding any file, apart from any daemon.
    fn write_unwatched(
        root: &Path,
        batch: &WriteBatch,
        options: &WriteOptions,
    ) -> Result<WriteOutcome, WriteError> {
        write::write_batch(root, batch, options, |_| Ok(Vec::new()))
    }

    fn range(text: &str, needle: &str) -> TextRange {
        let start = text.find(needle).unwrap();
        TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
    }

    /// Conversion from a validated `RefactoringTransaction` to `WriteBatch`
    /// covers Java and Kotlin edits, creates, moves, and deletes with expected
    /// hashes on every existing touched file.
    #[test]
    fn converts_java_and_kotlin_transaction_to_write_batch() {
        let mut db = TestDb::new();
        let java_text = "class OldJava {\n    int x = 1;\n}\n";
        let kt_text = "class OldKt {\n    val y = 2\n}\n";
        let doomed_text = "class Doomed {}\n";
        let (_, java_id) = db.add_file_at("/ws/src/OldJava.java", java_text, Language::Java);
        let (_, kt_id) = db.add_file_at("/ws/src/OldKt.kt", kt_text, Language::Kotlin);
        let (_, doomed_id) = db.add_file_at("/ws/src/Doomed.java", doomed_text, Language::Java);
        db.seal_workspace();

        let mut tx = RefactoringTransaction::new("rename");
        tx.edit(db.db(), java_id, range(java_text, "OldJava"), "NewJava")
            .unwrap();
        tx.edit(db.db(), kt_id, range(kt_text, "OldKt"), "NewKt")
            .unwrap();
        tx.move_file(java_id, "NewJava.java");
        tx.move_file(kt_id, "NewKt.kt");
        tx.creates
            .push(("/ws/src/Created.kt".into(), "class Created\n".into()));
        tx.deletes.push(doomed_id);

        let tx = tx.validate(db.db()).unwrap();
        let batch = to_write_batch(db.db(), &tx).unwrap();

        assert_eq!(batch.replacements.len(), 2);
        assert_eq!(
            batch.replacements[0],
            FileReplacement::new(
                "/ws/src/OldJava.java",
                ContentHash::of(java_text),
                "class NewJava {\n    int x = 1;\n}\n",
            )
        );
        assert_eq!(
            batch.replacements[1],
            FileReplacement::new(
                "/ws/src/OldKt.kt",
                ContentHash::of(kt_text),
                "class NewKt {\n    val y = 2\n}\n",
            )
        );
        assert_eq!(
            batch.creates,
            vec![FileCreate::new("/ws/src/Created.kt", "class Created\n")]
        );
        assert_eq!(
            batch.deletes,
            vec![FileDelete::new(
                "/ws/src/Doomed.java",
                ContentHash::of(doomed_text),
            )]
        );
        assert_eq!(
            batch.moves,
            vec![
                FileMove::new(
                    "/ws/src/OldJava.java",
                    "/ws/src/NewJava.java",
                    ContentHash::of(java_text),
                ),
                FileMove::new(
                    "/ws/src/OldKt.kt",
                    "/ws/src/NewKt.kt",
                    ContentHash::of(kt_text),
                ),
            ]
        );
    }

    /// Conversion carries expected hashes for move-only and delete-only
    /// transactions so `write_batch` refuses stale disk contents even with
    /// `allow_dirty: true` (`REQ-0649`).
    #[test]
    fn move_only_and_delete_only_batches_refuse_stale_disk_with_allow_dirty() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let mv_path = src.join("MoveMe.java");
        let del_path = src.join("DeleteMe.kt");
        std::fs::write(&mv_path, "class MoveMe {}").unwrap();
        std::fs::write(&del_path, "class DeleteMe").unwrap();

        let mut db = TestDb::new();
        let (_, mv_id) =
            db.add_file_at(mv_path.to_str().unwrap(), "class MoveMe {}", Language::Java);
        let (_, del_id) = db.add_file_at(
            del_path.to_str().unwrap(),
            "class DeleteMe",
            Language::Kotlin,
        );
        db.seal_workspace();

        let mut mv_tx = RefactoringTransaction::new("move");
        mv_tx.move_file(mv_id, "Moved.java");
        let mv_batch = to_write_batch(db.db(), &mv_tx.validate(db.db()).unwrap()).unwrap();

        let mut del_tx = RefactoringTransaction::new("delete");
        del_tx.deletes.push(del_id);
        let del_batch = to_write_batch(db.db(), &del_tx.validate(db.db()).unwrap()).unwrap();

        // Modify both files on disk after conversion.
        std::fs::write(&mv_path, "class MoveMe { int changed; }").unwrap();
        std::fs::write(&del_path, "class DeleteMe { val changed = 1 }").unwrap();

        let opts = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
        assert!(matches!(
            write_unwatched(root, &mv_batch, &opts),
            Err(WriteError::HashMismatch { ref path, .. }) if path == &mv_path
        ));
        assert!(matches!(
            write_unwatched(root, &del_batch, &opts),
            Err(WriteError::HashMismatch { ref path, .. }) if path == &del_path
        ));
    }

    #[test]
    fn conversion_restores_native_paths_from_logical_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("A.java");
        let text = "class A {}";
        std::fs::write(&file, text).unwrap();
        let mut db = TestDb::new();
        let logical = vlie_common::logical_path(&file);
        let (_, id) = db.add_file_at(logical.as_str(), text, Language::Java);
        db.seal_workspace();
        let mut tx = RefactoringTransaction::new("rename");
        tx.edit(db.db(), id, range(text, "A"), "B").unwrap();
        let tx = tx.validate(db.db()).unwrap();
        let batch = to_write_batch(db.db(), &tx).unwrap();
        assert_eq!(batch.replacements[0].path, file);
        assert_eq!(
            vlie_common::filesystem::canonical_target(&batch.replacements[0].path).unwrap(),
            file
        );
    }

    /// `to_write_batch_with_reader` propagates source-root encodings from
    /// `DiskReader` so non-UTF-8 Java files verify and write losslessly.
    #[test]
    fn converts_with_reader_encoding_and_preserves_disk_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let file = src.join("Cafe.java");
        std::fs::write(&file, b"class Cafe { /* caf\xe9 */ }").unwrap();

        let mut vfs = Vfs::new();
        vfs.set_source_encodings([(src, SourceEncoding::javac(Some("ISO-8859-1")))]);
        let reader = vfs.disk_reader();

        let mut db = TestDb::new();
        let text = "class Cafe { /* café */ }";
        let (_, id) = db.add_file_at(file.to_str().unwrap(), text, Language::Java);
        db.seal_workspace();

        let mut tx = RefactoringTransaction::new("rename");
        tx.edit(db.db(), id, range(text, "Cafe"), "Bistro").unwrap();
        let tx = tx.validate(db.db()).unwrap();

        let batch = to_write_batch_with_reader(db.db(), &tx, &reader).unwrap();
        let opts = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
        write_unwatched(root, &batch, &opts).unwrap();
        assert_eq!(
            std::fs::read(&file).unwrap(),
            b"class Bistro { /* caf\xe9 */ }"
        );
    }

    /// Conversion refuses a transaction whose underlying file changed in `db`.
    #[test]
    fn conversion_rejects_stale_content() {
        let mut db = TestDb::new();
        let text = "class A { int x; }";
        let (source, id) = db.add_file_at("/ws/src/A.java", text, Language::Java);
        let mut tx = RefactoringTransaction::new("edit");
        tx.edit(db.db(), id, range(text, "x"), "y").unwrap();
        let tx = tx.validate(db.db()).unwrap();

        db.set_file_text(source, "class A { int z; }");
        assert_eq!(
            to_write_batch(db.db(), &tx),
            Err(ConvertError::StaleContent(id))
        );
    }

    /// REQ-8755: unified-diff preview renders edits, creates, deletes, moves,
    /// and empty-file resource operations without touching disk.
    #[test]
    fn unified_diff_preview_renders_java_and_kotlin_changes_including_empty_files() {
        let mut db = TestDb::new();
        let java_text = "class A {\n    int a = 1;\n}\n";
        let kt_text = "class K {\n    val k = 1\n}\n";
        let doomed_text = "class Bye {}\n";
        let (_, java_id) = db.add_file_at("/ws/src/A.java", java_text, Language::Java);
        let (_, kt_id) = db.add_file_at("/ws/src/K.kt", kt_text, Language::Kotlin);
        let (_, doomed_id) = db.add_file_at("/ws/src/Bye.java", doomed_text, Language::Java);
        let (_, empty_del_id) = db.add_file_at("/ws/src/EmptyDel.kt", "", Language::Kotlin);
        db.seal_workspace();

        let mut tx = RefactoringTransaction::new("refactor");
        tx.edit(db.db(), java_id, range(java_text, "a = 1"), "b = 2")
            .unwrap();
        tx.edit(db.db(), kt_id, range(kt_text, "K"), "RenamedK")
            .unwrap();
        tx.move_file(kt_id, "RenamedK.kt");
        tx.creates
            .push(("/ws/src/Added.java".into(), "class Added {}\n".into()));
        tx.creates
            .push(("/ws/src/EmptyNew.kt".into(), String::new()));
        tx.deletes.push(doomed_id);
        tx.deletes.push(empty_del_id);

        let tx = tx.validate(db.db()).unwrap();
        let diff = render_unified_diff(db.db(), &tx, Some(Path::new("/ws"))).unwrap();

        assert!(diff.contains("--- src/A.java\n+++ src/A.java\n"), "{diff}");
        assert!(
            diff.contains("-    int a = 1;\n+    int b = 2;\n"),
            "{diff}"
        );
        assert!(
            diff.contains("rename from src/K.kt\nrename to src/RenamedK.kt\n"),
            "{diff}"
        );
        assert!(
            diff.contains("--- src/K.kt\n+++ src/RenamedK.kt\n"),
            "{diff}"
        );
        assert!(
            diff.contains("--- /dev/null\n+++ src/Added.java\n"),
            "{diff}"
        );
        assert!(diff.contains("+class Added {}\n"), "{diff}");
        assert!(
            diff.contains("--- /dev/null\n+++ src/EmptyNew.kt\n"),
            "{diff}"
        );
        assert!(diff.contains("--- src/Bye.java\n+++ /dev/null\n"), "{diff}");
        assert!(diff.contains("-class Bye {}\n"), "{diff}");
        assert!(
            diff.contains("--- src/EmptyDel.kt\n+++ /dev/null\n"),
            "{diff}"
        );
    }
}
