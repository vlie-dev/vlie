// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepare a script's validated edits on its snapshot, then release the
//! snapshot before previewing or writing the owned batch.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rustc_hash::FxHashSet;
use vlie_common::evaluation::EvalMode;
use vlie_common::filesystem::{canonical_target, require_under};
use vlie_lsp::session::{OpenBuffer, WorkspaceActor};
use vlie_salsa::VlieDatabase;
use vlie_script::TransactionReport;
use vlie_service::transaction::RefactoringTransaction;
use vlie_vfs::Vfs;
use vlie_workspace::write::{WriteBatch, WriteError, WriteOptions, WriteOutcome};

/// Why a script transaction could not be prepared.
#[derive(Debug, thiserror::Error)]
pub(super) enum PrepareError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Convert(#[from] crate::transaction::ConvertError),
    #[error("a transaction path must name a file")]
    RootTarget,
    #[error("{} changed its resolved path", .0.display())]
    ChangedPath(PathBuf),
    #[error("{} is already occupied", .0.display())]
    Occupied(PathBuf),
}

/// Resolve existing ancestors and symbolic links, including for create targets.
pub(super) fn path(root: &Path, candidate: &Path) -> Result<PathBuf, PrepareError> {
    let root = root.canonicalize()?;
    let target = canonical_target(&root.join(candidate))?;
    require_under(&target, [&*root])?;
    if target == root {
        return Err(PrepareError::RootTarget);
    }
    Ok(target)
}

mod editor;

/// Owned connection records from the analysis revision.
#[derive(Clone)]
pub(crate) struct EditorSnapshot {
    pub(crate) actor: Arc<WorkspaceActor>,
    pub(crate) buffers: Vec<OpenBuffer>,
}

pub(crate) struct Prepared {
    batch: WriteBatch,
    report: TransactionReport,
    editor: Option<EditorSnapshot>,
}

impl Prepared {
    pub(super) fn new(
        db: &VlieDatabase,
        vfs: &Vfs,
        root: &Path,
        tx: &RefactoringTransaction,
    ) -> Result<Self, PrepareError> {
        let batch = crate::transaction::to_write_batch_with_reader(db, tx, &vfs.disk_reader())?;
        let mut files = FxHashSet::default();
        for candidate in batch
            .replacements
            .iter()
            .map(|r| &r.path)
            .chain(batch.deletes.iter().map(|d| &d.path))
            .chain(batch.moves.iter().map(|m| &m.from))
        {
            let canonical = path(root, candidate)?;
            if canonical != *candidate {
                return Err(PrepareError::ChangedPath(candidate.clone()));
            }
            files.insert(candidate);
        }
        for candidate in batch
            .creates
            .iter()
            .map(|c| &c.path)
            .chain(batch.moves.iter().map(|m| &m.to))
        {
            let canonical = path(root, candidate)?;
            if canonical != *candidate {
                return Err(PrepareError::Occupied(candidate.clone()));
            }
            if canonical.symlink_metadata().is_ok() {
                let held = vfs
                    .lookup(&canonical)
                    .is_some_and(|file| db.lookup_file(file).is_some());
                let occupied = PrepareError::Occupied(candidate.clone());
                // A file the snapshot holds is an error in the edit. Any
                // other appeared beside it, as the writer would report.
                return if held {
                    Err(occupied)
                } else {
                    Ok(Self::conflict(&occupied))
                };
            }
        }
        files.extend(batch.creates.iter().map(|c| &c.path));
        let report = TransactionReport {
            status: "dry_run",
            files_changed: files.len(),
            diff: crate::transaction::render_unified_diff(db, tx, Some(root))?,
            error: None,
        };
        Ok(Self {
            batch,
            report,
            editor: None,
        })
    }

    pub(super) fn with_editor(mut self, editor: Option<EditorSnapshot>) -> Self {
        self.editor = editor;
        self
    }

    /// A transaction that already lost its snapshot, which writes nothing.
    fn conflict(error: &PrepareError) -> Self {
        Self {
            batch: WriteBatch::default(),
            report: TransactionReport {
                status: "conflict",
                files_changed: 0,
                diff: String::new(),
                error: Some(error.to_string()),
            },
            editor: None,
        }
    }

