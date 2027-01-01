// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The write turn of a script's semantic gate and of its staged reads
//! (SPC-0350).
//!
//! Each analyzes proposed texts in the workspace's own database and puts
//! every input back before its turn ends. The writer handles nothing else
//! meanwhile, so no snapshot of the proposed revision leaves the turn and no
//! diagnostics computed on it are published. The gate's writes cancel the
//! snapshots other work reads. Because the inputs are the same afterwards,
//! a gate counts apart from the changes of the workspace, and the work it
//! cancelled runs again.

use std::time::Instant;

use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::Vfs;
use vlie_lsp_scheduling::gates::{GateMark, TurnCause};

use super::SessionError;
use crate::guard::Update;
use crate::server::ServerState;

/// What a semantic gate or a staged read borrows for its turn. It must restore every input it
/// changes, and drop every clone of the database, before it returns or
/// unwinds.
pub struct GateWorkspace<'a> {
    /// The writable database.
    pub db: &'a mut VlieDatabase,
    /// The workspace's file identities and texts.
    pub vfs: &'a Vfs,
    /// How the workspace places a created source.
    pub layout: &'a vlie_workspace::SourceLayout,
    /// The workspace's diagnostic configuration.
    pub config: DiagnosticsConfig,
}

impl ServerState {
    /// Lend the writable workspace to `gate` for this turn, if it still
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
        self.write_turn(TurnCause::Gate, revision, gate)
    }

    /// The mark of a snapshot taken in this turn of the writer.
    pub fn gate_mark(&self) -> GateMark {
        self.workspace.gates.mark()
    }

    /// Lend the writable workspace to `read` for this turn, as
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
        self.write_turn(TurnCause::StagedRead, revision, read)
    }

    fn write_turn<T>(
        &mut self,
        cause: TurnCause,
        revision: u64,
        gate: impl FnOnce(GateWorkspace<'_>) -> T,
    ) -> Result<T, SessionError> {
        if self.workspace.db_mutations != revision {
            return Err(SessionError::RevisionChanged);
        }
        let config = self
            .workspace
            .db
            .diagnostics_config()
            .ok_or(SessionError::Unavailable)?;
        crate::idle::command_activity(self);
        // The guard drops queued snapshots, so the turn counts before it.
        self.workspace.gates.begin(cause);
        self.guard_snapshots(Update::Gate, Instant::now());
        let workspace = &mut self.workspace;
        // The gate restores its inputs on an unwind too, and nothing else it
        // captured is read again.
        vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
            gate(GateWorkspace {
                db: &mut workspace.db,
                vfs: &workspace.vfs,
                layout: &workspace.layout,
                config,
            })
        }))
        .map_err(|panic| SessionError::of_unwind(panic.as_ref()))
    }
}
