// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a run reads: one state of the workspace, and the analysis that
//! reports on it.

use std::path::PathBuf;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_salsa::{CallCancellation, VlieDatabase};
pub use vlie_script_api::{PackagedScriptInfo, PackagedScripts, packaged_scripts};

/// Whether diagnostics come with the fixes they offer, which take longer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CodeActionMode {
    /// The diagnostics alone.
    Omit,
    /// Each with its `codeActions`.
    Include,
}

/// Why checking proposed source overlays failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OverlayError {
    /// An overlay path, extension, or size failed validation.
    #[error("{0}")]
    Invalid(String),
    /// The check was cancelled before completion.
    #[error("overlay check was cancelled")]
    Cancelled,
    /// The workspace changed, so the run's state is no longer there.
    #[error("the workspace changed")]
    Changed,
    /// Workspace loading or analysis failed.
    #[error("{0}")]
    Failed(String),
}

/// Diagnostics and text provenance produced by an isolated overlay check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayDiagnostics {
    /// One JSON object per diagnostic, ordered by path and position, with
    /// `codeActions` included.
    pub diagnostics: Vec<serde_json::Value>,
    /// Text provenance `(relative_path, source_name)` (such as `"overlay"` or
    /// `"disk"`), matching `vlie check --overlay` (REQ-0767, SPC-0760).
    pub text_sources: Vec<(String, String)>,
}

/// A staged file change projected onto a per-call overlay snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagedChange {
    /// Replace the text (and optionally rename to `new_path`) of an existing file.
    Edit {
        /// Original logical path in the base snapshot.
        path: PathBuf,
        /// Resulting logical path (equal to `path` unless renamed).
        new_path: PathBuf,
        /// Resulting UTF-8 source text.
        text: Arc<str>,
    },
    /// Delete an existing source file.
    Delete(PathBuf),
    /// Create a new source file.
    Create {
        /// Logical path of the created file.
        path: PathBuf,
        /// Initial UTF-8 source text.
        text: Arc<str>,
    },
}

/// The exact source inputs installed in an isolated script trial.
pub struct StagedInputs {
    /// File table of the trial state.
    pub vfs: Arc<vlie_vfs::Vfs>,
    /// Source changes installed on the admitted base revision.
    pub sources: Vec<vlie_workspace::TemporarySource>,
}

/// An isolated source revision that can be reused by its semantic gate.
pub struct StagedTrial {
    /// The trial's private database and computed answers.
    pub db: vlie_salsa::AnalysisDraft,
    /// File table of the trial state.
    pub vfs: Arc<vlie_vfs::Vfs>,
    /// Source changes installed on the admitted base revision.
    pub sources: Vec<vlie_workspace::TemporarySource>,
}

impl StagedTrial {
    /// Whether this trial contains exactly the requested physical changes.
    /// A create may have an already allocated ID for stable script handles.
    pub fn matches_sources(&self, sources: &[vlie_workspace::TemporarySource]) -> bool {
        use vlie_workspace::TemporarySource;

        fn key(source: &TemporarySource) -> (Option<FileId>, Option<&str>) {
            match source {
                TemporarySource::Edit { file, .. } | TemporarySource::Delete(file) => {
                    (Some(*file), None)
                }
                TemporarySource::Create { path, .. } => (None, Some(path.as_str())),
            }
        }

        let installed: rustc_hash::FxHashMap<_, _> = self
            .sources
            .iter()
            .map(|source| (key(source), source))
            .collect();
        if installed.len() != self.sources.len() || installed.len() != sources.len() {
            return false;
        }
        let mut matched = rustc_hash::FxHashSet::default();
        sources.iter().all(|source| {
            let key = key(source);
            matched.insert(key)
                && match (installed.get(&key).copied(), source) {
                    (
                        Some(TemporarySource::Edit {
                            path: a, text: x, ..
                        }),
                        TemporarySource::Edit {
                            path: b, text: y, ..
                        },
                    ) => a == b && x == y,
                    (Some(TemporarySource::Delete(_)), TemporarySource::Delete(_)) => true,
                    (
                        Some(TemporarySource::Create {
                            text: x, file: a, ..
                        }),
                        TemporarySource::Create {
                            text: y, file: b, ..
                        },
                    ) => x == y && (b.is_none() || a == b),
                    _ => false,
                }
        })
    }
}

