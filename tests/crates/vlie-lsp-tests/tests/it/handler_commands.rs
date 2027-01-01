// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vlie_core::{FileId, Language};
use vlie_salsa::{VfsChange, apply_vfs_changes};

use async_lsp::ErrorCode;
use serde_json::Value;
use std::ops::ControlFlow;
use vlie_lsp::commands::{execute, folders_of, options, register};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;

#[tokio::test]
async fn malformed_folder_commands_do_not_select_all_folders() {
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots.push("/workspace".into());
    for arguments in [
        vec![Value::Null],
        vec![json!(true)],
        vec![json!("https://example.invalid/Document.java")],
        vec![json!("file:///workspace/A.java"), json!("extra")],
    ] {
        assert_eq!(
            execute(&mut state, "vlie.sync", &arguments)
                .await
                .unwrap_err()
                .code,
            ErrorCode::INVALID_PARAMS
        );
        assert_eq!(
            execute(&mut state, "vlie.openBuildFile", &arguments)
                .await
                .unwrap_err()
                .code,
            ErrorCode::INVALID_PARAMS
        );
    }
    assert_eq!(folders_of(&state, &[]).unwrap(), state.roots);
}

/// REQ-1305: `workspace/executeCommand` for `vlie.restart` leaves the
/// database untouched (neither cancelled nor replaced) and defers the
/// reload to the `RestartRequested` main-loop event.
#[tokio::test(flavor = "multi_thread")]
async fn vlie_restart_leaves_the_database_untouched_until_its_event_runs() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let file = FileId::new(0);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::create(
            file,
            "class A {}\n".into(),
            Language::Java,
            "/w/A.java".into(),
            salsa::Durability::LOW,
        )],
    );
    let snapshot = state.snapshot();
    let internal_before = state.workspace.internal_changes;

    let response = execute(&mut state, "vlie.restart", &[]).await.unwrap();
    assert_eq!(response, Value::Null);
    assert_eq!(state.workspace.internal_changes, internal_before);
    assert!(
        state.workspace.db.lookup_file(file).is_some(),
        "the request handler must not replace the database"
    );
    assert!(
        !vlie_lsp::cancellation::revision_cancelled(&snapshot),
        "the request handler must not cancel snapshots on the database"
    );
    drop(snapshot);

    // Drive the production `commands::register` router inside `MainLoop`
    // and verify the emitted `RestartRequested` event performs the reload.
    struct RunRestart(tokio::sync::oneshot::Sender<(u64, bool, bool)>);
    struct Inspect(tokio::sync::oneshot::Sender<(u64, bool, bool)>);

    let (snapshot_tx, snapshot_rx) = tokio::sync::oneshot::channel();
    let snapshot_tx = parking_lot::Mutex::new(Some(snapshot_tx));
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut state = ServerState::new(client);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::create(
                file,
                "class A {}\n".into(),
                Language::Java,
                "/w/A.java".into(),
                salsa::Durability::LOW,
            )],
        );
        let snap = state.snapshot();
        if let Some(tx) = snapshot_tx.lock().take() {
            let _ = tx.send(snap);
        }
        let mut router = Router::new(state, filter);
        register(&mut router);
        router
            .event::<RunRestart>(|state, RunRestart(done_tx)| {
                drop(execute(state, "vlie.restart", &[]));
                // Queue `Inspect` behind the `RestartRequested` event just
                // emitted by `restart`.
                let _ = state.client.emit(Inspect(done_tx));
                ControlFlow::Continue(())
            })
            .event::<Inspect>(move |state, Inspect(done_tx)| {
                let _ = done_tx.send((
                    state.workspace.internal_changes,
                    state.workspace.db.lookup_file(file).is_some(),
                    state.workspace.rebuilds.is_building(),
                ));
                ControlFlow::Continue(())
            });
        router
    });
    let loop_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });

    let loop_snapshot = snapshot_rx.await.unwrap();
    // Hold the snapshot on a worker thread that drops it as soon as the
    // `RestartRequested` event triggers cancellation, mirroring an
    // in-flight analysis thread.
    let watcher = tokio::task::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while std::time::Instant::now() < deadline {
            if vlie_lsp::cancellation::revision_cancelled(&loop_snapshot) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        false
    });

    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    client.emit(RunRestart(done_tx)).unwrap();
    let (internal_after, file_present, building) =
        tokio::time::timeout(std::time::Duration::from_secs(120), done_rx)
            .await
            .expect("the RestartRequested event never ran")
            .unwrap();
    assert!(
        watcher.await.unwrap(),
        "the main-loop event cancels the old database"
    );
    assert!(internal_after > 0);
    assert!(!file_present, "the main-loop event replaces the database");
    assert!(building, "the main-loop event marks indexing as building");
    assert!(
        serde_json::to_value(options()).unwrap()["commands"]
            .as_array()
            .unwrap()
            .contains(&json!("vlie.restart"))
    );
    drop(client_io);
    let _ = loop_task.await;
}
