// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_salsa::FileId;
use vlie_vfs::{ChangeKind, DiskValidation};
use vlie_lsp_session::disk_sync::{apply, sync_paths};
use vlie_lsp_disk_changes::is_build_file;
use vlie_lsp_session::server::ServerState;
use crate::session_disk_membership::reconcile_now;
use vlie_lsp_session::workspace::files_changed;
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
    assert!(vlie_lsp_watch::is_source(Path::new("/w/App.kt")));
}

pub(crate) fn state_over(root: &Path) -> ServerState {
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots = vec![root.to_path_buf()];
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root,
    );
    state
}

pub(crate) fn sync(state: &mut ServerState, path: &Path, kind: ChangeKind) {
    sync_paths(state, [(path.to_path_buf(), kind)]);
}

pub(crate) fn open(state: &mut ServerState, path: &Path, text: &str) {
    let params = serde_json::from_value(serde_json::json!({
        "textDocument": {
            "uri": vlie_lsp_session::uri::from_path(path),
            "languageId": "java", "version": 1, "text": text,
        }
    }))
    .unwrap();
    state.did_open(params);
}

pub(crate) fn members(state: &ServerState) -> Vec<FileId> {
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
    let mut state = vlie_lsp_tests::state::closed_state();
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
    let mut fresh = vlie_lsp_tests::state::closed_state();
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
