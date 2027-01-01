// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reconcile workspace membership against an off-writer discovery.

use std::path::PathBuf;
use vlie_lsp_disk_changes::membership::{Discovered, DiscoveredOutcome};

use vlie_salsa::{Db as _, FileId};
use vlie_workspace::Discovery;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

/// Whether the workspace lists `file`, as bootstrap or a reconciliation
/// placed it, unlike a file only an editor opened.
fn is_member(state: &ServerState, file: FileId) -> bool {
    state
        .workspace
        .db
        .workspace()
        .is_some_and(|w| w.files(&state.workspace.db).contains(&file))
}

/// Leave `file`, which an editor just closed, to a discovery of the folders
/// when the workspace doesn't list it, such as a new file saved while open,
/// or when it waits for one, such as an arrival discovery left out while it
/// was open, or a member an earlier byte-identical copy displaced while it
/// was open.
pub fn closed(state: &mut ServerState, file: FileId) {
    if !is_member(state, file) || state.workspace.membership.waits_for(file) {
        reconcile_later(state, vec![file]);
    }
}

/// Wait for a discovery of the folders to place or reject `arrived` and to
/// retire or bring back what a removal displaced, starting it off the main
/// loop. Each call starts a discovery that supersedes the one running,
/// which saw the disk before this change, and the arrivals wait across
/// discoveries until one is applied.
pub fn reconcile_later(state: &mut ServerState, arrived: Vec<FileId>) {
    if state.roots.is_empty() {
        return;
    }
    state.workspace.membership.begin_discovery(arrived);
    let roots = state.roots.clone();
    let reader = state.workspace.vfs.disk_reader();
    let generation = state.workspace.watch.generation();
    crate::executor::spawn_disk_job(
        state,
        "membership",
        move || {
            Some(Discovered {
                generation,
                discovery: Discovery::of(&roots, &reader),
            })
        },
        |_| None,
    );
}

/// Apply an admitted discovery and maintain the session's mutation accounting.
pub(super) fn apply_discovered(
    state: &mut ServerState,
    discovered: Discovered,
) -> DiscoveredOutcome {
    let generation = state.workspace.watch.generation();
    if discovered.generation == generation {
        state.guard_snapshots(Update::Disk, std::time::Instant::now());
    }
    let workspace = &mut state.workspace;
    let Some(reconciled) = vlie_lsp_disk_changes::membership::reconcile(
        &mut workspace.membership,
        &mut workspace.db,
        &mut workspace.vfs,
        generation,
        discovered,
    ) else {
        return DiscoveredOutcome {
            unread: Vec::new(),
            changed: false,
            notify_files_changed: false,
        };
    };
    if reconciled.changed() {
        state.internal_change();
        state.record_db_mutation(Update::Disk);
    }
    let workspace = &mut state.workspace;
    reconciled.finish(
        &mut workspace.membership,
        &workspace.db,
        &workspace.vfs,
        &mut workspace.layout,
        &mut workspace.usages,
    )
}

/// Apply the latest discovery and refresh published bases and client
/// diagnostics when membership, ordering, or metadata changed (REQ-9857,
/// REQ-9927).
pub fn discovered(state: &mut ServerState, input: Discovered) -> Vec<PathBuf> {
    let outcome = apply_discovered(state, input);
    if outcome.changed {
        state.refresh_published_sibling_bases();
    }
    if outcome.notify_files_changed {
        crate::delivery::files_changed(state);
    }
    outcome.unread
}

/// Register the results of membership discoveries.
pub(super) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Option<Discovered>>(router, |state, result| {
        if let Some(result) = result {
            let unread = discovered(state, result);
            state.workspace.layout.record_unread(unread);
        } else {
            state.workspace.membership.cancel_discovery();
        }
        crate::executor::resume_waiting(state);
    });
}
