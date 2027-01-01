// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::session_disk_changes::{open, state_over, sync};
use std::path::Path;
use vlie_lsp_disk_changes::rescan::Rescanned;
use vlie_lsp_session::disk_sync::{rescanned, sync_paths};
use vlie_lsp_session::server::ServerState;
use vlie_vfs::ChangeKind;
use vlie_vfs::RawFileEvent;

fn text_of(state: &ServerState, path: &Path) -> String {
    let file = state.workspace.vfs.lookup(path).unwrap();
    let sf = state.workspace.db.lookup_file(file).unwrap();
    sf.content(&state.workspace.db).to_string()
}

/// REQ-6049, REQ-8255, REQ-1085: a root the watcher reports for a
/// rescan is read off the main loop, which takes nothing in when the
/// report arrives; an edit the editor sends while the rescan is stalled
/// goes through, and the rescan's result then updates the other files
/// and leaves the edited one with its editor text. A rescan of an
/// earlier watch generation is dropped.
#[tokio::test]
async fn an_edit_proceeds_while_a_rescan_is_read_off_the_main_loop() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (a, b) = (root.join("A.java"), root.join("B.java"));
    std::fs::write(&a, "class A {}").unwrap();
    std::fs::write(&b, "class B {}").unwrap();
    let mut state = state_over(&root);
    open(&mut state, &a, "class A {}");
    std::fs::write(&a, "class A { int disk; }").unwrap();
    std::fs::write(&b, "class B { int disk; }").unwrap();

    let before = state.workspace.internal_changes;
    sync(&mut state, &root, ChangeKind::Created);
    assert_eq!(
        state.workspace.internal_changes, before,
        "the loop read the tree"
    );
    assert_eq!(text_of(&state, &b), "class B {}");
    assert_eq!(state.workspace.membership.pending_rescan_events().len(), 1);
    assert_eq!(
        state.workspace.membership.pending_rescan_events()[0].path,
        root
    );

    // The job has read the disk, and its result is still on its way.
    let events = [RawFileEvent {
        path: root.clone(),
        kind: ChangeKind::Created,
    }];
    let stale = state.workspace.vfs.prepare_disk_stage(&events).read();
    let stage = state.workspace.vfs.prepare_disk_stage(&events).read();
    let params = serde_json::from_value(serde_json::json!({
        "textDocument": { "uri": vlie_lsp_session::uri::from_path(&a), "version": 2 },
        "contentChanges": [{ "text": "class A { int editor; }" }],
    }))
    .unwrap();
    state.did_change(params);
    assert_eq!(text_of(&state, &a), "class A { int editor; }");

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    assert_eq!(text_of(&state, &b), "class B { int disk; }");
    assert_eq!(text_of(&state, &a), "class A { int editor; }");
    assert!(
        state
            .workspace
            .membership
            .pending_rescan_events()
            .is_empty()
    );

    std::fs::write(&b, "class B { int later; }").unwrap();
    state.workspace.watch.invalidate();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stale),
        },
    );
    assert_eq!(text_of(&state, &b), "class B { int disk; }");
}

/// The deletion half of a directory move cannot reach the database
/// until the new directory's source reads are ready too.
#[tokio::test]
async fn a_directory_file_operation_applies_both_halves_together() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let old = root.join("old");
    let new = root.join("new");
    std::fs::create_dir(&old).unwrap();
    let files = [("A.java", "class A {}"), ("B.kt", "class B")];
    for (name, text) in files {
        std::fs::write(old.join(name), text).unwrap();
    }
    let mut state = state_over(&root);
    std::fs::rename(&old, &new).unwrap();
    state.workspace.membership.begin_file_operations();
    sync_paths(
        &mut state,
        [
            (old.clone(), ChangeKind::Deleted),
            (new.clone(), ChangeKind::Created),
        ],
    );
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    for (name, text) in files {
        assert_eq!(text_of(&state, &old.join(name)), text);
        assert!(state.workspace.vfs.lookup(&new.join(name)).is_none());
    }

    // A later report of the source deletion cannot split the batch.
    sync(&mut state, &old, ChangeKind::Deleted);
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_some()
    );
    let events = state.workspace.membership.pending_rescan_events();
    let stage = state.workspace.vfs.prepare_disk_stage(events).read();
    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    wait.ready().await.unwrap();
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
    for (name, text) in files {
        let removed = state.workspace.vfs.lookup(&old.join(name)).unwrap();
        assert!(state.workspace.db.lookup_file(removed).is_none());
        assert_eq!(text_of(&state, &new.join(name)), text);
    }
}

#[tokio::test]
async fn a_failed_rescan_releases_only_requests_of_its_generation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut state = state_over(&root);
    state.workspace.watch.invalidate();
    state.workspace.membership.begin_file_operations();
    sync(&mut state, &root, ChangeKind::Created);
    let wait = state
        .workspace
        .membership
        .wait_for_file_operations()
        .unwrap();
    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation: generation - 1,
            stage: Err("obsolete read".into()),
        },
    );
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_some()
    );
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Err("failed read".into()),
        },
    );
    assert!(wait.ready().await.is_err());
    assert!(
        state
            .workspace
            .membership
            .wait_for_file_operations()
            .is_none()
    );
    assert!(
        state
            .workspace
            .membership
            .pending_rescan_events()
            .is_empty()
    );
}

/// A file a report settles on the main loop while a rescan is in flight
/// keeps what that report read, whatever the rescan read before it.
#[tokio::test]
async fn a_rescan_leaves_what_a_later_report_settled() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let a = root.join("A.java");
    std::fs::write(&a, "class A {}").unwrap();
    let mut state = state_over(&root);

    std::fs::write(&a, "class A { int staged; }").unwrap();
    sync(&mut state, &root, ChangeKind::Created);
    let events = [RawFileEvent {
        path: root.clone(),
        kind: ChangeKind::Created,
    }];
    let stage = state.workspace.vfs.prepare_disk_stage(&events).read();
    std::fs::write(&a, "class A { int later; }").unwrap();
    sync(&mut state, &a, ChangeKind::Modified);
    assert_eq!(text_of(&state, &a), "class A { int later; }");

    let generation = state.workspace.watch.generation();
    rescanned(
        &mut state,
        Rescanned {
            generation,
            stage: Ok(stage),
        },
    );
    assert_eq!(text_of(&state, &a), "class A { int later; }");
}
