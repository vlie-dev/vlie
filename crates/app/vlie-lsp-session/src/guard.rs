// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The snapshot guard (REQ-8796, SPC-0260).
//!
//! A database write waits until every snapshot of the revision drops. A
//! run on an analysis thread drops its snapshot once Salsa's cancellation
//! reaches it, but a run still queued for a thread holds its snapshot until
//! a thread takes it, so a saturated pool would hold the write up. Every
//! snapshot handed to an analysis thread therefore waits in a [`vlie_lsp_scheduling::snapshots::Claim`]
//! the thread takes it from when the run starts. Before a main-loop write
//! that finds more than [`MAX_OUTSTANDING_SNAPSHOTS`] live, the guard drops
//! every snapshot no thread has claimed yet, and the write cancels the
//! runs that did.
//!
//! The guard never changes what a run answers. A run whose snapshot it
//! dropped ends cancelled, as the write would have cancelled it, and goes
//! on by its request's or job's cancellation rules: it asks the main loop
//! for a snapshot of the revision the write made, which the main loop
//! hands out only after the write, once every snapshot of the old revision
//! has dropped.

use std::time::Instant;

use vlie_lsp_scheduling::snapshots::{Breach, MAX_OUTSTANDING_SNAPSHOTS};

use crate::server::ServerState;
use crate::window;

/// The main-loop write a guard check comes before, which the breach log
/// names so a report of one says what the write was (REQ-8796).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Update {
    /// An open document's text, from `didOpen`, `didClose`, or the open
    /// documents put back after an index install or a reload.
    Document,
    /// A single open document edit from `didChange`, whose diagnostic cache
    /// invalidation is scoped to the edited file's cross-file surface.
    DocumentEdit,
    /// A file change from the disk: a watcher report, the scanner, a
    /// rescan or a membership change.
    Disk,
    /// The workspace index a scan built.
    Index,
    /// The classpath a build sync resolved.
    Classpath,
    /// A `.vlie.toml` change.
    Configuration,
    /// A reload, which replaces the database.
    Reload,
    /// The completion usage counts a collection gathered.
    UsageCounts,
    /// A memo sweep, which cancels every snapshot as a write does.
    Sweep,
    /// The proposed texts of a script's write turn, which the turn removes
    /// again.
    Gate,
}

impl Update {
    /// The write, as the breach log names it.
    fn describe(self) -> &'static str {
        match self {
            Update::Document | Update::DocumentEdit => "a document change",
            Update::Disk => "a disk change",
            Update::Index => "an index install",
            Update::Classpath => "a classpath install",
            Update::Configuration => "a configuration change",
            Update::Reload => "a reload",
            Update::UsageCounts => "a usage count update",
            Update::Sweep => "a memo sweep",
            Update::Gate => "a script's write turn",
        }
    }
}

impl ServerState {
    /// Guard `update`, the main-loop write about to happen, against runaway
    /// snapshots (REQ-8796). Call it only before a write that changes an
    /// input, as a write is what waits on the snapshots. It also counts the
    /// write in `db_mutations`, which tells a deferred request a write
    /// landed.
    pub fn before_db_mutation(&mut self, update: Update) {
        self.record_db_mutation(update);
        self.guard_snapshots(update, Instant::now());
    }

    /// Record a completed or imminent database mutation without checking
    /// outstanding snapshots.
    pub fn record_db_mutation(&mut self, update: Update) {
        match update {
            Update::UsageCounts | Update::Sweep => {}
            Update::DocumentEdit => {
                self.workspace.diagnostics.lock().bump_generation();
            }
            Update::Document
            | Update::Disk
            | Update::Index
            | Update::Classpath
            | Update::Configuration
            | Update::Reload
            | Update::Gate => {
                self.workspace.diagnostics.lock().clear();
            }
        }
        self.workspace.db_mutations += 1;
        self.workspace.gates.before_write();
    }

    /// The check of [`Self::before_db_mutation`] at `now`, with the breach it
    /// recorded, if any. A semantic gate calls it alone, because its writes
    /// leave the workspace at the revision it was.
    pub fn guard_snapshots(&mut self, update: Update, now: Instant) -> Option<Breach> {
        let outstanding = self.workspace.db.outstanding_snapshots();
        if outstanding <= MAX_OUTSTANDING_SNAPSHOTS {
            return None;
        }
        // Read before the breach releases any snapshot: each permit taken
        // backs one handle background work holds, and the rest are
        // interactive requests' (REQ-1300).
        let background = self.background.as_ref().map_or_else(String::new, |budget| {
            format!(
                ", {} of {} background permits taken",
                budget.taken(),
                budget.slots()
            )
        });
        let breach = self.workspace.snapshots.breach(now);
        window::log_warning(
            &self.client,
            format!(
                "{outstanding} database snapshots were live at {} (limit \
                 {MAX_OUTSTANDING_SNAPSHOTS}{background}): released {} queued for analysis \
                 and cancelled the {} claimed",
                update.describe(),
                breach.released,
                outstanding.saturating_sub(breach.released),
            ),
        );
        if breach.warn_user {
            window::show_warning(
                &self.client,
                format!(
                    "Vlie cancelled analysis {} times in 60 seconds because more than \
                     {MAX_OUTSTANDING_SNAPSHOTS} database snapshots were live during an update",
                    breach.breaches_in_window,
                ),
            );
        }
        Some(breach)
    }
}

#[cfg(test)]
#[path = "guard/wire_tests.rs"]
pub(crate) mod test_wire;
