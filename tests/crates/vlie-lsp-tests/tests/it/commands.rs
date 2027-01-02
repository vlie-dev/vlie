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

fn serve_commands(
    capabilities: Value,
    configure: impl FnOnce(&mut ServerState) + Send + 'static,
) -> vlie_lsp_tests::wire::Wire {
    let (client_io, server_io) = tokio::io::duplex(1 << 18);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, _) = vlie_lsp::transport::Session::new(move |client| {
        client.filter().set_client(capabilities);
        let mut router = vlie_lsp::router(client);
        {
            let state = router.state_mut();
            let empty = vlie_salsa::Workspace::new(&state.workspace.db, std::sync::Arc::from([]));
            use vlie_salsa::Db as _;
            state.workspace.db.set_workspace(empty);
            state
                .workspace
                .db
                .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
            configure(state);
        }
        router
    });
    tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    vlie_lsp_tests::wire::Wire::over(client_io)
}

#[tokio::test]
async fn unknown_command_explain_kind_show_references_and_recency_tracking() {
    let advertised = options().commands;
    for expected in [
        "vlie.sync",
        "vlie.restart",
        "vlie.showReferences",
        "vlie.openBuildFile",
        "vlie.explainActionKind",
        "vlie.applyCodeAction",
        "vlie.refactorWithOptions",
        "vlie.completion.accepted",
    ] {
        assert!(
            advertised.iter().any(|c| c == expected),
            "missing {expected} in {advertised:?}"
        );
    }

    let mut wire = serve_commands(json!({"window": {"showMessage": {}}}), |state| {
        use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem, Uri};
        state.did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: Uri("file:///cmd/Recency.java".into()),
                language_id: LanguageKind::Java,
                version: 1,
                text: "class Recency { int abOne; int abTwo; void f() { int x = ab } }\n".into(),
            },
        });
    });

    // 1. Unknown command -> `INVALID_PARAMS`.
    wire.send_request(
        1,
        "workspace/executeCommand",
        json!({"command": "vlie.noSuchCommand", "arguments": []}),
    )
    .await;
    let unknown = wire.response(1).await;
    assert_eq!(unknown["error"]["code"], json!(ErrorCode::INVALID_PARAMS.0));

    // 2. `vlie.explainActionKind`: valid kind notifies `window/showMessage`, bad args fail.
    wire.send_request(
        2,
        "workspace/executeCommand",
        json!({"command": "vlie.explainActionKind", "arguments": ["source.organizeImports"]}),
    )
    .await;
    let explained_resp = wire.response(2).await;
    assert_eq!(explained_resp["result"], Value::Null);
    let notice = wire
        .until(|m| m.get("method") == Some(&json!("window/showMessage")))
        .await;
    assert_eq!(notice["params"]["type"], json!(3));
    assert!(
        notice["params"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("Organize imports")),
        "{notice}"
    );

    for bad_args in [json!([]), json!([123]), json!(["not.a.kind"])] {
        wire.send_request(
            3,
            "workspace/executeCommand",
            json!({"command": "vlie.explainActionKind", "arguments": bad_args}),
        )
        .await;
        let err = wire.response(3).await;
        assert_eq!(
            err["error"]["code"],
            json!(ErrorCode::INVALID_PARAMS.0),
            "{bad_args}: {err}"
        );
    }

    // 3. `vlie.showReferences`: returns argument[2] or `[]` when omitted.
    let locs = json!([{"uri": "file:///cmd/Recency.java", "range": {
        "start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}
    }}]);
    wire.send_request(
        4,
        "workspace/executeCommand",
        json!({"command": "vlie.showReferences", "arguments": ["u", {}, locs]}),
    )
    .await;
    assert_eq!(wire.response(4).await["result"], locs);
    wire.send_request(
        5,
        "workspace/executeCommand",
        json!({"command": "vlie.showReferences", "arguments": []}),
    )
    .await;
    assert_eq!(wire.response(5).await["result"], json!([]));

    // 4. `vlie.completion.accepted`: valid symbol boosts recency, missing/malformed fails.
    wire.send_request(
        6,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": "file:///cmd/Recency.java"},
            "position": {"line": 0, "character": 59},
        }),
    )
    .await;
    let list = wire.response(6).await;
    let ab_two_cmd = list["result"]["items"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["label"] == "abTwo"))
        .map(|item| item["command"].clone())
        .unwrap();
    wire.send_request(
        7,
        "workspace/executeCommand",
        json!({
            "command": "vlie.completion.accepted",
            "arguments": ab_two_cmd["arguments"],
        }),
    )
    .await;
    assert_eq!(wire.response(7).await["result"], Value::Null);

    for bad_sym in [json!([]), json!(["not-a-symbol"]), json!([{"bad": true}])] {
        wire.send_request(
            8,
            "workspace/executeCommand",
            json!({"command": "vlie.completion.accepted", "arguments": bad_sym}),
        )
        .await;
        assert_eq!(
            wire.response(8).await["error"]["code"],
            json!(ErrorCode::INVALID_PARAMS.0)
        );
    }
}

