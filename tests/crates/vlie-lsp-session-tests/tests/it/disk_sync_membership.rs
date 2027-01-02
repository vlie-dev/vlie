// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_core::FileId;
use vlie_lsp_disk_changes::membership::Discovered;
use vlie_lsp_session::disk_sync::{discovered, reconcile_later, register};
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::ServerState;
use vlie_vfs::ChangeKind;
use vlie_workspace::Discovery;

use crate::disk_sync::{members, open, state_over, sync};

#[tokio::test]
async fn a_new_file_saved_while_open_joins_the_workspace_on_close() {
    use gen_lsp_types::{DidCloseTextDocumentParams, DidOpenTextDocumentParams};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let mut state = state_over(&root);
    let open = |state: &mut ServerState, path: &Path| {
        let params: DidOpenTextDocumentParams = serde_json::from_value(serde_json::json!({
            "textDocument": {
                "uri": vlie_lsp_session::uri::from_path(path),
                "languageId": "java", "version": 1, "text": "class N {}",
            }
        }))
        .unwrap();
        state.did_open(params);
    };
    let close = |state: &mut ServerState, path: &Path| {
        let params: DidCloseTextDocumentParams = serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": vlie_lsp_session::uri::from_path(path) }
        }))
        .unwrap();
        state.did_close(params);
    };

    let saved = root.join("N.java");
    open(&mut state, &saved);
    let file = state.workspace.vfs.lookup(&saved).unwrap();
    std::fs::write(&saved, "class N {}").unwrap();
    sync(&mut state, &saved, ChangeKind::Created);
    assert!(!members(&state).contains(&file), "an open document waits");
    close(&mut state, &saved);
    reconcile_now(&mut state);
    assert!(members(&state).contains(&file));
    std::fs::write(&saved, "class N { int x; }").unwrap();
    sync(&mut state, &saved, ChangeKind::Modified);
    let sf = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(
        sf.content(&state.workspace.db).as_ref(),
        "class N { int x; }"
    );

    let unsaved = root.join("U.java");
    open(&mut state, &unsaved);
    let file = state.workspace.vfs.lookup(&unsaved).unwrap();
    close(&mut state, &unsaved);
    reconcile_now(&mut state);
    assert!(state.workspace.db.lookup_file(file).is_none() && !members(&state).contains(&file));
}

#[tokio::test]
async fn an_arrival_is_a_member_before_its_discovery_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let mut state = state_over(&root);
    let added = root.join("B.java");
    std::fs::write(&added, "class B {}").unwrap();
    sync(&mut state, &added, ChangeKind::Created);

    let file = state.workspace.vfs.lookup(&added).unwrap();
    assert!(members(&state).contains(&file));
    let sf = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(sf.content(&state.workspace.db).as_ref(), "class B {}");
    assert!(state.workspace.membership.waits_for(file));
    reconcile_now(&mut state);
    assert!(members(&state).contains(&file) && !state.workspace.membership.waits_for(file));
}

