// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic gate of a returned edit set, and what a staging call does
//! with the transaction that passes it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use vlie_common::evaluation::EvalMode;
use vlie_salsa::VlieDatabase;
use vlie_script::{DiagnosticsDelta, Limits, RunOutput, Script, ScriptError, SemanticGate};
use vlie_service::transaction::RefactoringTransaction;
use vlie_vfs::Vfs;

use super::{CheckSettings, transaction};
use crate::Loaded;

/// The writable workspace a transform's semantic gate runs on, at the
/// revision the script read.
pub(crate) struct Gated<'a> {
    pub(crate) db: &'a mut VlieDatabase,
    pub(crate) vfs: &'a Vfs,
    pub(crate) layout: &'a vlie_workspace::SourceLayout,
    pub(crate) config: vlie_salsa::DiagnosticsConfig,
}

impl<'a> Gated<'a> {
    /// The workspace a command session retains.
    pub(crate) fn of(loaded: &'a mut Loaded) -> Self {
        let config = crate::installed_diagnostics_config(&loaded.db);
        Self {
            db: &mut loaded.db,
            vfs: &loaded.vfs,
            layout: &loaded.layout,
            config,
        }
    }
}

impl CheckSettings {
    /// Admits the edits `tx` of a script that started at `started` and gives
    /// their physical transaction, or refuses them when they add an error to
    /// `workspace` (REQ-0643). The workspace is as it was afterwards. A
    /// `staging` call also gets the preview and write batch of what passed,
    /// which [`conclude`] uses once the write turn is over.
    pub(crate) fn gate(
        &self,
        workspace: Gated<'_>,
        tx: &RefactoringTransaction,
        staging: bool,
        (started, limits): (Instant, Limits),
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<Admitted, ScriptError> {
        let Gated {
            db,
            vfs,
            layout,
            config,
        } = workspace;
        let tx = SemanticGate {
            root: &self.project_root,
            vfs,
            layout,
            config: Some(config),
            jobs: self.jobs,
            deadline: Some((started, limits.deadline)),
        }
        .validate_for_write(db, tx, cancelled)?;
        let prepared = staging
            .then(|| transaction::Prepared::new(db, vfs, &self.project_root, &tx))
            .transpose()
            .map_err(|error| ScriptError::Raised(error.to_string()))?;
        Ok(Admitted { tx, prepared })
    }

    /// Computes the semantic diagnostic delta of staged edits `tx` for a
    /// `verify = "no_new_errors"` evaluation on `workspace` (REQ-6221).
    /// The workspace is as it was afterwards.
    pub(crate) fn gate_delta(
        &self,
        workspace: Gated<'_>,
        tx: &RefactoringTransaction,
        (started, limits): (Instant, Limits),
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<DiagnosticsDelta, ScriptError> {
        let Gated {
            db,
            vfs,
            layout,
            config,
        } = workspace;
        SemanticGate {
            root: &self.project_root,
            vfs,
            layout,
            config: Some(config),
            jobs: self.jobs,
            deadline: Some((started, limits.deadline)),
        }
        .check_delta(db, tx, cancelled, |db, vfs, introduced| {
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
pub(crate) struct Admitted {
    /// The physical transaction.
    pub(crate) tx: RefactoringTransaction,
    /// Its preview and write batch, for a staging call.
    pub(crate) prepared: Option<transaction::Prepared>,
}

/// Previews or writes, as `script` asks, what a staging call's gate admitted.
pub(crate) fn conclude(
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
pub(crate) fn staging_mode(script: &Script) -> Option<EvalMode> {
    script
        .evaluation()
        .map(|(mode, _)| mode)
        .filter(|mode| *mode != EvalMode::ReadOnly)
}

/// A returned transform edit set, which its semantic gate has yet to admit.
/// `run_on` has already finished the preview or write of the other staged
/// edits.
pub(crate) fn transaction_of<'a>(
    output: &'a RunOutput,
    script: &Script,
) -> Option<&'a RefactoringTransaction> {
    let result = output.result.as_ref().ok()?;
    if staging_mode(script).is_some() && !result.gate_pending {
        return None;
    }
    result.transaction.as_deref()
}