#[tokio::test]
async fn apply_code_action_open_build_file_and_sync_commands_handle_success_and_errors() {
    use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
    use vlie_core::ContentHash;
    use vlie_ide_edit::code_action_api::CodeActionData;
    use vlie_lsp::resolve::{ResolveData, ResolveItem};

    // 1. `vlie.applyCodeAction`: invalid arguments fail with `INVALID_PARAMS`; valid action sends
    //    `workspace/applyEdit` and reports a client rejection via `window/showMessage`.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let use_path = root.join("Use.java");
    let use_text = "import pkg.Zeta;\nimport pkg.Alpha;\nclass Use { Alpha a; Zeta z; }\n";
    let use_uri = vlie_lsp::uri::from_path(&use_path);

    let open_path = use_path.clone();
    let mut wire = serve_commands(
        json!({"workspace": {"applyEdit": true}, "window": {"showMessage": {}}}),
        move |state| {
            vlie_lsp_tests::state::seed_in_memory_workspace(
                state,
                &root,
                &[
                    ("pkg/Alpha.java", "package pkg;\npublic class Alpha {}\n"),
                    ("pkg/Zeta.java", "package pkg;\npublic class Zeta {}\n"),
                    ("Use.java", use_text),
                ],
                vlie_salsa::AvailabilityLevel::FullSemantic,
            );
            state.did_open(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: vlie_lsp::uri::from_path(&open_path),
                    language_id: LanguageKind::Java,
                    version: 1,
                    text: use_text.to_owned(),
                },
            });
        },
    );

    let wrong_item = ResolveData::new(
        &use_uri,
        &ContentHash::of(use_text),
        ResolveItem::DocumentLink,
    )
    .to_value()
    .unwrap();
    for bad in [json!([]), json!([null]), json!([wrong_item])] {
        wire.send_request(
            1,
            "workspace/executeCommand",
            json!({"command": "vlie.applyCodeAction", "arguments": bad}),
        )
        .await;
        assert_eq!(
            wire.response(1).await["error"]["code"],
            json!(ErrorCode::INVALID_PARAMS.0)
        );
    }

    let action_data = ResolveData::new(
        &use_uri,
        &ContentHash::of(use_text),
        ResolveItem::Action {
            title: "Organize imports".into(),
            code_action: CodeActionData::OrganizeImports {
                remove: Vec::new(),
                add: Vec::new(),
                thresholds: false,
            },
            anchor: None,
        },
    )
    .to_value()
    .unwrap();
    wire.send_request(
        2,
        "workspace/executeCommand",
        json!({"command": "vlie.applyCodeAction", "arguments": [action_data]}),
    )
    .await;
    let edit_req = wire
        .until(|m| m.get("method") == Some(&json!("workspace/applyEdit")))
        .await;
    assert_eq!(edit_req["params"]["label"], "Organize imports");
    wire.send(json!({
        "jsonrpc": "2.0",
        "id": edit_req["id"],
        "result": {"applied": false, "failureReason": "buffer locked"},
    }))
    .await;
    assert_eq!(wire.response(2).await["result"], Value::Null);
    let err_msg = wire
        .until(|m| m.get("method") == Some(&json!("window/showMessage")))
        .await;
    assert_eq!(err_msg["params"]["type"], json!(1));
    assert!(
        err_msg["params"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("buffer locked")),
        "{err_msg}"
    );

    // 2. `vlie.openBuildFile` (no build file -> `REQUEST_FAILED`; with `build.gradle.kts`,
    //    returns Location without `showDocument` and calls `window/showDocument` with it) &
    //    `vlie.sync` (untrusted workspace refuses external build execution and returns `null`).
    wire.send_request(
        3,
        "workspace/executeCommand",
        json!({"command": "vlie.openBuildFile", "arguments": []}),
    )
    .await;
    assert_eq!(
        wire.response(3).await["error"]["code"],
        json!(ErrorCode::REQUEST_FAILED.0)
    );

    let build_file = dir.path().join("build.gradle.kts");
    std::fs::write(&build_file, "plugins { java }\n").unwrap();
    let expected_build_uri = vlie_lsp::uri::from_path(&build_file).0;

    wire.send_request(
        4,
        "workspace/executeCommand",
        json!({"command": "vlie.openBuildFile", "arguments": [use_uri.0]}),
    )
    .await;
    let loc_resp = wire.response(4).await;
    assert_eq!(loc_resp["result"]["uri"], expected_build_uri, "{loc_resp}");

    wire.send_request(
        5,
        "workspace/executeCommand",
        json!({"command": "vlie.sync", "arguments": []}),
    )
    .await;
    assert_eq!(wire.response(5).await["result"], Value::Null);

    let root2 = dir.path().to_path_buf();
    let mut show_wire = serve_commands(
        json!({"window": {"showDocument": {"support": true}}}),
        move |state| {
            state.roots = vec![vlie_vfs::Vfs::canonical_path(&root2)];
        },
    );
    show_wire
        .send_request(
            1,
            "workspace/executeCommand",
            json!({"command": "vlie.openBuildFile", "arguments": []}),
        )
        .await;
    let show_req = show_wire
        .until(|m| m.get("method") == Some(&json!("window/showDocument")))
        .await;
    assert_eq!(show_req["params"]["uri"], expected_build_uri);
    show_wire
        .send(json!({"jsonrpc": "2.0", "id": show_req["id"], "result": {"success": true}}))
        .await;
    assert_eq!(show_wire.response(1).await["result"], Value::Null);
}
