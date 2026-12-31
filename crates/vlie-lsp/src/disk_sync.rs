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

pub(crate) use command::refresh_for_command;
#[cfg(test)]
pub(crate) use membership::reconcile_now;
use membership::{Discovered, apply_discovered};
pub(crate) use membership::{closed, reconcile_later};
pub(crate) use rescan::OperationWait;

/// What waits for work off the main loop: the files a discovery of the
/// folders places or rejects, and the directories a rescan reads.
#[derive(Default)]
pub(crate) struct Membership {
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
    /// Forget everything that waits, as a reload does with the database it
    /// was of.
    pub(crate) fn forget(&mut self) {
        self.arrived.clear();
        self.discovery_pending = false;
        self.rescans.forget();
    }

    /// Whether a discovery or file-operation stage must settle before a
    /// finite or shutdown turn takes its snapshot.
    pub(crate) fn discovery_pending(&self) -> bool {
        self.discovery_pending || self.rescans.required()
    }

    pub(crate) fn begin_file_operations(&mut self) {
        self.rescans.require_operations();
    }

    pub(crate) fn wait_for_file_operations(&self) -> Option<OperationWait> {
        self.rescans.wait_for_operations()
    }

    /// Whether `file` waits for a discovery to place or reject it.
    pub(crate) fn waits_for(&self, file: FileId) -> bool {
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
/// to [`rescan::later`] and the main loop reads none of it (REQ-6049).
pub(crate) fn sync_paths(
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
fn apply(state: &mut ServerState, mut validated: DiskValidation) {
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
pub(crate) fn register(router: &mut Router<ServerState>) {
    membership::register(router);
    rescan::register(router);
}

/// Whether `path` names a Java or Kotlin source file.
pub(crate) fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("java" | "kt" | "kts")
    )
}

/// Whether `path` names a Gradle, Maven, or Bazel build input file.
pub(crate) fn is_build_file(path: &Path) -> bool {
    vlie_project::is_build_input(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::files_changed;
    use vlie_salsa::Db as _;

    #[test]
    fn build_files_and_sources_are_told_apart() {
        assert!(is_build_file(Path::new("/w/app/build.gradle.kts")));
        assert!(is_build_file(Path::new("/w/pom.xml")));
        assert!(is_build_file(Path::new("/w/MODULE.bazel")));
        assert!(is_build_file(Path::new("/w/WORKSPACE.bazel")));
        assert!(is_build_file(Path::new("/w/WORKSPACE")));
        assert!(is_build_file(Path::new("/w/app/BUILD.bazel")));
        assert!(is_build_file(Path::new("/w/app/BUILD")));
        assert!(is_build_file(Path::new("/w/tools/defs.bzl")));
        assert!(!is_build_file(Path::new("/w/App.java")));
        // Gradle makes this directory at every build (REQ-9824).
        assert!(!is_build_file(Path::new("/w/.gradle")));
        assert!(is_build_file(Path::new("/w/app/other.gradle")));
        assert!(is_source(Path::new("/w/App.kt")));
    }

    pub(super) fn state_over(root: &Path) -> ServerState {
        let mut state = ServerState::for_test();
        state.roots = vec![root.to_path_buf()];
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        state
    }

    pub(super) fn sync(state: &mut ServerState, path: &Path, kind: ChangeKind) {
        sync_paths(state, [(path.to_path_buf(), kind)]);
    }

    pub(super) fn open(state: &mut ServerState, path: &Path, text: &str) {
        let params = serde_json::from_value(serde_json::json!({
            "textDocument": {
                "uri": crate::uri::from_path(path),
                "languageId": "java", "version": 1, "text": text,
            }
        }))
        .unwrap();
        state.did_open(params);
    }

    pub(super) fn members(state: &ServerState) -> Vec<FileId> {
        state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .to_vec()
    }

    #[test]
    fn unread_disk_events_are_retained_for_discovery() {
        let mut state = ServerState::for_test();
        let unread = PathBuf::from("src/A.kt");
        apply(
            &mut state,
            DiskValidation {
                unread: vec![unread.clone()],
                ..DiskValidation::default()
            },
        );
        assert!(
            state
                .workspace
                .layout
                .unread_paths()
                .any(|path| path == unread.as_path())
        );
    }

    /// REQ-8259, REQ-8266: a rename chain, `B` to `C` then `A` to `B`, as
    /// `workspace/didRenameFiles` reports it, reads each path once, leaves
    /// `B` with `A`'s text and `C` with `B`'s, and keeps both members, as a
    /// fresh bootstrap of the moved files gives them.
    #[tokio::test]
    async fn a_rename_chain_reaches_both_destinations() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (a, b, c) = (
            root.join("A.java"),
            root.join("B.java"),
            root.join("C.java"),
        );
        std::fs::write(&a, "class A {}").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        let mut state = state_over(&root);

        std::fs::rename(&b, &c).unwrap();
        std::fs::rename(&a, &b).unwrap();
        sync_paths(
            &mut state,
            [
                (b.clone(), ChangeKind::Deleted),
                (c.clone(), ChangeKind::Created),
                (a.clone(), ChangeKind::Deleted),
                (b.clone(), ChangeKind::Created),
            ],
        );
        reconcile_now(&mut state);

        for (path, text) in [(&b, "class A {}"), (&c, "class B {}")] {
            let file = state.workspace.vfs.lookup(path).unwrap();
            let sf = state.workspace.db.lookup_file(file).unwrap();
            assert_eq!(
                sf.content(&state.workspace.db).as_ref(),
                text,
                "{}",
                path.display()
            );
            assert!(members(&state).contains(&file));
        }
        assert!(
            state.workspace.vfs.lookup(&a).is_none_or(|f| state
                .workspace
                .db
                .lookup_file(f)
                .is_none())
        );
        let mut fresh = ServerState::for_test();
        vlie_workspace::bootstrap_workspace(
            &mut fresh.workspace.db,
            &mut fresh.workspace.vfs,
            &root,
        );
        assert_eq!(members(&state).len(), members(&fresh).len());
    }

    /// REQ-1094, REQ-8271: an mtime-only touch whose decoded content hash and
    /// undecodable record are unchanged does not mutate Salsa or trigger
    /// refreshes; a real content edit, undecodable byte change, deletion, or
    /// recreation does, and a duplicate deletion is ignored.
    #[tokio::test]
    async fn syncing_skips_unchanged_content_and_repeated_deletes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("A.java");
        std::fs::write(&path, "class A {}").unwrap();

        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        assert!(!state.refresh.is_pending());
        let before_changes = state.workspace.internal_changes;

        // Mtime-only touch with identical content must not churn Salsa or refresh.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))
            .unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        assert_eq!(state.workspace.internal_changes, before_changes);
        assert!(!state.refresh.is_pending());

        // Real content change updates Salsa and schedules a refresh.
        std::fs::write(&path, "class A { int x; }").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        assert_eq!(state.workspace.internal_changes, before_changes + 1);
        assert!(state.refresh.is_pending());
        assert_eq!(
            state
                .workspace
                .db
                .lookup_file(file)
                .unwrap()
                .content(&state.workspace.db)
                .as_ref(),
            "class A { int x; }"
        );

        // Changing one invalid UTF-8 byte to another keeps the same decoded
        // text (`U+FFFD`) but changes the undecodable record, so it must update Salsa.
        std::fs::write(&path, b"class A { // \xFF\n}").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        let after_first_bad = state.workspace.internal_changes;
        std::fs::write(&path, b"class A { // \xFE\n}").unwrap();
        sync(&mut state, &path, ChangeKind::Modified);
        assert_eq!(state.workspace.internal_changes, after_first_bad + 1);

        // Deletion removes the file once; a second Deleted event is a no-op.
        std::fs::remove_file(&path).unwrap();
        sync(&mut state, &path, ChangeKind::Deleted);
        let after_delete = state.workspace.internal_changes;
        assert!(state.workspace.db.lookup_file(file).is_none());
        sync(&mut state, &path, ChangeKind::Deleted);
        assert_eq!(state.workspace.internal_changes, after_delete);

        // Recreating the file revives it in Salsa with the same stable FileId.
        std::fs::write(&path, "class A { int x; }").unwrap();
        sync(&mut state, &path, ChangeKind::Created);
        assert_eq!(state.workspace.internal_changes, after_delete + 1);
        reconcile_now(&mut state);
        assert!(state.workspace.db.lookup_file(file).is_some());
        assert!(members(&state).contains(&file));
    }

    /// REQ-8265: a client report that deletes and recreates an indexed file
    /// modifies it in one batch, and a report that holds several changes
    /// applies them as one internal change.
    #[tokio::test]
    async fn one_report_is_one_batch_classified_by_what_the_workspace_held() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let a = root.join("A.java");
        let b = root.join("B.java");
        std::fs::write(&a, "class A {}").unwrap();
        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&a).unwrap();
        let before = state.workspace.internal_changes;

        std::fs::write(&a, "class A { int x; }").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        files_changed(
            &mut state,
            [
                (a.clone(), ChangeKind::Deleted),
                (a, ChangeKind::Created),
                (b.clone(), ChangeKind::Created),
            ],
        );
        assert_eq!(state.workspace.internal_changes, before + 1);
        let sf = state.workspace.db.lookup_file(file).unwrap();
        assert_eq!(
            sf.content(&state.workspace.db).as_ref(),
            "class A { int x; }"
        );
        reconcile_now(&mut state);
        let b_file = state.workspace.vfs.lookup(&b).unwrap();
        assert!(state.workspace.db.lookup_file(b_file).is_some());
        let listed = state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .to_vec();
        assert!(listed.contains(&file) && listed.contains(&b_file));
    }
}
