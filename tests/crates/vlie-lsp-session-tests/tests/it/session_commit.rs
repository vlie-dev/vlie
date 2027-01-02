// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Versioned multi-document editor commit tests (`src/session/commit.rs`,
//! `WorkspaceData::commit_buffers`, `WorkspaceActor::open_buffers`, and
//! `OpenBuffer::apply`, including issue #2733 rejection and hangup paths).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
use serde_json::json;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_editor_state::overlays;
use vlie_lsp_editor_state::versioned_edits::OpenBuffer;
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::{ServerState, register_core};
use vlie_lsp_session::session::{SessionRouter, WorkspaceActor};
use vlie_lsp_session::uri;
use vlie_test_mocks::lsp::Wire;
use vlie_vfs::Vfs;

use crate::support::state::closed_state;

fn open_buffer(state: &mut ServerState, path: &Path, lang: LanguageKind, version: i32, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(path),
            language_id: lang,
            version,
            text: text.to_owned(),
        },
    });
}

/// `WorkspaceData::commit_buffers()` omits orphan overlays without an active
/// client, sorts captured buffers deterministically by `(owner, path)`, names
/// each owning session, and detects buffer revision mismatches via
/// `OpenBuffer::same_revision` when a buffer changes or is re-stamped.
#[tokio::test]
async fn commit_buffers_sorts_by_owner_and_path_and_detects_revision_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let path_z = dir.path().join("Z.java");
    let path_a = dir.path().join("A.java");
    let path_b = dir.path().join("B.kt");
    for p in [&path_z, &path_a, &path_b] {
        std::fs::write(p, "").unwrap();
    }

    let mut first = closed_state();
    first.roots = vec![dir.path().to_path_buf()];
    first.connection_roots = Some(first.roots.clone());
    first.register_connection();
    open_buffer(&mut first, &path_z, LanguageKind::Java, 2, "class Z {}\n");
    open_buffer(&mut first, &path_a, LanguageKind::Java, 1, "class A {}\n");

    let mut second = closed_state();
    assert!(first.connection_id < second.connection_id);
    std::mem::swap(&mut first.workspace, &mut second.workspace);
    second.roots = vec![dir.path().to_path_buf()];
    second.connection_roots = Some(second.roots.clone());
    second.register_connection();
    open_buffer(
        &mut second,
        &path_b,
        LanguageKind::from("kotlin"),
        4,
        "class B\n",
    );

    // Seed an orphan overlay belonging to a departed connection ID: `commit_buffers`
    // must ignore any overlay whose owner is absent from `workspace.clients`.
    second.workspace.overlays.set(
        u64::MAX,
        Vfs::canonical_path(&path_a),
        Arc::from("class Orphan {}\n"),
        overlays::Document {
            uri: uri::from_path(&path_a),
            version: 99,
            encoding: second.encoding,
        },
    );

    let captured = second.workspace.commit_buffers();
    assert_eq!(captured.len(), 3);
    assert_eq!(
        (captured[0].owner, &captured[0].path, captured[0].version),
        (first.connection_id, &Vfs::canonical_path(&path_a), 1)
    );
    assert_eq!(
        (captured[1].owner, &captured[1].path, captured[1].version),
        (first.connection_id, &Vfs::canonical_path(&path_z), 2)
    );
    assert_eq!(
        (captured[2].owner, &captured[2].path, captured[2].version),
        (second.connection_id, &Vfs::canonical_path(&path_b), 4)
    );
    assert!(
        captured[0]
            .session
            .contains("the language server session of")
    );

    let unchanged = second.workspace.commit_buffers();
    for (left, right) in captured.iter().zip(&unchanged) {
        assert!(left.same_revision(right));
    }

    // Re-opening/updating `A.java` on `first` advances its overlay stamp and
    // version, causing `same_revision` to refuse `A.java` while keeping `Z.java`.
    std::mem::swap(&mut first.workspace, &mut second.workspace);
    open_buffer(
        &mut first,
        &path_a,
        LanguageKind::Java,
        2,
        "class A { int changed; }\n",
    );
    let after_edit = first.workspace.commit_buffers();
    assert!(!captured[0].same_revision(&after_edit[0]));
    assert!(captured[1].same_revision(&after_edit[1]));
    assert!(captured[2].same_revision(&after_edit[2]));
}

