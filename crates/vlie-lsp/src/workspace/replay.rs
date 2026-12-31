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
    let workspace_files: Option<rustc_hash::FxHashSet<vlie_common::FileId>> = state
        .workspace
        .db
        .workspace()
        .map(|w| w.files(&state.workspace.db).iter().copied().collect());
    let missing_from_db_or_workspace = |state: &ServerState, file: vlie_common::FileId| {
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
                path: vlie_common::logical_path(state.workspace.vfs.file_path(file)),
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
pub(crate) fn sync_source(state: &mut ServerState, path: &Path, kind: ChangeKind) {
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
pub(crate) fn resync_after_indexing(state: &mut ServerState) {
    let mut paths: Vec<PathBuf> = state.workspace.synced_while_indexing.drain().collect();
    paths.sort();
    let events: Vec<_> = paths
        .into_iter()
        .filter(|path| crate::disk_sync::is_source(path))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vlie_vfs::Vfs;

    #[tokio::test]
    async fn review_sync_after_indexing_obeys_disk_admission_for_both_languages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = ServerState::for_test();
        state.workspace.vfs = Vfs::new().with_max_file_size(32);
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        state.workspace.layout = report.layout;
        std::fs::create_dir(root.join(".git")).unwrap();
        let paths = [
            root.join("Big.java"),
            root.join("Big.kt"),
            root.join(".git/Hidden.java"),
            root.join(".git/Hidden.kt"),
        ];
        for path in &paths[..2] {
            std::fs::write(path, " ".repeat(64)).unwrap();
        }
        for path in &paths[2..] {
            std::fs::write(path, "class Hidden {}").unwrap();
        }
        let admitted = [
            (root.join("Admitted.java"), "class Admitted {}"),
            (root.join("AdmittedKt.kt"), "class AdmittedKt"),
        ];
        for (path, text) in &admitted {
            std::fs::write(path, text).unwrap();
        }
        state
            .workspace
            .synced_while_indexing
            .extend(paths.iter().cloned());
        state
            .workspace
            .synced_while_indexing
            .extend(admitted.iter().map(|(path, _)| path.clone()));
        resync_after_indexing(&mut state);
        for path in &paths {
            assert!(
                state.workspace.vfs.lookup(path).is_none(),
                "oversized or excluded file {path:?} was interned"
            );
        }
        for (path, text) in &admitted {
            let file = state.workspace.vfs.lookup(path).unwrap();
            let source = state.workspace.db.lookup_file(file).unwrap();
            assert_eq!(source.content(&state.workspace.db).as_ref(), *text);
        }
    }

    #[tokio::test]
    async fn resync_after_indexing_preserves_another_connections_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.kt");
        std::fs::write(&path, "class A").unwrap();
        let mut state = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            dir.path(),
        );
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let editor: Arc<str> = Arc::from("class A { val editor = 1 }");
        state.workspace.vfs.set_overlay(file, editor.clone());
        state.set_text(file, &editor, salsa::Durability::LOW);
        assert!(state.open.is_empty());
        std::fs::remove_file(&path).unwrap();
        sync_source(&mut state, &path, ChangeKind::Deleted);
        let source = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(source.content(&state.workspace.db), &editor);
    }

    /// REQ-8796: a duplicate Modified event for an unchanged closed file
    /// writes nothing across its views, advances no `internal_changes`,
    /// records no snapshot-guard breach at 17 snapshots, and leaves a queued
    /// request's snapshot intact so it completes without cancellation.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_duplicate_modified_event_neither_breaches_nor_cancels_a_queued_request() {
        use salsa::Setter;
        use vlie_salsa::Db;

        let workspace = tempfile::tempdir().unwrap();
        let path = workspace.path().join("A.java");
        std::fs::write(&path, "class A {}\n").unwrap();

        let mut state = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            workspace.path(),
        );
        let primary = state.workspace.vfs.lookup(&path).unwrap();
        let view = state.workspace.vfs.add_view(primary);
        vlie_salsa::apply_vfs_changes(
            &mut state.workspace.db,
            &[vlie_salsa::VfsChange::create(
                view,
                Arc::from("class A {}\n"),
                vlie_common::Language::Java,
                path.to_string_lossy().as_ref().into(),
                salsa::Durability::MEDIUM,
            )],
        );
        let input = state.workspace.db.workspace().unwrap();
        let mut files = input.files(&state.workspace.db).to_vec();
        files.push(view);
        input.set_files(&mut state.workspace.db).to(files.into());

        let (runtime, release) = crate::executor::tests::occupied();
        let held: Vec<_> = (0..crate::guard::MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        let queued = crate::executor::start_on(
            &runtime,
            state.snapshot(),
            move |db: &vlie_salsa::VlieDatabase| {
                db.lookup_file(primary).unwrap().content(db).to_string()
            },
            &mut state.workspace.snapshots,
            crate::executor::Lease::default(),
        );
        assert_eq!(state.workspace.db.outstanding_snapshots(), 17);

        let internal_before = state.workspace.internal_changes;
        sync_source(&mut state, &path, ChangeKind::Modified);

        assert_eq!(
            state.workspace.internal_changes, internal_before,
            "an unchanged closed file must not advance internal_changes"
        );
        let _ = release.send(());
        let outcome = queued.await;
        assert!(
            matches!(outcome, crate::executor::Run::Done(ref text) if text == "class A {}\n"),
            "a duplicate Modified event must not shed or cancel a queued request"
        );
        let next = state.workspace.snapshots.breach(std::time::Instant::now());
        assert_eq!(
            next.breaches_in_window, 1,
            "a duplicate Modified event must not trip the snapshot guard"
        );
        drop(held);
        drop(runtime);
    }
}
