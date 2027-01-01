// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reconcile workspace membership against an off-writer discovery.

use std::path::PathBuf;

use vlie_salsa::{Db as _, FileId};
use vlie_workspace::Discovery;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

/// A discovery of the folders, made off the main loop under watch
/// generation `generation`.
pub struct Discovered {
    pub generation: u64,
    pub discovery: Discovery,
}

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
    state.workspace.membership.arrived.extend(arrived);
    state.workspace.membership.discovery_pending = true;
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

/// Outcome of applying an off-writer membership discovery to the database.
pub(super) struct DiscoveredOutcome {
    pub(super) unread: Vec<PathBuf>,
    pub(super) changed: bool,
    pub(super) notify_files_changed: bool,
}

/// Apply the latest discovery, unless a reload replaced the database since
/// it began: place each selected file the workspace lacks, retire each
/// member it no longer selects, reject each waiting file it leaves out, and
/// list the members in bootstrap's order (SPC-0150). Leaves sibling-base
/// refresh and diagnostic invalidation notification to the caller so batch
/// commands can perform each once.
pub(super) fn apply_discovered(
    state: &mut ServerState,
    Discovered {
        generation,
        discovery,
    }: Discovered,
) -> DiscoveredOutcome {
    if generation != state.workspace.watch.generation() {
        return DiscoveredOutcome {
            unread: Vec::new(),
            changed: false,
            notify_files_changed: false,
        };
    }
    state.workspace.membership.discovery_pending = false;
    let arrived = std::mem::take(&mut state.workspace.membership.arrived);
    let copy_keepers_before = state
        .workspace
        .db
        .workspace()
        .map(|w| w.copy_keepers(&state.workspace.db).clone());
    // Release queued snapshots past the limit before a possible Salsa write so
    // `reconcile_membership` cannot stall on unclaimed snapshots.
    state.guard_snapshots(Update::Disk, std::time::Instant::now());
    let mut summary = vlie_workspace::reconcile_membership(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &discovery,
        &arrived,
    );
    let copy_keepers_changed =
        state.workspace.db.workspace().is_some_and(|w| {
            copy_keepers_before.as_ref() != Some(w.copy_keepers(&state.workspace.db))
        });
    let notify_files_changed = summary.changed_membership() || !summary.rejected.is_empty();
    let changed = notify_files_changed || copy_keepers_changed;
    if changed {
        state.internal_change();
        state.record_db_mutation(Update::Disk);
    }
    state.workspace.layout = discovery.into_layout();
    state.workspace.membership.arrived = std::mem::take(&mut summary.arrived);
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    for &file in &summary.added {
        state.workspace.usages.track(&state.workspace.vfs, file);
    }
    DiscoveredOutcome {
        unread: summary.unread,
        changed,
        notify_files_changed,
    }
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
            state.workspace.membership.discovery_pending = false;
        }
        crate::executor::resume_waiting(state);
    });
}
