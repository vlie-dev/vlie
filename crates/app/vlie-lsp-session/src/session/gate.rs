// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Admission of a script's semantic draft or staged read at a validated
//! workspace revision (SPC-0350). The proposed texts belong to independent
//! Salsa storage and never invalidate a snapshot of the editor's workspace.

use vlie_lsp_scheduling::gates::GateMark;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

use super::SessionError;
use crate::server::ServerState;

/// The immutable workspace revision that a semantic gate or staged read uses
/// to create its own isolated draft.
pub struct GateWorkspace<'a> {
    /// The workspace's database, used only to copy its inputs.
    pub db: &'a VlieDatabase,
    /// The workspace's file identities and texts.
    pub vfs: &'a Vfs,
    /// How the workspace places a created source.
    pub layout: &'a vlie_workspace::SourceLayout,
}

impl ServerState {
    /// Lend the workspace revision to `gate` for this turn, if it still
    /// stands at `revision`, that of the [`CommandSnapshot`] the gate's
    /// transaction was made on.
    ///
    /// The turn changes no input for good, so it isn't a new revision: a
    /// later gate or analysis wave of `revision` goes ahead.
    ///
    /// [`CommandSnapshot`]: super::CommandSnapshot
    ///
    /// # Errors
    /// Returns [`SessionError::RevisionChanged`] when the workspace changed,
    /// and an error when it has no configuration yet or `gate` unwinds.
    pub fn gate_turn<T>(
        &mut self,
        revision: u64,
        gate: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        self.admit_draft(revision, gate)
    }

    /// The mark of a snapshot taken in this turn of the writer.
    pub fn gate_mark(&self) -> GateMark {
        self.workspace.gates.mark()
    }

    /// Lend the workspace revision to `read` for this turn, as
    /// [`gate_turn`](Self::gate_turn) does, for a script's read of the edits
    /// it has staged.
    ///
    /// # Errors
    /// As [`gate_turn`](Self::gate_turn).
    pub fn staged_read_turn<T>(
        &mut self,
        revision: u64,
        read: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        self.admit_draft(revision, read)
    }

    fn admit_draft<T>(
        &mut self,
        revision: u64,
        gate: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        if self.workspace.db_mutations != revision {
            return Err(SessionError::RevisionChanged);
        }
        self.workspace.db.diagnostics_config().ok_or(SessionError::Unavailable)?;
        crate::idle::command_activity(self);
        let workspace = &self.workspace;
        vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
            gate(GateWorkspace {
                db: &workspace.db,
                vfs: &workspace.vfs,
                layout: &workspace.layout,
            })
        }))
        .map_err(|panic| SessionError::of_unwind(panic.as_ref()))
    }
}