/// An isolated per-call snapshot with staged edits installed as overlays.
pub struct StagedSnapshot {
    /// Private database with staged texts applied; never shared as workspace state.
    pub db: vlie_salsa::AnalysisDraft,
    /// Optional host analysis bound to the private snapshot's VFS. When `None`,
    /// the host's base [`Analysis`] is queried against `db`.
    pub analysis: Option<Arc<dyn Analysis>>,
    /// Declaring [`FileId`]s of touched files and their dependents in `db`,
    /// used as the default file set for `tx.check()`.
    pub checked: Vec<FileId>,
    /// Physical inputs of an application trial, when available for final
    /// semantic validation.
    pub inputs: Option<StagedInputs>,
}

impl StagedSnapshot {
    /// Transfers the isolated database and its physical inputs to the gate.
    pub fn into_trial(self) -> Option<StagedTrial> {
        let inputs = self.inputs?;
        Some(StagedTrial {
            db: self.db,
            vfs: inputs.vfs,
            sources: inputs.sources,
        })
    }
}

/// Staged reads against a validated workspace revision. Each call admits a
/// turn. The run retains its independent draft between those turns.
pub trait StagedTurns: Send + Sync {
    /// Validates the revision of `base`, installs a draft in `cached` if
    /// the proposed source changes need one, and reads that state once.
    /// Returns a new handle on the workspace when the admitted turn ends.
    ///
    /// # Errors
    /// Returns [`OverlayError::Changed`] when the workspace no longer stands at
    /// the state of `base`, [`OverlayError::Cancelled`] when `cancellation`
    /// ends the turn, and [`OverlayError::Failed`] when it can't be taken.
    fn read(
        &self,
        base: VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
        cached: &mut Option<StagedSnapshot>,
        read: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
    ) -> Result<VlieDatabase, OverlayError>;
}

/// A staging operation the embedding analysis could not complete.
#[derive(Debug, thiserror::Error)]
pub enum TransactionHostError {
    /// The requested path escapes the workspace.
    #[error("path is outside the workspace")]
    OutsideWorkspace,
    /// The snapshot has no workspace.
    #[error("no workspace")]
    NoWorkspace,
    /// No current diagnostic offers the requested fix.
    #[error("no offered fix has identifier {0}")]
    FixNotFound(String),
    /// The identifier refers to distinct edits.
    #[error("fix identifier {0} matches multiple edits")]
    AmbiguousFix(String),
    /// An error from the embedding application's analysis or preparation.
    #[error(transparent)]
    Host(Box<dyn std::error::Error + Send + Sync>),
}

/// The diagnostics of the command line and the editor, which the embedding
/// application computes because they need its configuration and its worker
/// pool. A script reads the same objects those surfaces print (REQ-0782).
pub trait Analysis: Send + Sync {
    /// Validate a declared path argument and express it relative to the client's workspace.
    ///
    /// # Errors
    /// Returns an error when the host refuses the supplied path.
    fn argument_path(&self, path: &str) -> Result<String, TransactionHostError> {
        Ok(path.to_owned())
    }

    /// Resolve a source path supplied by a script into workspace-relative coordinates.
    ///
    /// # Errors
    /// Returns an error when the host refuses the supplied path.
    fn input_path(&self, path: &str) -> Result<String, TransactionHostError> {
        Ok(path.to_owned())
    }

