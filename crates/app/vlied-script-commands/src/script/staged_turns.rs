// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's private draft reads from a retained command or editor workspace revision (SPC-0350).

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_lsp_scheduling::session_error::SessionError;
use vlie_lsp_session::session::SessionEndpoint;
use vlie_salsa::{CallCancellation, VlieDatabase};
use vlie_script::{OverlayError, StagedChange, StagedInputs, StagedSnapshot, StagedTurns};
use vlie_vfs::Vfs;
use vlie_workspace::SourceLayout;

use super::analysis::{CheckAnalysis, map_overlay_error};
use super::{CheckSettings, Gated};
use crate::overlay::{CreatedFiles, StagedLoaded, with_staged_turn};

/// The script's owned view of a staged state.
fn snapshot(
    settings: &CheckSettings,
    layout: Arc<SourceLayout>,
    lent: StagedLoaded,
) -> StagedSnapshot {
    let analysis =
        CheckAnalysis::staged(settings.clone(), Arc::clone(&lent.vfs), layout, lent.config);
    StagedSnapshot {
        db: lent.db,
        analysis: Some(Arc::new(analysis)),
        checked: lent.checked,
        inputs: Some(StagedInputs {
            vfs: lent.vfs,
            sources: lent.sources,
        }),
    }
}

/// Turns on a database this call holds alone: that of the daemon's retained
/// command session.
pub struct SessionTurns {
    pub settings: CheckSettings,
    /// An immutable handle on the retained session revision.
    pub db: Mutex<VlieDatabase>,
    pub vfs: Arc<Vfs>,
    pub layout: Arc<SourceLayout>,
    pub created: CreatedFiles,
}

impl StagedTurns for SessionTurns {
    fn read(
        &self,
        base: VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
        cached: &mut Option<StagedSnapshot>,
        read: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
    ) -> Result<VlieDatabase, OverlayError> {
        // Release the old handle and read the validated workspace revision.
        drop(base);
        let db = self.db.lock();
        let workspace = Gated {
            db: &db,
            vfs: &self.vfs,
            layout: &self.layout,
        };
        if cached.is_none() && !changes.is_empty() {
            *cached = Some(
                with_staged_turn(
                    &workspace,
                    &self.settings.project_root,
                    changes,
                    &cancellation,
                    &self.created,
                    |lent| snapshot(&self.settings, Arc::clone(&self.layout), lent),
                )
                .map_err(map_overlay_error)?,
            );
        }
        let mut handle = db.clone();
        handle.set_call(Some(cancellation));
        read(&handle, cached.as_ref());
        Ok(db.clone())
    }
}

/// Turns on the database of an attached editor's language server.
pub struct EditorTurns {
    pub settings: CheckSettings,
    pub editor: Arc<SessionEndpoint>,
    pub layout: Arc<SourceLayout>,
    /// The revision the run reads.
    pub revision: u64,
    pub created: CreatedFiles,
}

impl StagedTurns for EditorTurns {
    fn read(
        &self,
        base: VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<CallCancellation>,
        cached: &mut Option<StagedSnapshot>,
        read: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
    ) -> Result<VlieDatabase, OverlayError> {
        // Release the old handle and read the validated workspace revision.
        drop(base);
        let root: PathBuf = self.settings.project_root.clone();
        let (turn_root, changes, revision) = (root.clone(), changes.to_vec(), self.revision);
        let stopped = Arc::clone(&cancellation);
        let created = Arc::clone(&self.created);
        let needs_draft = cached.is_none() && !changes.is_empty();
        let (turn, _) = self
            .editor
            .lend(
                root,
                &cancellation,
                move |state, lender| {
                    state.staged_read_turn(revision, |workspace| {
                        let staged = if needs_draft {
                            let gated = Gated {
                                db: workspace.db,
                                vfs: workspace.vfs,
                                layout: workspace.layout,
                            };
                            Some(
                                with_staged_turn(
                                    &gated,
                                    &turn_root,
                                    &changes,
                                    &stopped,
                                    &created,
                                    |lent| lent,
                                )
                                .map_err(map_overlay_error)?,
                            )
                        } else {
                            None
                        };
                        lender.lend((workspace.db.clone(), staged));
                        Ok::<_, OverlayError>(workspace.db.clone())
                    })
                },
                |(mut base, staged)| {
                    base.set_call(Some(Arc::clone(&cancellation)));
                    if let Some(staged) = staged {
                        *cached = Some(snapshot(&self.settings, Arc::clone(&self.layout), staged));
                    }
                    read(&base, cached.as_ref());
                },
            )
            .map_err(session_error)?;
        turn.map_err(session_error)?
    }
}

fn session_error(error: SessionError) -> OverlayError {
    match error {
        SessionError::RevisionChanged => OverlayError::Changed,
        SessionError::Cancelled => OverlayError::Cancelled,
        other => OverlayError::Failed(other.to_string()),
    }
}