/// Connections lacking `workspace.applyEdit` or `workspaceEdit.documentChanges`,
/// or edit batches mixing buffers from two different connection owners, are
/// refused synchronously before any `workspace/applyEdit` request leaves.
#[tokio::test]
async fn apply_edit_incapable_or_cross_owner_buffers_refuse_commit_immediately() {
    assert!(OpenBuffer::apply(&[]).await.is_ok());

    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("A.java");
    let path_b = dir.path().join("B.java");
    std::fs::write(&path_a, "class A {}\n").unwrap();
    std::fs::write(&path_b, "class B {}\n").unwrap();

    for caps in [
        json!({}),
        json!({"workspace": {"applyEdit": true}}),
        json!({"workspace": {"applyEdit": false, "workspaceEdit": {"documentChanges": true}}}),
    ] {
        let (client, _wire) = Wire::capture();
        client.filter().set_client(caps.clone());
        let mut state = ServerState::new(client);
        state.register_connection();
        open_buffer(&mut state, &path_a, LanguageKind::Java, 1, "class A {}\n");
        let buf = state.workspace.commit_buffers().pop().unwrap();
        assert!(!buf.supports_versioned_edit(), "{caps}");
        let err = OpenBuffer::apply(&[(buf, "class A { int x; }\n".to_owned())])
            .await
            .unwrap_err();
        assert_eq!(err.applied_prefix, 0);
        assert!(
            err.to_string()
                .contains("cannot receive this versioned edit"),
            "{err}"
        );
    }

    // Two capable connections cannot be mixed into a single `OpenBuffer::apply` call.
    let capable = json!({
        "workspace": {
            "applyEdit": true,
            "workspaceEdit": {"documentChanges": true}
        }
    });
    let (c1, _w1) = Wire::capture();
    let (c2, _w2) = Wire::capture();
    c1.filter().set_client(capable.clone());
    c2.filter().set_client(capable);
    let mut s1 = ServerState::new(c1);
    s1.register_connection();
    open_buffer(&mut s1, &path_a, LanguageKind::Java, 1, "class A {}\n");

    let mut s2 = ServerState::new(c2);
    std::mem::swap(&mut s1.workspace, &mut s2.workspace);
    s2.register_connection();
    open_buffer(&mut s2, &path_b, LanguageKind::Java, 1, "class B {}\n");

    let all = s2.workspace.commit_buffers();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(OpenBuffer::supports_versioned_edit));
    let mixed = vec![
        (all[0].clone(), "class A { int a; }\n".to_owned()),
        (all[1].clone(), "class B { int b; }\n".to_owned()),
    ];
    let err = OpenBuffer::apply(&mixed).await.unwrap_err();
    assert_eq!(err.applied_prefix, 0);
    assert!(
        err.to_string()
            .contains("cannot receive this versioned edit")
    );
}

