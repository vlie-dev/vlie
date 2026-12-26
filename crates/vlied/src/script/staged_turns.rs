// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's reads of staged edits in the write turn of the database that
//! owns the workspace (SPC-0350): the daemon's retained command session, or
//! an attached editor's language server.

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_lsp::session::{GateMark, SessionEndpoint, SessionError};
use vlie_salsa::{CallCancellation, DiagnosticsConfig, VlieDatabase};
use vlie_script::{OverlayError, StagedChange, StagedSnapshot, StagedTurns};
use vlie_vfs::Vfs;
use vlie_workspace::SourceLayout;

use super::analysis::{CheckAnalysis, map_overlay_error};
use super::{CheckSettings, Gated};
use crate::overlay::{CreatedFiles, LentStaged, with_staged_turn};

/// The script's view of staged state that a turn lent it.
fn snapshot(
    settings: &CheckSettings,
    layout: Arc<SourceLayout>,
    lent: LentStaged,
) -> StagedSnapshot {
    let analysis = CheckAnalysis::staged(settings.clone(), lent.vfs, layout, lent.config);
    StagedSnapshot {
        db: lent.db,
        analysis: Some(Arc::new(analysis)),
        checked: lent.checked,
    }
}

/// Turns on a database this call holds alone: that of the daemon's retained
/// command session.
pub(crate) struct SessionTurns {
    pub(crate) settings: CheckSettings,
    /// The session's database, which the session takes back after the run.
    pub(crate) db: Mutex<VlieDatabase>,
    pub(crate) vfs: Arc<Vfs>,
    pub(crate) layout: Arc<SourceLayout>,
    pub(crate) config: DiagnosticsConfig,
    pub(crate) created: CreatedFiles,
}

impl StagedTurns for SessionTurns {
    fn read(
        &self,
        base: VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
        read: &mut dyn FnMut(&StagedSnapshot),
    ) -> Result<VlieDatabase, OverlayError> {
        // The turn's first write waits for every other handle.
        drop(base);
        let mut db = self.db.lock();
        let workspace = Gated {
            db: &mut db,
            vfs: &self.vfs,
            layout: &self.layout,
            config: self.config,
        };
        with_staged_turn(
            workspace,
            &self.settings.project_root,
            changes,
            &cancellation,
            &self.created,
            |lent| {
                read(&snapshot(&self.settings, Arc::clone(&self.layout), lent));
            },
        )
        .map_err(map_overlay_error)?;
        Ok(db.clone())
    }
}

/// Turns on the database of an attached editor's language server.
pub(crate) struct EditorTurns {
    pub(crate) settings: CheckSettings,
    pub(crate) editor: Arc<SessionEndpoint>,
    pub(crate) layout: Arc<SourceLayout>,
    /// The revision the run reads.
    pub(crate) revision: u64,
    /// Tells whether another turn cancelled the run's snapshot.
    pub(crate) mark: Mutex<GateMark>,
    pub(crate) created: CreatedFiles,
}

impl StagedTurns for EditorTurns {
    fn read(
        &self,
        base: VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
        read: &mut dyn FnMut(&StagedSnapshot),
    ) -> Result<VlieDatabase, OverlayError> {
        // The turn's first write waits for every other handle.
        drop(base);
        let root: PathBuf = self.settings.project_root.clone();
        let (turn_root, changes, revision) = (root.clone(), changes.to_vec(), self.revision);
        let stopped = Arc::clone(&cancellation);
        let created = Arc::clone(&self.created);
        let (turn, ()) = self
            .editor
            .lend(
                root,
                &cancellation,
                move |state, lender| {
                    let turn = state.staged_read_turn(revision, |workspace| {
                        let gated = Gated {
                            db: &mut *workspace.db,
                            vfs: workspace.vfs,
                            layout: workspace.layout,
                            config: workspace.config,
                        };
                        with_staged_turn(gated, &turn_root, &changes, &stopped, &created, |lent| {
                            lender.lend(lent);
                        })
                        .map(|()| workspace.db.clone())
                        .map_err(map_overlay_error)
                    });
                    turn.map(|base| (base, state.gate_mark()))
                },
                |lent| read(&snapshot(&self.settings, Arc::clone(&self.layout), lent)),
            )
            .map(|(turn, borrowed)| (turn, borrowed.unwrap_or_default()))
            .map_err(session_error)?;
        let (base, mark) = turn.map_err(session_error)?;
        *self.mark.lock() = mark;
        base
    }

    fn cancelled_by_turn(&self) -> bool {
        self.mark.lock().cause().is_some()
    }
}

fn session_error(error: SessionError) -> OverlayError {
    match error {
        SessionError::RevisionChanged => OverlayError::Changed,
        SessionError::Cancelled => OverlayError::Cancelled,
        other => OverlayError::Failed(other.to_string()),
    }
}
