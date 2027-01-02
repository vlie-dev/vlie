// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use gen_lsp_types::DidOpenTextDocumentParams;
use serde_json::json;
use vlie_lsp_session::uri;
use vlie_lsp_session::workspace::{resync_after_indexing, sync_sources};
use vlie_salsa::Db as _;
use vlie_vfs::{ChangeKind, RawFileEvent, Vfs};

#[tokio::test]
async fn review_sync_after_indexing_obeys_disk_admission_for_both_languages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut state = crate::support::state::closed_state();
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
    let mut state = crate::support::state::closed_state();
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
    state.workspace.synced_while_indexing.insert(path);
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

    let mut state = crate::support::state::closed_state();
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

    let (runtime, release) = vlie_test_mocks::scheduling::occupied();
    let held: Vec<_> = (0..vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let queued = vlie_lsp_execution::start_on(
        &runtime,
        state.snapshot(),
        move |db: &vlie_salsa::VlieDatabase| {
            db.lookup_file(primary).unwrap().content(db).to_string()
        },
        &mut state.workspace.snapshots,
        vlie_lsp_execution::Lease::default(),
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
        matches!(
            outcome,
            vlie_lsp_scheduling::execution::Run::Done(ref text) if text == "class A {}\n"
        ),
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

#[tokio::test]
async fn resync_after_indexing_reconciles_created_modified_and_deleted_files_across_languages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mod_java = root.join("Mod.java");
    let mod_kt = root.join("ModKt.kt");
    let gone_java = root.join("Gone.java");
    let gone_kt = root.join("GoneKt.kt");
    let untouched = root.join("Untouched.java");
    for (path, text) in [
        (&mod_java, "class Mod {}\n"),
        (&mod_kt, "class ModKt\n"),
        (&gone_java, "class Gone {}\n"),
        (&gone_kt, "class GoneKt\n"),
        (&untouched, "class Untouched {}\n"),
    ] {
        std::fs::write(path, text).unwrap();
    }

    let mut state = crate::support::state::closed_state();
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.workspace.layout = report.layout;
    let store = vlie_item_tree::persist::open_workspace_store(
        &root,
        &vlie_ide_workspace_indexes::workspace_indexes(),
    )
    .unwrap();
    state
        .workspace
        .usages
        .add_store(&root, store.clone(), report.files_indexed);

    // Mutate disk as if changes landed while `scanning_sources` was active.
    state.workspace.scanning_sources = true;
    std::fs::write(&mod_java, "class Mod { int updated = 1; }\n").unwrap();
    std::fs::write(&mod_kt, "class ModKt { val updated = 2 }\n").unwrap();
    std::fs::remove_file(&gone_java).unwrap();
    std::fs::remove_file(&gone_kt).unwrap();
    let new_java = root.join("Created.java");
    let new_kt = root.join("CreatedKt.kt");
    std::fs::write(&new_java, "class Created {}\n").unwrap();
    std::fs::write(&new_kt, "class CreatedKt\n").unwrap();
    let non_source = root.join("pom.xml");
    std::fs::write(&non_source, "<project/>").unwrap();

    for changed in [
        &mod_java,
        &mod_kt,
        &gone_java,
        &gone_kt,
        &new_java,
        &new_kt,
        &non_source,
    ] {
        state.synced_from_disk(changed);
    }
    state.workspace.scanning_sources = false;

    resync_after_indexing(&mut state);
    assert!(state.workspace.synced_while_indexing.is_empty());
    assert!(state.workspace.vfs.lookup(&non_source).is_none());

    for (path, expected) in [
        (&mod_java, "class Mod { int updated = 1; }\n"),
        (&mod_kt, "class ModKt { val updated = 2 }\n"),
        (&new_java, "class Created {}\n"),
        (&new_kt, "class CreatedKt\n"),
        (&untouched, "class Untouched {}\n"),
    ] {
        let id = state.workspace.vfs.lookup(path).unwrap();
        let source = state.workspace.db.lookup_file(id).unwrap();
        assert_eq!(source.content(&state.workspace.db).as_ref(), expected);
        assert_eq!(
            state.workspace.db.file_durability(id),
            Some(salsa::Durability::MEDIUM)
        );
    }
    for removed in [&gone_java, &gone_kt] {
        let id = state.workspace.vfs.lookup(removed).unwrap();
        assert!(state.workspace.db.lookup_file(id).is_none());
    }

    let listed = state
        .workspace
        .db
        .workspace()
        .unwrap()
        .files(&state.workspace.db);
    assert_eq!(listed.len(), 5);
    let check_ids: Vec<_> = [
        &mod_java, &mod_kt, &new_java, &new_kt, &untouched, &gone_java,
    ]
    .into_iter()
    .map(|p| {
        let id = state.workspace.vfs.lookup(p).unwrap();
        (id, state.workspace.vfs.file_path(id))
    })
    .collect();
    let covered = vlie_test_mocks::usages::covered(
        &state.workspace.usages,
        std::slice::from_ref(&store),
        &check_ids,
    );
    assert_eq!(covered[0].len(), 5);
}

#[tokio::test]
async fn resync_after_indexing_preserves_overlays_across_all_attached_connections() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let local_mod = root.join("LocalMod.java");
    let peer_mod = root.join("PeerMod.kt");
    let peer_del = root.join("PeerDel.java");
    let closed_mod = root.join("ClosedMod.kt");
    for (path, text) in [
        (&local_mod, "class LocalMod {}\n"),
        (&peer_mod, "class PeerMod\n"),
        (&peer_del, "class PeerDel {}\n"),
        (&closed_mod, "class ClosedMod\n"),
    ] {
        std::fs::write(path, text).unwrap();
    }

    let mut primary = crate::support::state::closed_state();
    primary.roots = vec![root.clone()];
    let report = vlie_workspace::bootstrap_workspace(
        &mut primary.workspace.db,
        &mut primary.workspace.vfs,
        &root,
    );
    primary.workspace.layout = report.layout;
    primary.register_connection();

    let open_doc = |state: &mut vlie_lsp_session::server::ServerState,
                    path: &std::path::Path,
                    lang: &str,
                    text: &str| {
        let params: DidOpenTextDocumentParams = serde_json::from_value(json!({
            "textDocument": {
                "uri": uri::from_path(path),
                "languageId": lang,
                "version": 1,
                "text": text,
            }
        }))
        .unwrap();
        state.did_open(params);
    };

    open_doc(
        &mut primary,
        &local_mod,
        "java",
        "class LocalMod { int local = 1; }\n",
    );

    // Attach a second editor connection holding overlays on modified, created, and deleted files.
    let peer_created = root.join("PeerCreated.java");
    let mut peer = crate::support::state::closed_state();
    peer.roots = vec![root];
    std::mem::swap(&mut primary.workspace, &mut peer.workspace);
    peer.register_connection();
    open_doc(
        &mut peer,
        &peer_mod,
        "kotlin",
        "class PeerMod { val peer = 2 }\n",
    );
    open_doc(
        &mut peer,
        &peer_del,
        "java",
        "class PeerDel { int peer = 3; }\n",
    );
    open_doc(
        &mut peer,
        &peer_created,
        "java",
        "class PeerCreated { int unsaved = 4; }\n",
    );
    std::mem::swap(&mut primary.workspace, &mut peer.workspace);
    assert_eq!(primary.open.len(), 1);

    // Disk changes happen on all 5 files during indexing, then primary replays disk.
    std::fs::write(&local_mod, "class LocalMod { int disk = 9; }\n").unwrap();
    std::fs::write(&peer_mod, "class PeerMod { val disk = 9 }\n").unwrap();
    std::fs::remove_file(&peer_del).unwrap();
    std::fs::write(&peer_created, "class PeerCreated { int disk = 9; }\n").unwrap();
    std::fs::write(&closed_mod, "class ClosedMod { val disk = 9 }\n").unwrap();

    primary.workspace.synced_while_indexing.extend([
        local_mod.clone(),
        peer_mod.clone(),
        peer_del.clone(),
        peer_created.clone(),
        closed_mod.clone(),
    ]);
    resync_after_indexing(&mut primary);

    for (path, expected) in [
        (&local_mod, "class LocalMod { int local = 1; }\n"),
        (&peer_mod, "class PeerMod { val peer = 2 }\n"),
        (&peer_del, "class PeerDel { int peer = 3; }\n"),
        (&peer_created, "class PeerCreated { int unsaved = 4; }\n"),
    ] {
        let id = primary.workspace.vfs.lookup(path).unwrap();
        let source = primary.workspace.db.lookup_file(id).unwrap();
        assert_eq!(source.content(&primary.workspace.db).as_ref(), expected);
        assert_eq!(
            primary.workspace.db.file_durability(id),
            Some(salsa::Durability::LOW)
        );
    }

    let closed_id = primary.workspace.vfs.lookup(&closed_mod).unwrap();
    assert_eq!(
        primary
            .workspace
            .db
            .lookup_file(closed_id)
            .unwrap()
            .content(&primary.workspace.db)
            .as_ref(),
        "class ClosedMod { val disk = 9 }\n"
    );
    assert_eq!(
        primary.workspace.db.file_durability(closed_id),
        Some(salsa::Durability::MEDIUM)
    );
}

