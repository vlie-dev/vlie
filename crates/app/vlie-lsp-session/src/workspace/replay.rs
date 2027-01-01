// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reconcile disk paths changed while the workspace scan was in flight.

use std::path::{Path, PathBuf};

use vlie_salsa::Db as _;
use vlie_vfs::{ChangeKind, FileDurability, RawFileEvent, ValidatedChange};

use crate::guard::Update;
use crate::server::ServerState;

/// Bring source files in line with disk using the same admission and decoding
/// rules as the native watcher (REQ-1085, REQ-1089, REQ-1090).
fn sync_sources(state: &mut ServerState, events: &[RawFileEvent]) {
    let mut validated = state
        .workspace
        .vfs
        .validate_disk_events(events, |_| FileDurability::Medium);
    // The scan may have changed compilation membership between the original
    // event and this reread, even if the VFS already contains the disk text.
    let mut reported: rustc_hash::FxHashSet<_> =
        validated.changes.iter().map(|change| change.file).collect();
    let unread: rustc_hash::FxHashSet<&Path> =
        validated.unread.iter().map(PathBuf::as_path).collect();
    let workspace_files: Option<rustc_hash::FxHashSet<vlie_core::FileId>> = state
        .workspace
        .db
        .workspace()
        .map(|w| w.files(&state.workspace.db).iter().copied().collect());
    let missing_from_db_or_workspace = |state: &ServerState, file: vlie_core::FileId| {
        state.workspace.vfs.ids_of(file).into_iter().any(|id| {
            state.workspace.db.lookup_file(id).is_none()
                || workspace_files
                    .as_ref()
                    .is_some_and(|files| !files.contains(&id))
        })
    };
    let reader = state.workspace.vfs.disk_reader();
    for event in events {
        let Some(file) = state.workspace.vfs.lookup(&event.path) else {
            continue;
        };
        let canonical = state.workspace.vfs.file_path(file);
        if reported.contains(&file)
            || unread.contains(canonical)
            || event.kind == ChangeKind::Deleted
            || !reader.admits_path(canonical)
            || state.workspace.vfs.has_overlay(file)
            || state.workspace.vfs.is_deleted(file)
            || !missing_from_db_or_workspace(state, file)
        {
            continue;
        }
        if let Some(content) = state.workspace.vfs.disk_content(file) {
            reported.insert(file);
            validated.changes.push(ValidatedChange {
                file,
                new_content: content,
                new_hash: state.workspace.vfs.content_hash(file),
                kind: ChangeKind::Created,
                language: state.workspace.vfs.language(file),
                path: vlie_core::logical_path(state.workspace.vfs.file_path(file)),
                durability: FileDurability::Medium,
                undecodable: state.workspace.vfs.undecodable(file),
            });
        }
    }
    crate::disk_sync::record_unread(state, &mut validated);
    let mut changes = validated.changes;
    for change in &mut changes {
        if change.kind != ChangeKind::Deleted && missing_from_db_or_workspace(state, change.file) {
            change.kind = ChangeKind::Created;
        }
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

#[cfg(test)]
pub fn sync_source(state: &mut ServerState, path: &Path, kind: ChangeKind) {
    sync_sources(
        state,
        &[RawFileEvent {
            path: path.to_path_buf(),
            kind,
        }],
    );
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
