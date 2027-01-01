// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bringing the workspace into line with the disk after a change the
//! client's watchers, the server's own watcher, the background scanner or a
//! file operation reports (SPC-0140, SPC-0266).
//!
//! Every change of one report is validated against the VFS, as the change
//! pipeline validates the server's own watcher's, and applied to the
//! database in one batch, so a file is classified by whether the workspace
//! held it before the report, and dependents refresh once. A file the
//! workspace doesn't hold joins it at once, and a report that brings one or
//! takes one away then leaves the membership to a discovery of the
//! folders, which runs off the main loop and is applied when the latest one
//! of the current watch generation ends.
//!
//! The main loop reads only the files a report names. A directory to
//! rescan, as the server's watcher reports each root after an error, is
//! walked and read on a background job, and its result is applied when the
//! latest rescan of the current watch generation ends (REQ-6049).

use std::path::PathBuf;

use vlie_lsp_disk_changes::EventPlan;
use vlie_vfs::{ChangeKind, DiskValidation, FileDurability, RawFileEvent};

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

mod command;
mod membership;
mod rescan;

pub use command::refresh_for_command;
use membership::apply_discovered;
pub use membership::{closed, discovered, reconcile_later};
pub use rescan::rescanned;

/// Bring every source file the changes affect into line with the disk, in
/// one batch: each change names a file or a whole directory, as a file
/// watcher, a file operation or a rename reports it.
///
/// [`vlie_vfs::Vfs::validate_disk_events`] collapses the changes to one per
/// file, so a rename chain reads each path once, skips an open document,
/// which keeps its editor text, and reads only what the workspace's
/// exclusions admit. Members take their new text at once, and arrivals
/// join the workspace at once, as [`vlie_workspace::place_arrivals`] places
/// them, so every result computed next reflects them (REQ-9868); the
/// discovery [`reconcile_later`] starts then places them as a fresh
/// bootstrap does, rejects those it leaves out and brings back what a
/// removal displaced.
///
/// A created directory names a whole tree to walk and read, so it is left
/// to `rescan::later` and the main loop reads none of it (REQ-6049).
pub fn sync_paths(
    state: &mut ServerState,
    changes: impl IntoIterator<Item = (PathBuf, ChangeKind)>,
) {
    let events: Vec<RawFileEvent> = changes
        .into_iter()
        .map(|(path, kind)| RawFileEvent { path, kind })
        .collect();
    let (events, rescans) = match state.workspace.membership.plan_events(events) {
        EventPlan::Immediate { events, rescans } => (events, rescans),
        EventPlan::Stage(events) => {
            rescan::later(state, events);
            return;
        }
    };
    let mut result = Ok(());
    if !events.is_empty() {
        let validated = state
            .workspace
            .vfs
            .validate_disk_events(&events, |_| FileDurability::Medium);
        result = vlie_lsp_disk_changes::operation_result(&validated);
        apply(state, validated);
    }
    if rescans.is_empty() {
        finish_operations(state, result);
    } else {
        rescan::later(state, rescans);
    }
}

fn finish_operations(state: &mut ServerState, result: Result<(), String>) {
    if state.workspace.membership.finish_operations(result) {
        crate::executor::resume_waiting(state);
    }
}

/// Retain the unread paths for a following discovery.
pub(super) fn record_unread(state: &mut ServerState, validated: &mut DiskValidation) {
    vlie_lsp_disk_changes::record_unread(&state.client, &mut state.workspace.layout, validated);
}

/// Apply what a report's validation changed to the database, in one batch.
/// Apply the results of disk validation and retain unread paths.
pub fn apply(state: &mut ServerState, mut validated: DiskValidation) {
    record_unread(state, &mut validated);
    let Some(summary) = apply_changes(state, validated) else {
        return;
    };
    if summary.needs_reconcile() {
        reconcile_later(state, summary.arrived);
    }
    state.refresh_published_sibling_bases();
    crate::delivery::files_changed(state);
}

fn apply_changes(
    state: &mut ServerState,
    validated: DiskValidation,
) -> Option<vlie_workspace::ChangeSummary> {
    if validated.changes.is_empty() {
        return None;
    }
    for change in &validated.changes {
        let path = state.workspace.vfs.file_path(change.file).to_path_buf();
        state.synced_from_disk(&path);
    }
    state.internal_change();
    state.before_db_mutation(Update::Disk);
    let workspace = &mut state.workspace;
    let summary = vlie_lsp_disk_changes::apply_validated(
        &mut workspace.db,
        &mut workspace.vfs,
        &mut workspace.usages,
        validated.changes,
    );
    Some(summary)
}

/// Register membership discovery and rescan results.
pub fn register(router: &mut Router<ServerState>) {
    membership::register(router);
    rescan::register(router);
}