    /// Resolve a path relative to the workspace before staging it. Hosts with
    /// a filesystem resolve symlinks and check the canonical root here.
    ///
    /// # Errors
    /// Returns an error when the path cannot be resolved within the workspace.
    fn transaction_path(&self, root: &str, path: &str) -> Result<String, TransactionHostError> {
        let root = vlie_core::path_from_logical(root);
        let sub = vlie_core::path_from_logical(path);
        if sub
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(TransactionHostError::OutsideWorkspace);
        }
        let joined = vlie_core::join_path(&root, &sub);
        if joined.starts_with(&root) {
            Ok(vlie_core::logical_path(&joined).to_string())
        } else {
            Err(TransactionHostError::OutsideWorkspace)
        }
    }

    /// Capture the validated edit and its original contents while its
    /// snapshot is still held. The caller may write only after evaluation.
    ///
    /// # Errors
    /// Returns an error if the host cannot prepare the transaction.
    fn prepare_transaction(
        &self,
        _: &VlieDatabase,
        _: &vlie_ide_edit::transaction::RefactoringTransaction,
    ) -> Result<(), TransactionHostError> {
        Ok(())
    }

    /// Receive the final staged source revision for semantic validation after
    /// evaluation. Hosts that need the gate can retain its already computed
    /// answers until admission of the returned transaction.
    fn retain_staged_trial(&self, _trial: StagedTrial) {}

    /// Resolve a stable `quickfix` code action identifier to its unique current edit.
    ///
    /// # Errors
    /// Returns an error if the fix is missing, ambiguous or cannot be resolved.
    fn transaction_code_action(
        &self,
        _: &VlieDatabase,
        id: &str,
    ) -> Result<vlie_ide_edit::transaction::RefactoringTransaction, TransactionHostError> {
        Err(TransactionHostError::FixNotFound(id.to_owned()))
    }

    /// Formatting options of a file whose import block the script edits.
    fn format_options(
        &self,
        _: &VlieDatabase,
        _: FileId,
    ) -> vlie_ide_edit::formatting::FormatOptions {
        vlie_ide_edit::formatting::FormatOptions::default()
    }

    /// The files of `files` a check of the whole workspace reports on.
    fn checked(&self, _: &VlieDatabase, files: Vec<FileId>) -> Vec<FileId> {
        files
    }

    /// One JSON object per diagnostic of `files`, as `vlie check --format
    /// json` prints it, ordered by path and position. With [`CodeActionMode::Omit`]
    /// the `codeActions` are empty. Returns `None` when the analysis was cancelled.
    ///
    /// Cancelling the run cancels `db` and every handle cloned from it.
    /// Work that asks no query looks at `db`'s
    /// [`call_cancelled`](vlie_salsa::Db::call_cancelled).
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>>;

    /// Diagnostics and text provenance for proposed source `overlays` checked
    /// in a private workspace snapshot, ordered by path and position, with
    /// `codeActions` included. When `paths` is `None`, checks the proposed files and
    /// their dependents in the working set; when `Some`, checks the workspace
    /// files whose relative path matches `paths` (keeping compilation-level
    /// diagnostics).
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::Invalid`] when validation rejects an overlay,
    /// [`OverlayError::Cancelled`] when cancelled, or [`OverlayError::Failed`]
    /// for other check failures.
    fn overlay_diagnostics(
        &self,
        _overlays: &[(PathBuf, Arc<str>)],
        _paths: Option<&dyn Fn(&str) -> bool>,
        _cancellation: Arc<CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        Err(OverlayError::Failed(
            "overlay diagnostics are unavailable in this host".to_owned(),
        ))
    }

    /// Diagnostics and text provenance for proposed source `overlays` layered
    /// on top of a staged snapshot `db`, ordered by path and position, with
    /// `codeActions` included. Hosts with staged overlay support override this so
    /// `workspace.diagnostics(..., overlays = [...])` after staging sees both
    /// staged edits and explicit overlays (with explicit overlays winning per
    /// path).
    ///
    /// # Errors
    /// Returns [`OverlayError::Invalid`], [`OverlayError::Cancelled`], or
    /// [`OverlayError::Failed`].
    fn staged_overlay_diagnostics(
        &self,
        _staged_db: &VlieDatabase,
        overlays: &[(PathBuf, Arc<str>)],
        paths: Option<&dyn Fn(&str) -> bool>,
        cancellation: Arc<CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        self.overlay_diagnostics(overlays, paths, cancellation)
    }

    /// How this host builds a trial at a validated workspace revision. `None` for a host that builds a private
    /// [`staged_snapshot`](Self::staged_snapshot) instead.
    fn staged_turns(&self) -> Option<&dyn StagedTurns> {
        None
    }

    /// Build an isolated per-call snapshot reflecting `changes` as overlays
    /// over `base` without mutating the shared VFS or publishing workspace
    /// state.
    ///
    /// # Errors
    /// Returns [`OverlayError`] when the snapshot cannot be built or was
    /// cancelled.
    fn staged_snapshot(
        &self,
        _base: &VlieDatabase,
        _changes: &[StagedChange],
        _cancellation: Arc<CallCancellation>,
    ) -> Result<StagedSnapshot, OverlayError> {
        Err(OverlayError::Failed(
            "staged snapshots are unavailable in this host".to_owned(),
        ))
    }
}

/// One state of a workspace, which the run owns until it ends.
pub struct Snapshot {
    /// The run's own handle to the database.
    pub db: VlieDatabase,
    /// The workspace root's logical path, without a trailing slash.
    pub root: SmolStr,
    /// Where diagnostics come from.
    pub analysis: Arc<dyn Analysis>,
    /// The packaged scripts the caller may run, in name order: the bundled
    /// ones and, once the user trusts it, the workspace's own (REQ-0792).
    pub scripts: PackagedScripts,
}