/// Issue #2733: a versioned multi-document commit sends exact document versions
/// and full-buffer ranges over `workspace/applyEdit`, succeeds on
/// `applied: true`, and classifies `applied: false` rejections (with and
/// without `failureHandling: "abort"` / `failedChange`) as well as JSON-RPC
/// error replies.
#[tokio::test]
async fn multi_document_versioned_commit_handles_success_rejection_and_jsonrpc_error() {
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("A.java");
    let path_b = dir.path().join("B.kt");
    std::fs::write(&path_a, "class A {}\n").unwrap();
    std::fs::write(&path_b, "class B\n").unwrap();

    for abort_mode in [false, true] {
        let (client, mut wire) = Wire::capture();
        let mut edit_caps = json!({"documentChanges": true});
        if abort_mode {
            edit_caps["failureHandling"] = json!("abort");
        }
        client.filter().set_client(json!({
            "workspace": {
                "applyEdit": true,
                "workspaceEdit": edit_caps
            }
        }));
        let mut state = ServerState::new(client);
        state.register_connection();
        open_buffer(&mut state, &path_a, LanguageKind::Java, 2, "class A {}\n");
        open_buffer(
            &mut state,
            &path_b,
            LanguageKind::from("kotlin"),
            5,
            "class B\n",
        );
        let buffers = state.workspace.commit_buffers();
        assert_eq!(buffers.len(), 2);

        let batch = || {
            vec![
                (buffers[0].clone(), "class A { int ok = 1; }\n".to_owned()),
                (buffers[1].clone(), "class B { val ok = 2 }\n".to_owned()),
            ]
        };

        // 1. Successful multi-document versioned commit.
        let apply_ok = tokio::spawn({
            let edits = batch();
            async move { OpenBuffer::apply(&edits).await }
        });
        let req = wire.until(|m| m["method"] == "workspace/applyEdit").await;
        assert_eq!(req["params"]["label"], "Vlie transaction");
        let changes = req["params"]["edit"]["documentChanges"].as_array().unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0]["textDocument"]["version"], 2);
        assert_eq!(
            changes[0]["textDocument"]["uri"],
            json!(uri::from_path(&path_a))
        );
        assert_eq!(changes[1]["textDocument"]["version"], 5);
        assert_eq!(
            changes[1]["textDocument"]["uri"],
            json!(uri::from_path(&path_b))
        );
        wire.send(json!({"jsonrpc": "2.0", "id": req["id"], "result": {"applied": true}}))
            .await;
        apply_ok.await.unwrap().unwrap();

        // 2. Editor rejection (`applied: false`) with `failedChange: 1`.
        let apply_rej = tokio::spawn({
            let edits = batch();
            async move { OpenBuffer::apply(&edits).await }
        });
        let req = wire.until(|m| m["method"] == "workspace/applyEdit").await;
        wire.send(json!({
            "jsonrpc": "2.0",
            "id": req["id"],
            "result": {
                "applied": false,
                "failureReason": "second file locked",
                "failedChange": 1
            }
        }))
        .await;
        let err = apply_rej.await.unwrap().unwrap_err();
        assert_eq!(err.applied_prefix, usize::from(abort_mode));
        assert!(
            err.to_string()
                .contains("rejected the edit: second file locked")
        );

        // 3. Aborting client rejecting without `failedChange` vs JSON-RPC error reply.
        if abort_mode {
            let apply_unspec = tokio::spawn({
                let edits = batch();
                async move { OpenBuffer::apply(&edits).await }
            });
            let req = wire.until(|m| m["method"] == "workspace/applyEdit").await;
            wire.send(json!({
                "jsonrpc": "2.0",
                "id": req["id"],
                "result": {"applied": false, "failureReason": "unknown prefix"}
            }))
            .await;
            let unspec = apply_unspec.await.unwrap().unwrap_err();
            assert_eq!(unspec.applied_prefix, 0);
            assert!(
                unspec
                    .to_string()
                    .contains("rejected edit without applied prefix: unknown prefix")
            );
        } else {
            let apply_rpc_err = tokio::spawn({
                let edits = batch();
                async move { OpenBuffer::apply(&edits).await }
            });
            let req = wire.until(|m| m["method"] == "workspace/applyEdit").await;
            wire.send(json!({
                "jsonrpc": "2.0",
                "id": req["id"],
                "error": {"code": -32603, "message": "editor applyEdit crashed"}
            }))
            .await;
            let rpc_err = apply_rpc_err.await.unwrap().unwrap_err();
            assert_eq!(rpc_err.applied_prefix, 0);
            assert!(
                rpc_err
                    .to_string()
                    .contains("could not confirm the edit; some edits may still land")
            );
        }
    }
}

