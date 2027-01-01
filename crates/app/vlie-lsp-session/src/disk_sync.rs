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

use std::path::{Path, PathBuf};

use vlie_salsa::FileId;
use vlie_vfs::{ChangeKind, DiskValidation, FileDurability, RawFileEvent};

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

mod command;
mod membership;
mod rescan;

pub use command::refresh_for_command;
use membership::apply_discovered;
pub use membership::{Discovered, closed, discovered, reconcile_later};
pub use rescan::{OperationWait, Rescanned, rescanned};

/// What waits for work off the main loop: the files a discovery of the
/// folders places or rejects, and the directories a rescan reads.
#[derive(Default)]
pub struct Membership {
    /// The files that arrived on disk, or an editor closed, outside the
    /// workspace, and the members a discovery no longer selects that an
    /// editor holds.
    arrived: Vec<FileId>,
    /// Whether the latest membership discovery has yet to deliver.
    discovery_pending: bool,
    /// The directories a rescan reads off the main loop.
    rescans: rescan::Rescans,
}

impl Membership {
    /// Disk events still waiting for the latest rescan.
    pub fn pending_rescan_events(&self) -> &[RawFileEvent] {
        self.rescans.events()
    }

    /// Forget everything that waits, as a reload does with the database it
    /// was of.
    pub fn forget(&mut self) {
        self.arrived.clear();
        self.discovery_pending = false;
        self.rescans.forget();
    }

    /// Whether a discovery or file-operation stage must settle before a
    /// finite or shutdown turn takes its snapshot.
    pub fn discovery_pending(&self) -> bool {
        self.discovery_pending || self.rescans.required()
    }

    pub fn begin_file_operations(&mut self) {
        self.rescans.require_operations();
    }

    pub fn wait_for_file_operations(&self) -> Option<OperationWait> {
        self.rescans.wait_for_operations()
    }

    /// Whether `file` waits for a discovery to place or reject it.
    pub fn waits_for(&self, file: FileId) -> bool {
        self.arrived.contains(&file)
    }
}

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
    let is_directory =
        |event: &RawFileEvent| event.kind == ChangeKind::Created && event.path.is_dir();
    // A file-operation notification is one transaction. If a directory
    // needs a walk, keep its deletions and creations together, including
    // subsequent reports received before the stage lands.
    if state.workspace.membership.rescans.required()
        && (state.workspace.membership.rescans.in_flight() || events.iter().any(is_directory))
    {
        rescan::later(state, events);
        return;
    }
    let (rescans, events): (Vec<_>, Vec<_>) = events.into_iter().partition(is_directory);
    let mut result = Ok(());
    if !events.is_empty() {
        state
            .workspace
            .membership
            .rescans
            .settle(events.iter().map(|event| event.path.as_path()));
        let validated = state
            .workspace
            .vfs
            .validate_disk_events(&events, |_| FileDurability::Medium);
        result = operation_result(&validated);
        apply(state, validated);
    }
    if rescans.is_empty() {
        finish_operations(state, result);
    } else {
        rescan::later(state, rescans);
    }
}

/// A failed source read cannot establish a complete result for a request
/// waiting on the file operation.
fn operation_result(validated: &DiskValidation) -> Result<(), String> {
    if let Some(path) = validated.unread.first() {
        Err(format!(
            "could not read {}; retry after workspace discovery",
            path.display()
        ))
    } else {
        Ok(())
    }
}

fn finish_operations(state: &mut ServerState, result: Result<(), String>) {
    if state.workspace.membership.rescans.finish_operations(result) {
        crate::executor::resume_waiting(state);
    }
}

/// Record paths to retry when a disk validation could not read them.
pub(super) fn record_unread(state: &mut ServerState, validated: &mut DiskValidation) {
    if let Some(first) = validated.unread.first() {
        crate::window::log_error(
            &state.client,
            format!(
                "could not read {} changed paths (first: {}); \
                 workspace discovery will retry unread paths",
                validated.unread.len(),
                first.display()
            ),
        );
        state
            .workspace
            .layout
            .record_unread(std::mem::take(&mut validated.unread));
    }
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
    let summary = vlie_workspace::apply_disk_changes(
        &mut state.workspace.db,
        &state.workspace.vfs,
        validated.changes,
    );
    if summary.needs_reconcile() {
        for file in vlie_workspace::place_arrivals(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &summary.arrived,
        ) {
            state.workspace.usages.track(&state.workspace.vfs, file);
        }
    }
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    Some(summary)
}

/// Register membership discovery and rescan results.
pub fn register(router: &mut Router<ServerState>) {
    membership::register(router);
    rescan::register(router);
}

/// Whether `path` names a Gradle, Maven, or Bazel build input file.
pub fn is_build_file(path: &Path) -> bool {
    vlie_sync_dispatch::is_build_input(path)
}
