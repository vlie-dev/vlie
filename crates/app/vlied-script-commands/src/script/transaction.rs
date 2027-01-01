// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepare a script's validated edits on its snapshot, then release the
//! snapshot before previewing or writing the owned batch.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Value, json};
use vlie_core::{FileId, canonical_target, require_under};
use vlie_diagnostics::{Diagnostic, Severity};
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_lsp_editor_state::versioned_edits::OpenBuffer;
use vlie_lsp_session::session::WorkspaceActor;
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::VlieDatabase;
use vlie_script::{DiagnosticsDelta, RunOutput, Script, ScriptError, TransactionReport};
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::{WriteBatch, WriteError, WriteOptions, WriteOutcome};

use super::CheckSettings;
use crate::{FileDiagnostic, RelatedLocation, output, relativize, render_merged_files};

/// Why a script transaction could not be prepared.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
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
#[cfg(feature = "test-utils")]
pub use editor::REVISION_LOOKUPS;
pub use editor::{changed_buffer, inverse_edits};

/// Owned connection records from the analysis revision.
#[derive(Clone)]
pub struct EditorSnapshot {
    pub actor: Arc<WorkspaceActor>,
    pub buffers: Vec<OpenBuffer>,
}

pub struct Prepared {
    batch: WriteBatch,
    report: TransactionReport,
    editor: Option<EditorSnapshot>,
}

impl Prepared {
    /// The prepared native-file write batch.
    pub fn batch(&self) -> &WriteBatch {
        &self.batch
    }

    /// Current transaction report.
    pub fn report(&self) -> &TransactionReport {
        &self.report
    }

    /// Construct a specified initial report for a writer failure fixture.
    #[cfg(feature = "test-utils")]
    pub fn test_from_report(report: TransactionReport) -> Self {
        Self {
            batch: WriteBatch::default(),
            report,
            editor: None,
        }
    }