    pub(super) fn finish(
        mut self,
        root: &Path,
        mode: EvalMode,
        allow_dirty: bool,
        cancelled: &AtomicBool,
    ) -> TransactionReport {
        if mode == EvalMode::Commit && self.report.error.is_none() {
            if !vlie_project::is_workspace_trusted(root) {
                self.report.status = "refused";
                self.report.error = Some(
                    "workspace is not trusted; run 'vlie trust --grant' to trust it".to_owned(),
                );
                return self.report;
            }
            let options = WriteOptions {
                allow_dirty,
                ..WriteOptions::default()
            };
            if let Some(editor) = self.editor.take() {
                self.commit_editor(root, &options, &editor, cancelled);
            } else {
                let result = crate::transaction::write_batch(root, &self.batch, &options);
                self.record_write(result);
            }
        }
        self.report
    }

    fn record_write(&mut self, result: Result<WriteOutcome, WriteError>) {
        match result {
            Ok(_) => self.report.status = "committed",
            Err(error) => {
                self.report.status = match &error {
                    WriteError::HashMismatch { .. } | WriteError::TargetExists { .. } => "conflict",
                    WriteError::Io { source, .. }
                        if source.kind() == std::io::ErrorKind::NotFound =>
                    {
                        "conflict"
                    }
                    WriteError::RolledBack { .. } => "rolled_back",
                    WriteError::CleanupFailed { .. } => "committed",
                    WriteError::RestoreIncomplete { .. } => "restore_incomplete",
                    _ => "refused",
                };
                self.report.error = Some(error.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::Language;
    use vlie_salsa::TestDb;

    #[test]
    fn transaction_conflict_after_snapshot_leaves_all_files_untouched() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().canonicalize().unwrap();
        let a = root.join("A.java");
        let b = root.join("B.kt");
        std::fs::write(&a, "class A {}\n").unwrap();
        std::fs::write(&b, "class B\n").unwrap();
        let mut db = TestDb::new();
        let (_, java) = db.add_file_at(a.to_str().unwrap(), "class A {}\n", Language::Java);
        let (_, kotlin) = db.add_file_at(b.to_str().unwrap(), "class B\n", Language::Kotlin);
        db.seal_workspace();
        let mut tx = RefactoringTransaction::new("rename");
        tx.edit(
            db.db(),
            java,
            rowan::TextRange::new(6.into(), 7.into()),
            "C",
        )
        .unwrap();
        tx.edit(
            db.db(),
            kotlin,
            rowan::TextRange::new(6.into(), 7.into()),
            "D",
        )
        .unwrap();
        let tx = tx.validate(db.db()).unwrap();
        let mut prepared = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
        std::fs::write(&b, "class B { val x = 1 }\n").unwrap();
        let options = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
        let result =
            vlie_workspace::write::write_batch(
                &root,
                &prepared.batch,
                &options,
                |_| Ok(Vec::new()),
            );
        prepared.record_write(result);
        assert_eq!(prepared.report.status, "conflict");
        assert_eq!(std::fs::read_to_string(a).unwrap(), "class A {}\n");
        assert_eq!(
            std::fs::read_to_string(b).unwrap(),
            "class B { val x = 1 }\n"
        );
    }

    #[test]
    fn a_destination_that_appears_after_the_snapshot_is_a_conflict() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().canonicalize().unwrap();
        let a = root.join("A.java");
        std::fs::write(&a, "class A {}\n").unwrap();
        let mut db = TestDb::new();
        let (_, java) = db.add_file_at(a.to_str().unwrap(), "class A {}\n", Language::Java);
        db.seal_workspace();
        let mut tx = RefactoringTransaction::new("rename");
        tx.move_file(java, "B.java");
        let tx = tx.validate(db.db()).unwrap();
        std::fs::write(root.join("B.java"), "class B {}\n").unwrap();
        let prepared = Prepared::new(db.db(), &Vfs::new(), &root, &tx).unwrap();
        let report = prepared.finish(&root, EvalMode::Commit, true, &AtomicBool::new(false));
        assert_eq!(report.status, "conflict");
        assert!(report.error.unwrap().contains("B.java"));
        assert_eq!(std::fs::read_to_string(a).unwrap(), "class A {}\n");
        let target = std::fs::read_to_string(root.join("B.java")).unwrap();
        assert_eq!(target, "class B {}\n");
    }

    #[test]
    fn transaction_reports_successful_rollback_distinctly() {
        let mut prepared = Prepared {
            batch: WriteBatch::default(),
            editor: None,
            report: TransactionReport {
                status: "dry_run",
                files_changed: 2,
                diff: String::new(),
                error: None,
            },
        };
        prepared.record_write(Err(WriteError::RolledBack {
            source: Box::new(WriteError::Io {
                path: PathBuf::from("B.kt"),
                source: std::io::Error::other("injected write failure"),
            }),
        }));
        assert_eq!(prepared.report.status, "rolled_back");
        assert!(
            prepared
                .report
                .error
                .unwrap()
                .contains("injected write failure")
        );
    }
}
