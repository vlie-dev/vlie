// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background usage collection (SPC-0300) reads current archives and
//! resolves missing lists only for open files on a snapshot after indexing,
//! document opens and closes, and saves. It writes saved open-file lists
//! back and installs the summed `CompletionStats` input on the main loop,
//! so each completion request reads counts of its own revision without waiting.
//! Edits schedule collection on the diagnostic debounce so a client that
//! never saves still gets fresh counts (REQ-3988).
//!
//! `write_back` writes the stores and `turns` keeps a run from waiting on
//! one while it holds a snapshot, so an edit never waits with it (REQ-6049).
//! A result therefore names the revision it is of, and the main loop drops
//! one a change outdated and collects again. `permits` lets one collection
//! run at a time in a workspace, whichever session or process starts it
//! (REQ-0773).

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_execution::{Resuming, Snapshots};
use vlie_lsp_usage_collection::{Collection, IndexWrite, UsageCollected};

impl ServerState {
    /// Whether usage collection has installed its first counts and has no
    /// outstanding result or debounced work. Observe this on the workspace
    /// writer alongside a command snapshot: an initial, running or pending
    /// collection can still change its revision.
    pub fn usage_collection_ready(&self) -> bool {
        self.workspace.usages.collection() == Collection::Idle
            && self.workspace.db.completion_stats().is_some()
    }
}

/// Start a collection on a snapshot of the current revision. Edits schedule
/// a new collection through the debounce or save. An internal change retries
/// on the newer revision.
pub fn collect(state: &mut ServerState) {
    if state.shutting_down
        || state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic
    {
        return;
    }
    state.workspace.usages.begin();
    let reruns = vlie_lsp_scheduling::revisions::Reruns::AFTER_INTERNAL;
    crate::executor::spawn_prepared(state, "usage collection", reruns, |state| {
        let usages = &state.workspace.usages;
        let permits = usages.permits(&state.roots, &vlie_core::user_cache_dir());
        let write = IndexWrite::new(usages, &state.workspace.vfs);
        Resuming(move |snapshots: &mut Snapshots| write.collect(snapshots, &permits))
    });
}

/// Collect fresh open-file usages once the diagnostic debounce settles.
pub fn edits_paused(state: &mut ServerState) {
    if state.workspace.usages.is_pending() {
        collect(state);
    }
}

/// Install a delivered result only when its revision is still wanted. An
/// edit left the next collection to the debounce. No other change starts
/// one, so after such a change the collection runs again here, as its rerun
/// rules run it when the change cancels a snapshot.
pub fn deliver(state: &mut ServerState, collected: UsageCollected) -> bool {
    if !state.workspace.usages.is_running() {
        return false;
    }
    if !state.snapshot_version().has_inputs_of(collected.revision) {
        collect(state);
        return false;
    }
    let installation = state
        .workspace
        .usages
        .prepare_installation(&state.workspace.db, collected);
    if !installation.changed() {
        return true;
    }
    state.internal_change();
    state.before_db_mutation(Update::UsageCounts);
    installation.install(&mut state.workspace.db);
    crate::refresh::request(state, vlie_lsp_delivery::refresh::Cause::UsagesCollected);
    true
}

/// Register the collection's result, the latest collection's alone.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job_if::<std::io::Result<UsageCollected>>(router, |state, result| {
        match result {
            Ok(collected) => deliver(state, collected),
            Err(error) => {
                if state.workspace.usages.is_running() {
                    state.workspace.usages.finished();
                }
                tracing::warn!(%error, "could not lock background usage collection");
                false
            }
        }
    });
}