    pub fn new(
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
            diagnostics_delta: None,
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
                diagnostics_delta: None,
            },
            editor: None,
        }
    }

    pub(super) fn set_diagnostics_delta(&mut self, delta: DiagnosticsDelta) {
        self.report.diagnostics_delta = Some(delta);
    }

    pub(super) fn roll_back(mut self, delta: DiagnosticsDelta) -> TransactionReport {
        let count = delta.introduced.len();
        self.report.status = "rolled_back";
        self.report.error = Some(format!(
            "transaction introduces {count} error-level {}",
            if count == 1 {
                "diagnostic"
            } else {
                "diagnostics"
            }
        ));
        self.report.diagnostics_delta = Some(delta);
        self.report
    }

    pub fn finish(
        mut self,
        root: &Path,
        mode: EvalMode,
        allow_dirty: bool,
        cancelled: &AtomicBool,
    ) -> TransactionReport {
        if mode == EvalMode::Commit && self.report.error.is_none() {
            if !vlie_sync_dispatch::is_workspace_trusted(root) {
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

    pub fn record_write(&mut self, result: Result<WriteOutcome, WriteError>) {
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

/// The shared CLI JSON and MCP evaluation object, including transaction status.
pub fn evaluation_result(output: &RunOutput) -> Value {
    match &output.result {
        Ok(result) => {
            let tx = result.transaction_report.as_deref();
            let mut value = json!({
                "ok": tx.is_none_or(|tx| tx.error.is_none()),
                "result": serde_json::from_str::<Value>(&result.text).unwrap_or(Value::Null),
                "tx": {
                    "status": tx.map_or("read_only", |tx| tx.status),
                    "files_changed": tx.map_or(0, |tx| tx.files_changed),
                    "diff": tx.map_or("", |tx| tx.diff.as_str()),
                },
                "truncated": false,
                "stats": {"diff_bytes": tx.map_or(0, |tx| tx.diff.len())},
            });
            if let Some(delta) = tx.and_then(|tx| tx.diagnostics_delta.as_ref()) {
                value["tx"]["diagnostics_delta"] = json!({
                    "fixed": delta.fixed,
                    "introduced": delta.introduced,
                });
            }
            if let Some(error) = tx.and_then(|tx| tx.error.as_ref()) {
                value["tx"]["error"] = json!(error);
            }
            value
        }
        Err(error) => {
            json!({
                "ok": false,
                "result": null,
                "tx": {
                    "status": if matches!(error, ScriptError::Conflict) { "conflict" } else { "refused" },
                    "files_changed": 0,
                    "diff": "",
                    "error": error.to_string(),
                },
                "truncated": false,
                "stats": {"diff_bytes": 0},
            })
        }
    }
}

/// Finishes a prepared transaction after evaluation, running the semantic
/// gate when `verify = "no_new_errors"` before `dry_run` returns or `commit`
/// writes.
pub fn finish_staged(
    settings: &CheckSettings,
    script: &Script,
    output: &mut RunOutput,
    prepared: Option<Prepared>,
    cancelled: &AtomicBool,
    gate: impl FnOnce(&RefactoringTransaction) -> Result<DiagnosticsDelta, ScriptError>,
) {
    let Ok(result) = &mut output.result else {
        return;
    };
    let Some((mode, verify)) = script.evaluation() else {
        return;
    };
    let Some(mut prepared) = prepared else {
        return;
    };
    if verify == Verify::NoNewErrors
        && let Some(tx) = result.transaction.as_deref()
    {
        match gate(tx) {
            Ok(delta) if !delta.introduced.is_empty() => {
                result.transaction_report = Some(Box::new(prepared.roll_back(delta)));
                return;
            }
            Ok(delta) => prepared.set_diagnostics_delta(delta),
            Err(error) => {
                output.result = Err(error);
                return;
            }
        }
    }
    result.transaction_report = Some(Box::new(prepared.finish(
        &settings.project_root,
        mode,
        script.allow_dirty(),
        cancelled,
    )));
}

#[cfg(feature = "test-utils")]
thread_local! {
    pub static INTRODUCED_GROUP_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Group findings by file in first-seen order to preserve view precedence.
pub fn group_introduced(introduced: &[(FileId, Diagnostic)]) -> Vec<(FileId, Vec<&Diagnostic>)> {
    let mut by_file: Vec<(FileId, Vec<&Diagnostic>)> = Vec::new();
    let mut indices = FxHashMap::default();
    for (file_id, diagnostic) in introduced {
        #[cfg(feature = "test-utils")]
        INTRODUCED_GROUP_STEPS.with(|steps| steps.set(steps.get() + 1));
        let index = *indices.entry(*file_id).or_insert_with(|| {
            let index = by_file.len();
            by_file.push((*file_id, Vec::new()));
            index
        });
        by_file[index].1.push(diagnostic);
    }
    by_file
}

/// Renders error-level diagnostics introduced by a transaction in the CLI's
/// JSON shape, merging multi-compilation views and attaching quickfix code actions.
pub fn render_introduced_diagnostics(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    formats: &vlie_sync_dispatch::FormatConfigs,
    introduced: &[(FileId, Diagnostic)],
) -> Vec<Value> {
    let by_file = group_introduced(introduced);
    let mut reported = Vec::with_capacity(introduced.len());
    for (file_id, diagnostics) in by_file {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let file_path = vlie_core::path_from_logical(sf.path(db).as_str());
        let path = relativize(&file_path, project_root);
        let source = sf.content(db).clone();
        let language = sf.language(db);
        let options = vlied_format::options_or_default(formats, &file_path, language);
        let fixes = vlied_edit_commands::diagnostic_actions::diagnostic_code_actions(
            db,
            sf,
            diagnostics.iter().copied(),
            &options,
        );
        for (diagnostic, fixes) in diagnostics.into_iter().zip(fixes) {
            let related = diagnostic
                .related()
                .iter()
                .filter_map(|rel| {
                    let target = db.lookup_file(rel.file)?;
                    Some(RelatedLocation {
                        path: relativize(
                            &vlie_core::path_from_logical(target.path(db).as_str()),
                            project_root,
                        ),
                        source: target.content(db).clone(),
                        range: rel.range,
                        message: rel.message.to_string(),
                    })
                })
                .collect();
            reported.push((
                file_id,
                FileDiagnostic {
                    path: path.clone(),
                    source: source.clone(),
                    language,
                    related,
                    fixes,
                    diagnostic: diagnostic.clone(),
                    partial: false,
                    severity: Severity::Error,
                    lint: diagnostic.kind.javac_lint(),
                    compilations: Vec::new(),
                    module: None,
                },
            ));
        }
    }
    let merged = render_merged_files(db, vfs, reported);
    output::json_objects(&merged)
}
