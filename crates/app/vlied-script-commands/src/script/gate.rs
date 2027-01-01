// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic gate of a returned edit set, and what a staging call does
//! with the transaction that passes it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_runtime::evaluation::EvalMode;
use vlie_salsa::VlieDatabase;
use vlie_script::{DiagnosticsDelta, Limits, RunOutput, Script, ScriptError, SemanticGate};
use vlie_script::StagedTrial;
use vlie_vfs::Vfs;

use super::{CheckSettings, transaction};
use crate::Loaded;

/// The workspace revision from which a transform builds its semantic draft, at the
/// revision the script read.
pub struct Gated<'a> {
    pub db: &'a VlieDatabase,
    pub vfs: &'a Vfs,
    pub layout: &'a vlie_workspace::SourceLayout,
}

impl<'a> Gated<'a> {
    /// The workspace a command session retains.
    pub fn of(loaded: &'a Loaded) -> Self {
        Self {
            db: &loaded.db,
            vfs: &loaded.vfs,
            layout: &loaded.layout,
        }
    }
}

impl CheckSettings {
    /// Admits the edits `tx` of a script that started at `started` and gives
    /// their physical transaction, or refuses them when they add an error to
    /// `workspace` (REQ-0643). The workspace is as it was afterwards. A
    /// `staging` call also gets the preview and write batch of what passed,
    /// which [`conclude`] uses once the write turn is over.
    pub fn gate(
        &self,
        workspace: Gated<'_>,
        tx: &RefactoringTransaction,
        trial: Option<StagedTrial>,
        staging: bool,
        (started, limits): (Instant, Limits),
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<Admitted, ScriptError> {
        let Gated {
            db,
            vfs,
            layout,
        } = workspace;
        let tx = SemanticGate {
            root: &self.project_root,
            vfs,
            layout,
            use_workspace_config: true,
            jobs: self.jobs,
            deadline: Some((started, limits.deadline)),
        }
        .validate_for_write_with_trial(db, tx, trial, cancelled)?;
        let prepared = staging
            .then(|| transaction::Prepared::new(db, vfs, &self.project_root, &tx))
            .transpose()
            .map_err(|error| ScriptError::Raised(error.to_string()))?;
        Ok(Admitted { tx, prepared })
    }

    /// Computes the semantic diagnostic delta of staged edits `tx` for a
    /// `verify = "no_new_errors"` evaluation on `workspace` (REQ-6221).
    /// The workspace is as it was afterwards.
    pub fn gate_delta(
        &self,
        workspace: Gated<'_>,
        tx: &RefactoringTransaction,
        trial: Option<StagedTrial>,
        (started, limits): (Instant, Limits),
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<DiagnosticsDelta, ScriptError> {
        let Gated {
            db,
            vfs,
            layout,
        } = workspace;
        SemanticGate {
            root: &self.project_root,
            vfs,
            layout,
            use_workspace_config: true,
            jobs: self.jobs,
            deadline: Some((started, limits.deadline)),
        }
        .check_delta_with_trial(db, tx, trial, cancelled, |db, vfs, introduced| {
            transaction::render_introduced_diagnostics(
                db,
                vfs,
                &self.project_root,
                &self.formats,
                introduced,
            )
        })
    }
}

/// What passed the semantic gate.
pub struct Admitted {
    /// The physical transaction.
    pub tx: RefactoringTransaction,
    /// Its preview and write batch, for a staging call.
    pub prepared: Option<transaction::Prepared>,
}

/// Previews or writes, as `script` asks, what a staging call's gate admitted.
pub fn conclude(
    output: &mut RunOutput,
    script: &Script,
    root: &Path,
    (prepared, editor): (transaction::Prepared, Option<transaction::EditorSnapshot>),
    cancelled: &AtomicBool,
) {
    if cancelled.load(Ordering::Acquire) {
        output.result = Err(ScriptError::Cancelled);
    } else if let Ok(result) = &mut output.result
        && let Some(mode) = staging_mode(script)
    {
        let report =
            prepared
                .with_editor(editor)
                .finish(root, mode, script.allow_dirty(), cancelled);
        result.gate_pending = false;
        result.transaction_report = Some(Box::new(report));
    }
}

/// The mode of a call that stages edits.
pub fn staging_mode(script: &Script) -> Option<EvalMode> {
    script
        .evaluation()
        .map(|(mode, _)| mode)
        .filter(|mode| *mode != EvalMode::ReadOnly)
}

/// A returned transform edit set, which its semantic gate has yet to admit.
/// `run_on` has already finished the preview or write of the other staged
/// edits.
pub fn transaction_of<'a>(
    output: &'a RunOutput,
    script: &Script,
) -> Option<&'a RefactoringTransaction> {
    let result = output.result.as_ref().ok()?;
    if staging_mode(script).is_some() && !result.gate_pending {
        return None;
    }
    result.transaction.as_deref()
}