#[tokio::test]
async fn sync_sources_records_paths_while_scanning_and_keeps_unreadable_files_live() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let tracked = root.join("Tracked.java");
    std::fs::write(&tracked, "class Tracked { int v = 1; }\n").unwrap();

    let mut state = crate::support::state::closed_state();
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        &root,
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&tracked).unwrap();

    state.workspace.scanning_sources = true;
    std::fs::write(&tracked, "class Tracked { int v = 2; }\n").unwrap();
    sync_sources(
        &mut state,
        &[RawFileEvent {
            path: tracked.clone(),
            kind: ChangeKind::Modified,
        }],
    );
    assert!(
        state
            .workspace
            .synced_while_indexing
            .contains(&Vfs::canonical_path(&tracked))
    );
    state.workspace.scanning_sources = false;

    // Replacing the source file with a directory makes reading fail without reporting `Ok(false)`
    // from `try_exists`: `resync_after_indexing` must retain the live file and record it unread.
    std::fs::remove_file(&tracked).unwrap();
    std::fs::create_dir(&tracked).unwrap();
    resync_after_indexing(&mut state);

    let surviving = state
        .workspace
        .db
        .lookup_file(file)
        .expect("a failed read during post-index replay must never delete a live file");
    assert_eq!(
        surviving.content(&state.workspace.db).as_ref(),
        "class Tracked { int v = 2; }\n"
    );
    assert!(
        state
            .workspace
            .layout
            .unread_paths()
            .any(|path| path == Vfs::canonical_path(&tracked))
    );
}