#[tokio::test]
async fn an_open_arrival_joins_its_other_compilation_when_the_discovery_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for dir in [".vlie", "shared", "only_one", "only_two"] {
        std::fs::create_dir(root.join(dir)).unwrap();
    }
    let source_roots = ["shared", "only_one", "only_two"]
        .map(|path| serde_json::json!({"path": path, "kind": "source", "language": "java"}));
    let model = serde_json::json!({"version": 2, "modules": [{
        "id": ":app", "path": ".",
        "source_roots": source_roots,
        "compilations": [
            {"name": "one", "source_roots": ["shared", "only_one"], "scopes": ["compile"]},
            {"name": "two", "source_roots": ["shared", "only_two"], "scopes": ["compile"]}
        ],
        "dependencies": []
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    std::fs::write(root.join("only_one/OnlyOne.java"), "class OnlyOne {}").unwrap();
    let mut state = state_over(&root);
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let path = root.join("shared/Later.java");
    std::fs::write(&path, "class Later extends OnlyOne {}").unwrap();
    sync(&mut state, &path, ChangeKind::Modified);
    let text = "class Later extends OnlyOne { int edited; }";
    open(&mut state, &path, text);
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let uri = vlie_lsp_session::uri::from_path(&path);
    let shown = |state: &ServerState| {
        let report = vlie_lsp_session::server::shown_of(state, &uri).report(&state.workspace.db);
        serde_json::to_string(&report.items).unwrap()
    };
    assert_eq!(state.workspace.vfs.ids_of(file).len(), 1);
    assert_eq!(shown(&state), "[]");
    let _ = crate::support::state::take_due(&mut state);

    reconcile_now(&mut state);
    let views = state.workspace.vfs.ids_of(file);
    assert_eq!(views.len(), 2);
    for view in views {
        assert!(members(&state).contains(&view));
        let sf = state.workspace.db.lookup_file(view).unwrap();
        assert_eq!(sf.content(&state.workspace.db).as_ref(), text);
    }
    assert!(shown(&state).contains("[only in two]"), "{}", shown(&state));
    assert!(!crate::support::state::take_due(&mut state).is_empty());
}

#[tokio::test]
async fn an_open_arrival_the_discovery_leaves_out_leaves_on_close() {
    use gen_lsp_types::{DidCloseTextDocumentParams, DidOpenTextDocumentParams};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class Same {}").unwrap();
    let mut state = state_over(&root);
    let copy = root.join("Z.java");
    std::fs::write(&copy, "class Same {}").unwrap();
    sync(&mut state, &copy, ChangeKind::Created);
    let file = state.workspace.vfs.lookup(&copy).unwrap();
    assert!(members(&state).contains(&file));

    let uri = vlie_lsp_session::uri::from_path(&copy);
    let params: DidOpenTextDocumentParams = serde_json::from_value(serde_json::json!({
        "textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": "class Same {}"}
    }))
    .unwrap();
    state.did_open(params);
    reconcile_now(&mut state);
    assert!(state.workspace.membership.waits_for(file));

    let params: DidCloseTextDocumentParams =
        serde_json::from_value(serde_json::json!({"textDocument": {"uri": uri}})).unwrap();
    state.did_close(params);
    reconcile_now(&mut state);
    assert!(!members(&state).contains(&file) && state.workspace.db.lookup_file(file).is_none());
    assert!(!state.workspace.membership.waits_for(file));
}

fn close(state: &mut ServerState, path: &Path) {
    let params = serde_json::from_value(serde_json::json!({
        "textDocument": { "uri": vlie_lsp_session::uri::from_path(path) }
    }))
    .unwrap();
    state.did_close(params);
}

#[tokio::test]
async fn an_open_member_an_earlier_copy_displaces_leaves_on_close() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (a, z) = (root.join("A.java"), root.join("Z.java"));
    std::fs::write(&z, "class Same {}").unwrap();
    let mut state = state_over(&root);
    let file = state.workspace.vfs.lookup(&z).unwrap();
    open(&mut state, &z, "class Same {}");

    std::fs::write(&a, "class Same {}").unwrap();
    sync(&mut state, &a, ChangeKind::Created);
    reconcile_now(&mut state);
    assert!(members(&state).contains(&file) && state.workspace.membership.waits_for(file));

    close(&mut state, &z);
    reconcile_now(&mut state);
    assert!(!members(&state).contains(&file) && state.workspace.db.lookup_file(file).is_none());
    assert!(!state.workspace.membership.waits_for(file));
    let mut fresh = crate::support::state::closed_state();
    vlie_workspace::bootstrap_workspace(&mut fresh.workspace.db, &mut fresh.workspace.vfs, &root);
    assert_eq!(members(&state).len(), members(&fresh).len());
}

#[tokio::test]
async fn a_closed_file_that_cant_be_read_outlives_a_discovery() {
    for (deleted_before, ends_while_open) in [(false, false), (true, true), (true, false)] {
        let case = format!("deleted {deleted_before}, ends while open {ends_while_open}");
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("Dep.java");
        std::fs::write(&path, "class Dep {}").unwrap();
        let mut state = state_over(&root);
        let file = state.workspace.vfs.lookup(&path).unwrap();
        if deleted_before {
            std::fs::remove_file(&path).unwrap();
            sync(&mut state, &path, ChangeKind::Deleted);
            assert!(state.workspace.db.lookup_file(file).is_none(), "{case}");
        }

        open(&mut state, &path, "class Dep { int edited; }");
        if ends_while_open {
            reconcile_now(&mut state);
        }
        if !deleted_before {
            std::fs::remove_file(&path).unwrap();
        }
        std::fs::create_dir(&path).unwrap();
        close(&mut state, &path);
        reconcile_now(&mut state);
        let sf = state.workspace.db.lookup_file(file).expect(&case);
        assert_eq!(
            sf.content(&state.workspace.db).as_ref(),
            "class Dep { int edited; }"
        );
        assert_eq!(members(&state).contains(&file), !deleted_before, "{case}");
        assert_eq!(
            state.workspace.membership.waits_for(file),
            deleted_before,
            "{case}"
        );

        std::fs::remove_dir(&path).unwrap();
        sync(&mut state, &path, ChangeKind::Deleted);
        reconcile_now(&mut state);
        assert!(state.workspace.db.lookup_file(file).is_none(), "{case}");
        assert!(!members(&state).contains(&file) && !state.workspace.membership.waits_for(file));
    }
}

#[tokio::test]
async fn a_delayed_discovery_that_only_reorders_asks_for_a_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (a, z) = (root.join("A.java"), root.join("Z.java"));
    std::fs::write(&z, "class Same { int z; }").unwrap();
    let mut state = state_over(&root);
    open(&mut state, &z, "class Same { int z; }");
    let z_file = state.workspace.vfs.lookup(&z).unwrap();

    std::fs::write(&a, "class Same { int a; }").unwrap();
    sync(&mut state, &a, ChangeKind::Created);
    let a_file = state.workspace.vfs.lookup(&a).unwrap();
    assert_eq!(members(&state), [z_file, a_file]);
    assert!(!crate::support::state::take_due(&mut state).is_empty());

    reconcile_now(&mut state);
    assert_eq!(members(&state), [a_file, z_file]);
    assert!(!crate::support::state::take_due(&mut state).is_empty());
}

