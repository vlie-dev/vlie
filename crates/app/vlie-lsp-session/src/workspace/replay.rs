// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reconcile disk paths changed while the workspace scan was in flight.

use std::path::PathBuf;

use vlie_vfs::{ChangeKind, RawFileEvent};

use crate::guard::Update;
use crate::server::ServerState;

/// Bring source files in line with disk using the same admission and decoding
/// rules as the native watcher (REQ-1085, REQ-1089, REQ-1090).
pub fn sync_sources(state: &mut ServerState, events: &[RawFileEvent]) {
    let mut validated = vlie_lsp_disk_changes::replay::validate_replay(
        &state.workspace.db,
        &mut state.workspace.vfs,
        events,
    );
    crate::disk_sync::record_unread(state, &mut validated);
    let changes = validated.changes;
    for change in &changes {
        let path = state.workspace.vfs.file_path(change.file).to_path_buf();
        state.synced_from_disk(&path);
    }
    let summary = if changes.iter().any(|change| {
        change.kind == ChangeKind::Created && state.workspace.db.lookup_file(change.file).is_none()
    }) {
        state.internal_change();
        state.before_db_mutation(Update::Disk);
        vlie_workspace::apply_validated_changes(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &state.workspace.layout,
            changes,
        )
    } else {
        let pending = vlie_workspace::PendingChanges::prepare(
            &state.workspace.db,
            &state.workspace.vfs,
            changes,
        );
        if !pending.writes(&state.workspace.db) {
            return;
        }
        state.internal_change();
        state.before_db_mutation(Update::Disk);
        pending.apply(
            &mut state.workspace.db,
            &state.workspace.vfs,
            &state.workspace.layout,
        )
    };
    state
        .workspace
        .usages
        .retire(&state.workspace.db, &state.workspace.vfs, &summary);
    for file in summary.added {
        state.workspace.usages.track(&state.workspace.vfs, file);
    }
    state.refresh_published_sibling_bases();
    crate::delivery::files_changed(state);
}

/// Read every source a close or a disk change brought up to date while
/// indexing read the workspace from the disk again, unless the editor holds
/// it open, because installing the scan put back the read it made before:
/// a file saved and closed gets its saved text, and one deleted leaves the
/// workspace again (REQ-8799, REQ-8800).
pub fn resync_after_indexing(state: &mut ServerState) {
    let mut paths: Vec<PathBuf> = state.workspace.synced_while_indexing.drain().collect();
    paths.sort();
    let events: Vec<_> = paths
        .into_iter()
        .filter(|path| vlie_lsp_watch::is_source(path))
        .map(|path| {
            // A path whose existence can't be read is left as the scan read it,
            // because a failed read never deletes a live file (REQ-8799).
            let kind = match path.try_exists() {
                Ok(false) => ChangeKind::Deleted,
                Ok(true) | Err(_) => ChangeKind::Modified,
            };
            RawFileEvent { path, kind }
        })
        .collect();
    sync_sources(state, &events);
}
