// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::workspace::resync_after_indexing;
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
    state.workspace.synced_while_indexing.insert(path.clone());
    resync_after_indexing(&mut state);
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
            vlie_core::Language::Java,
            path.to_string_lossy().as_ref().into(),
            salsa::Durability::MEDIUM,
        )],
    );
    let input = state.workspace.db.workspace().unwrap();
    let mut files = input.files(&state.workspace.db).to_vec();
    files.push(view);
    input.set_files(&mut state.workspace.db).to(files.into());

    let (runtime, release) = vlie_lsp_tests::scheduling::occupied();
    let held: Vec<_> = (0..vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let queued = vlie_lsp_session::executor::start_on(
        &runtime,
        state.snapshot(),
        move |db: &vlie_salsa::VlieDatabase| {
            db.lookup_file(primary).unwrap().content(db).to_string()
        },
        &mut state.workspace.snapshots,
        vlie_lsp_session::executor::Lease::default(),
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 17);

    let internal_before = state.workspace.internal_changes;
    state.workspace.synced_while_indexing.insert(path.clone());
    resync_after_indexing(&mut state);

    assert_eq!(
        state.workspace.internal_changes, internal_before,
        "an unchanged closed file must not advance internal_changes"
    );
    let _ = release.send(());
    let outcome = queued.await;
    assert!(
        matches!(outcome, vlie_lsp_scheduling::execution::Run::Done(ref text) if text == "class A {}\n"),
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