#[tokio::test]
async fn a_discovery_of_an_earlier_generation_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let mut state = state_over(&root);
    let stale = state.workspace.watch.generation();
    let added = root.join("B.java");
    std::fs::write(&added, "class B {}").unwrap();
    sync(&mut state, &added, ChangeKind::Created);
    let discovery = Discovery::of(&state.roots, &state.workspace.vfs.disk_reader());
    state.workspace.watch.invalidate();
    state.workspace.membership.forget();
    let before = members(&state);
    discovered(
        &mut state,
        Discovered {
            generation: stale,
            discovery,
        },
    );
    assert_eq!(members(&state), before);
}

#[tokio::test]
async fn noop_discovered_membership_preserves_internal_changes_and_diagnostic_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let mut state = state_over(&root);
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let source = state.workspace.db.lookup_file(file).unwrap();
    let report = vlie_analysis::UnitReport {
        unit: source,
        partial: false,
        capped: false,
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
    };
    let level = state.workspace.db.availability();
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .insert_report(&state.workspace.db, &report, level)
    );
    let before = (
        state.workspace.internal_changes,
        state.workspace.db_mutations,
    );

    reconcile_now(&mut state);

    assert_eq!(
        (
            state.workspace.internal_changes,
            state.workspace.db_mutations
        ),
        before
    );
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .get(file, level)
            .is_some()
    );
}