/// Issue #2733: tearing down the editor connection (`Drop` / pipe hangup) while
/// a versioned multi-document transaction is waiting for its
/// `workspace/applyEdit` reply aborts the request promptly with a transport
/// failure, cleans up the departed connection's open buffers on the
/// `WorkspaceActor`, and leaves commit admission usable.
#[tokio::test]
async fn connection_teardown_during_in_flight_apply_edit_aborts_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("First.java");
    let path_b = dir.path().join("Second.kt");
    std::fs::write(&path_a, "class First {}\n").unwrap();
    std::fs::write(&path_b, "class Second\n").unwrap();

    let actor = WorkspaceActor::new().unwrap();
    let actor_for_session = Arc::clone(&actor);
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, _) = vlie_lsp_session::transport::Session::new(move |client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        register_core(&mut router);
        SessionRouter::new(router, actor_for_session)
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });

    let mut wire = Wire::over(client_io);
    wire.initialize_with(json!({
        "processId": 101,
        "clientInfo": {"name": "Helix"},
        "rootUri": uri::from_path(dir.path()),
        "capabilities": {
            "workspace": {
                "applyEdit": true,
                "workspaceEdit": {"documentChanges": true}
            }
        }
    }))
    .await;
    for (path, lang, ver, text) in [
        (&path_a, "java", 1, "class First {}\n"),
        (&path_b, "kotlin", 3, "class Second\n"),
    ] {
        wire.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri::from_path(path),
                    "languageId": lang,
                    "version": ver,
                    "text": text
                }
            }),
        )
        .await;
    }

    tokio::time::timeout(Duration::from_secs(5), async {
        while actor.open_buffers().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("actor published both open buffers");

    let buffers = actor.open_buffers();
    assert_eq!(buffers.len(), 2);
    let cancelled = AtomicBool::new(false);
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let holder_actor = actor.clone();
    let holder = std::thread::spawn(move || {
        let guard_cancel = AtomicBool::new(false);
        let _commit_guard = holder_actor.admit_commit(&guard_cancel).unwrap();
        let _ = held_tx.send(());
        let _ = release_rx.recv();
    });
    held_rx.recv().unwrap();

    let in_flight = tokio::spawn(async move {
        OpenBuffer::apply(&[
            (
                buffers[0].clone(),
                "class First { int x = 1; }\n".to_owned(),
            ),
            (
                buffers[1].clone(),
                "class Second { val y = 2 }\n".to_owned(),
            ),
        ])
        .await
    });

    // Wait until the server actually writes `workspace/applyEdit` onto the pipe,
    // then hang up the client transport without replying!
    let apply_req = wire.until(|m| m["method"] == "workspace/applyEdit").await;
    assert_eq!(
        apply_req["params"]["edit"]["documentChanges"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    drop(wire);

    // Must fail promptly on pipe hangup (well under the 5s `EDIT_ANSWER_BOUND`).
    let outcome = tokio::time::timeout(Duration::from_secs(3), in_flight)
        .await
        .expect("pipe hangup must abort applyEdit without waiting for timeout")
        .unwrap();
    let err = outcome.unwrap_err();
    assert_eq!(err.applied_prefix, 0);
    assert!(err.to_string().contains("Helix (process 101)"));
    assert!(
        err.to_string()
            .contains("could not confirm the edit; some edits may still land")
    );
    let _ = release_tx.send(());
    holder.join().unwrap();

    let _ = tokio::time::timeout(Duration::from_secs(5), server_task).await;
    assert!(
        actor.open_buffers().is_empty(),
        "SessionRouter teardown must clear the disconnected connection's open buffers"
    );
    assert!(actor.admit_commit(&cancelled).is_some());
    drop(actor);
}