#[tokio::test]
async fn duplicate_copies_and_stale_generations_preserve_usage_store_invariants() {
    for (ext, code) in [("java", "class Dup {}"), ("kt", "class Dup")] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let primary = root.join(format!("A.{ext}"));
        std::fs::write(&primary, code).unwrap();

        let mut state = state_over(&root);
        let a_id = state.workspace.vfs.lookup(&primary).unwrap();
        let store = vlie_item_tree::persist::open_workspace_store(
            &root,
            &vlie_ide_workspace_indexes::workspace_indexes(),
        )
        .unwrap();
        state
            .workspace
            .usages
            .add_store(&root, store.clone(), vec![a_id]);
        let stores = [store];
        let check_covered = |state: &ServerState, candidates: &[FileId], expected: &[FileId]| {
            let vfs = &state.workspace.vfs;
            let pairs: Vec<_> = candidates
                .iter()
                .map(|&id| (id, vfs.file_path(id)))
                .collect();
            let covered =
                vlie_test_mocks::usages::covered(&state.workspace.usages, &stores, &pairs);
            assert_eq!(covered, [expected]);
        };

        let copy = root.join(format!("Z.{ext}"));
        std::fs::write(&copy, code).unwrap();
        sync(&mut state, &copy, ChangeKind::Created);
        let z_id = state.workspace.vfs.lookup(&copy).unwrap();
        check_covered(&state, &[a_id, z_id], &[a_id, z_id]);

        let stale_discovery = Discovery::of(&state.roots, &state.workspace.vfs.disk_reader());
        state.workspace.watch.invalidate();
        let stale_gen = state.workspace.watch.generation() - 1;
        discovered(
            &mut state,
            Discovered {
                generation: stale_gen,
                discovery: stale_discovery,
            },
        );
        assert!(state.workspace.membership.waits_for(z_id));

        let distinct = root.join(format!("M.{ext}"));
        std::fs::write(&distinct, format!("{code}\n// distinct")).unwrap();
        reconcile_now(&mut state);
        let m_id = state.workspace.vfs.lookup(&distinct).unwrap();
        assert!(state.workspace.db.lookup_file(z_id).is_none() && !members(&state).contains(&z_id));
        assert!(members(&state).contains(&a_id) && members(&state).contains(&m_id));
        check_covered(&state, &[a_id, z_id, m_id], &[a_id, m_id]);
    }
}

#[tokio::test]
async fn registered_membership_job_reconciles_arrivals_over_router() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let added = root.join("Later.kt");

    let (done_tx, mut done_rx) = tokio::sync::oneshot::channel();
    let done_tx = Mutex::new(Some(done_tx));
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        state.roots = vec![root.clone()];
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &root,
        );
        let mut router = Router::new(state, filter);
        register(&mut router);
        router
            .event::<u8>(move |state, _| {
                std::fs::write(&added, "class Later").unwrap();
                reconcile_later(state, Vec::new());
                std::ops::ControlFlow::Continue(())
            })
            .event::<bool>(move |state, _| {
                let count = members(state).len();
                if !state.workspace.membership.discovery_pending()
                    && count == 2
                    && let Some(tx) = done_tx.lock().take()
                {
                    let _ = tx.send(count);
                }
                std::ops::ControlFlow::Continue(())
            });
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    client.emit(1u8).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            client.emit(true).unwrap();
            if let Ok(count) = done_rx.try_recv() {
                assert_eq!(count, 2);
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("router membership job reconciled arrival");
    drop(client_io);
    let _ = server_task.await;
}

/// Run a discovery on the test thread and deliver the actual result.
pub(crate) fn reconcile_now(state: &mut ServerState) {
    let discovery = Discovery::of(&state.roots, &state.workspace.vfs.disk_reader());
    let generation = state.workspace.watch.generation();
    let unread = discovered(
        state,
        Discovered {
            generation,
            discovery,
        },
    );
    state.workspace.layout.record_unread(unread);
    vlie_lsp_session::executor::resume_waiting(state);
}
