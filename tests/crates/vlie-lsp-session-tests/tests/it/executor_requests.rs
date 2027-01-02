// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use async_lsp::ErrorCode;
use futures::FutureExt as _;
use gen_lsp_types::{
    CompletionRequest, DefinitionRequest, DocumentDiagnosticRequest, ExecuteCommandRequest,
    HoverRequest, LspRequestMethod, MessageDirection, ReferencesRequest, Request,
    SemanticTokensDeltaRequest, SemanticTokensRangeRequest, SemanticTokensRequest, Uri,
    WillRenameFilesRequest, WorkspaceDiagnosticRequest, WorkspaceSymbolRequest,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use vlie_lsp_editor_state::document::Document;
use vlie_lsp_execution::response::answer;
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::revisions::Reruns;
use vlie_lsp_session::cancellation::{SERVER_CANCELLED, cancellation_error};
use vlie_lsp_session::executor::requests::{
    available, on_document, on_document_superseding, on_document_to_completion, on_snapshot,
    on_snapshot_prepared, on_snapshot_resuming, reruns_of,
};

use crate::support::wire::{ServeWire as _, Wire, hold_until_cancelled};

#[test]
fn unavailable_requests_finish_without_dispatching_work() {
    let mut state = crate::support::state::closed_state();
    let uri = Uri("file:///Untitled.java".to_owned());
    assert!(!available::<ReferencesRequest>(&state));
    let refs = on_document::<ReferencesRequest, _, _>(&mut state, &uri, None, |_, _, _| Some(1));
    assert!(matches!(refs.now_or_never(), Some(Ok(None))));
    let symbols = on_snapshot::<WorkspaceSymbolRequest, _, _>(&mut state, Vec::new(), |_| vec![1]);
    assert!(matches!(symbols.now_or_never(), Some(Ok(found)) if found.is_empty()));
    let prepared = on_snapshot_prepared::<HoverRequest, _, _, _>(&mut state, 9, |_| |_| 1);
    assert!(matches!(prepared.now_or_never(), Some(Ok(9))));
    let resuming = on_snapshot_resuming::<HoverRequest, _, _>(&mut state, 5, |_| Some(1));
    assert!(matches!(resuming.now_or_never(), Some(Ok(5))));
    let ticket = state.completions.begin(&uri);
    let sup = on_document_superseding::<CompletionRequest, _, _>(
        &mut state,
        &uri,
        7,
        ticket,
        |_, _, _, _| 1,
    );
    assert!(matches!(sup.now_or_never(), Some(Ok(7))));
}

/// REQ-9816: a diagnostic pull is server-cancellable, so it takes no
/// second round: a change ends it with `-32802` and the client pulls
/// again. A request the client can't cancel goes on across edits.
#[test]
fn a_diagnostic_pull_never_reruns() {
    let state = crate::support::state::closed_state();
    assert_eq!(
        reruns_of::<WorkspaceDiagnosticRequest>(&state),
        Reruns::NEVER
    );
    assert_eq!(
        reruns_of::<DocumentDiagnosticRequest>(&state),
        Reruns::NEVER
    );
    assert_eq!(reruns_of::<ExecuteCommandRequest>(&state), Reruns::ALWAYS);
    assert_eq!(reruns_of::<HoverRequest>(&state), Reruns::AFTER_EDITS);
}

#[test]
fn reruns_of_respects_negotiated_semantic_tokens_server_cancellation() {
    let state = crate::support::state::closed_state();
    assert_eq!(
        reruns_of::<SemanticTokensRequest>(&state),
        Reruns::AFTER_EDITS
    );
    assert_eq!(
        reruns_of::<SemanticTokensDeltaRequest>(&state),
        Reruns::AFTER_EDITS
    );
    assert_eq!(
        reruns_of::<SemanticTokensRangeRequest>(&state),
        Reruns::AFTER_EDITS
    );
    assert_eq!(reruns_of::<DefinitionRequest>(&state), Reruns::AFTER_EDITS);

    state.client.filter().set_client(json!({
        "textDocument": {
            "semanticTokens": {
                "serverCancelSupport": true
            }
        }
    }));
    assert_eq!(reruns_of::<SemanticTokensRequest>(&state), Reruns::NEVER);
    assert_eq!(
        reruns_of::<SemanticTokensDeltaRequest>(&state),
        Reruns::NEVER
    );
    assert_eq!(
        reruns_of::<SemanticTokensRangeRequest>(&state),
        Reruns::NEVER
    );
    assert_eq!(reruns_of::<HoverRequest>(&state), Reruns::AFTER_EDITS);
    assert_eq!(reruns_of::<ExecuteCommandRequest>(&state), Reruns::ALWAYS);
}

/// REQ-8309: a diagnostics pull that met a propagated panic answers an
/// internal error naming the propagation, never the cancellation the
/// client retries; a cancelled one still answers the cancellation.
#[test]
fn a_propagated_panic_answers_an_internal_error() {
    let method = "textDocument/diagnostic";
    let cancelled = || {
        cancellation_error(
            method,
            &vlie_lsp_session::capabilities::CapabilityFilter::new(),
        )
    };
    let Err(error) = answer::<u8>(method, Err(Run::Propagated), cancelled()) else {
        panic!("a propagated panic answered a result");
    };
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert!(error.message.contains("propagated"), "{}", error.message);
    let Err(error) = answer::<u8>(method, Err(Run::Cancelled), cancelled()) else {
        panic!("a cancellation answered a result");
    };
    assert_eq!(error.code, SERVER_CANCELLED);
}

/// `on_snapshot` and `on_snapshot_prepared` rerun on document edits (with
/// `prepare` re-reading the new writer state on each turn), while an internal
/// change cancels `HoverRequest` with `-32801` and lets `ExecuteCommandRequest`
/// rerun across non-reload internal changes.
#[tokio::test(flavor = "multi_thread")]
async fn on_snapshot_and_prepared_rerun_across_edits_and_split_on_internal_change() {
    enum SnapRead {}
    impl Request for SnapRead {
        type Params = Uri;
        type Result = String;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/snapRead");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum PreparedRead {}
    impl Request for PreparedRead {
        type Params = Uri;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/preparedRead");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum CommandRead {}
    impl Request for CommandRead {
        type Params = Value;
        type Result = String;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/commandRead");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum BumpInternal {}
    impl Request for BumpInternal {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/bumpInternal");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let (snap_tx, snap_rx) = mpsc::channel();
    let (prep_tx, prep_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = mpsc::channel();

    let mut wire = Wire::serve(move |router| {
        let snap_tx = snap_tx.clone();
        let prep_tx = prep_tx.clone();
        router
            .request::<SnapRead, _>(move |state, uri| {
                let path = vlie_lsp_session::uri::to_path(&uri).unwrap();
                let file = state.workspace.vfs.lookup(&path).unwrap();
                let started = snap_tx.clone();
                on_snapshot::<HoverRequest, _, _>(state, String::new(), move |db| {
                    let text = db.lookup_file(file).unwrap().content(db).to_string();
                    if text.contains("v1") || text.contains("hold") {
                        hold_until_cancelled(db, &started);
                    }
                    text
                })
            })
            .request::<PreparedRead, _>(move |state, uri| {
                let path = vlie_lsp_session::uri::to_path(&uri).unwrap();
                let started = prep_tx.clone();
                on_snapshot_prepared::<HoverRequest, _, _, _>(state, Value::Null, move |state| {
                    let doc = state.open_document(&path).unwrap();
                    let (file, version) = (doc.file, doc.version);
                    let started = started.clone();
                    move |db| {
                        let text = db.lookup_file(file).unwrap().content(db).to_string();
                        if version == 1 {
                            hold_until_cancelled(db, &started);
                        }
                        json!({"version": version, "text": text})
                    }
                })
            })
            .request::<CommandRead, _>(move |state, _| {
                let path = std::path::PathBuf::from("/req/A.java");
                let file = state.workspace.vfs.lookup(&path).unwrap();
                let started = cmd_tx.clone();
                on_snapshot::<ExecuteCommandRequest, _, _>(state, String::new(), move |db| {
                    let text = db.lookup_file(file).unwrap().content(db).to_string();
                    if text.contains("hold") {
                        hold_until_cancelled(db, &started);
                    }
                    text
                })
            })
            .request::<BumpInternal, _>(|state, _| {
                let path = std::path::PathBuf::from("/req/A.java");
                let file = state.workspace.vfs.lookup(&path).unwrap();
                state.internal_change();
                state.set_text(
                    file,
                    &Arc::from("class A { int after_internal = 1; }"),
                    salsa::Durability::LOW,
                );
                std::future::ready(Ok(Value::Null))
            });
    });

    wire.initialize_full(json!({})).await;
    let uri = "file:///req/A.java";
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri, "languageId": "java", "version": 1, "text": "class A { int v1; }"
            }
        }),
    )
    .await;
    wire.wait_for_usage_collection().await;

    wire.send_request(1, "test/snapRead", json!(uri)).await;
    wire.send_request(2, "test/preparedRead", json!(uri)).await;
    snap_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    prep_rx.recv_timeout(Duration::from_secs(10)).unwrap();

    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": "class A { int v2; }"}]
        }),
    )
    .await;
    assert_eq!(wire.response(1).await["result"], "class A { int v2; }");
    assert_eq!(
        wire.response(2).await["result"],
        json!({"version": 2, "text": "class A { int v2; }"})
    );

    // Put the document in "hold" state and trigger a non-reload internal change:
    // HoverRequest answers -32801 while ExecuteCommandRequest reruns and succeeds.
    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 3},
            "contentChanges": [{"text": "class A { int hold; }"}]
        }),
    )
    .await;
    wire.wait_for_usage_collection().await;
    wire.send_request(3, "test/snapRead", json!(uri)).await;
    wire.send_request(5, "test/commandRead", Value::Null).await;
    snap_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    cmd_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    wire.send_request(4, "test/bumpInternal", Value::Null).await;
    assert_eq!(wire.response(4).await["result"], Value::Null);
    assert_eq!(wire.response(3).await["error"]["code"], -32801);
    assert_eq!(
        wire.response(5).await["result"],
        "class A { int after_internal = 1; }"
    );
}

/// `on_snapshot_resuming` advances through `Snapshots::next_snapshot()` on
/// edits for `HoverRequest`, and answers `-32802` when a diagnostic pull's
/// snapshots give out after an edit.
#[tokio::test(flavor = "multi_thread")]
async fn on_snapshot_resuming_advances_on_edits_and_cancels_diagnostic_pulls() {
    enum ResumeHover {}
    impl Request for ResumeHover {
        type Params = Uri;
        type Result = Vec<String>;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/resumeHover");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum ResumePull {}
    impl Request for ResumePull {
        type Params = Uri;
        type Result = String;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/resumePull");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let (hover_entered_tx, hover_entered_rx) = mpsc::channel();
    let (hover_go_tx, hover_go_rx) = mpsc::channel::<()>();
    let hover_gate = Arc::new(Mutex::new(Some((hover_entered_tx, hover_go_rx))));

    let (pull_entered_tx, pull_entered_rx) = mpsc::channel();
    let (pull_go_tx, pull_go_rx) = mpsc::channel::<()>();
    let pull_gate = Arc::new(Mutex::new(Some((pull_entered_tx, pull_go_rx))));

    let hover_gate_cl = Arc::clone(&hover_gate);
    let pull_gate_cl = Arc::clone(&pull_gate);

    let mut wire = Wire::serve(move |router| {
        let hover_gate = Arc::clone(&hover_gate_cl);
        let pull_gate = Arc::clone(&pull_gate_cl);
        router
            .request::<ResumeHover, _>(move |state, uri| {
                let path = vlie_lsp_session::uri::to_path(&uri).unwrap();
                let file = state.workspace.vfs.lookup(&path).unwrap();
                let gate = Arc::clone(&hover_gate);
                on_snapshot_resuming::<HoverRequest, _, _>(state, Vec::new(), move |snapshots| {
                    let first = snapshots.next_snapshot()?;
                    let t1 = first.lookup_file(file)?.content(&first).to_string();
                    drop(first);
                    if let Some((tx, rx)) = gate.lock().take() {
                        tx.send(()).unwrap();
                        rx.recv().unwrap();
                    }
                    let second = snapshots.next_snapshot()?;
                    let t2 = second.lookup_file(file)?.content(&second).to_string();
                    Some(vec![t1, t2])
                })
            })
            .request::<ResumePull, _>(move |state, uri| {
                let path = vlie_lsp_session::uri::to_path(&uri).unwrap();
                let file = state.workspace.vfs.lookup(&path).unwrap();
                let gate = Arc::clone(&pull_gate);
                on_snapshot_resuming::<WorkspaceDiagnosticRequest, _, _>(
                    state,
                    String::new(),
                    move |snapshots| {
                        let first = snapshots.next_snapshot()?;
                        let _ = first.lookup_file(file)?.content(&first);
                        drop(first);
                        if let Some((tx, rx)) = gate.lock().take() {
                            tx.send(()).unwrap();
                            rx.recv().unwrap();
                        }
                        let second = snapshots.next_snapshot()?;
                        Some(second.lookup_file(file)?.content(&second).to_string())
                    },
                )
            });
    });

    wire.initialize_full(json!({})).await;
    let uri = "file:///resume/A.java";
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": "class A {}"}
        }),
    )
    .await;
    wire.wait_for_usage_collection().await;

    wire.send_request(1, "test/resumeHover", json!(uri)).await;
    wire.send_request(2, "test/resumePull", json!(uri)).await;
    hover_entered_rx
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    pull_entered_rx
        .recv_timeout(Duration::from_secs(10))
        .unwrap();

    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": "class A { int edited; }"}]
        }),
    )
    .await;
    hover_go_tx.send(()).unwrap();
    pull_go_tx.send(()).unwrap();

    assert_eq!(
        wire.response(1).await["result"],
        json!(["class A {}", "class A { int edited; }"])
    );
    let pull_reply = wire.response(2).await;
    assert_eq!(pull_reply["error"]["code"], -32802, "{pull_reply}");
    assert_eq!(pull_reply["error"]["data"]["retriggerRequest"], true);
}

/// `on_document` resolves workspace files, `vlie-lib:` library documents, and
/// extracted library copies under `state.library_root`, and returns `empty`
/// when a URI points to an untracked file or non-document scheme; meanwhile
/// `on_document_to_completion` survives a workspace reload and re-resolves the
/// renumbered document.
#[tokio::test(flavor = "multi_thread")]
async fn on_document_resolves_workspace_library_extracted_copy_and_missing_fallback() {
    enum DocProbe {}
    impl Request for DocProbe {
        type Params = Uri;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/docProbe");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum LibraryUris {}
    impl Request for LibraryUris {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/libraryUris");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum DocComplete {}
    impl Request for DocComplete {
        type Params = Uri;
        type Result = String;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/docComplete");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    enum TriggerReload {}
    impl Request for TriggerReload {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/triggerReload");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let extracted_dir = tempfile::tempdir().unwrap();
    let library_root = extracted_dir.path().to_path_buf();
    let (complete_tx, complete_rx) = mpsc::channel();
    let armed = Arc::new(AtomicBool::new(true));
    let armed_cl = Arc::clone(&armed);

    let mut wire = Wire::serve(move |router| {
        router.state_mut().library_root = library_root;
        router
            .request::<DocProbe, _>(|state, uri| {
                on_document::<HoverRequest, _, _>(
                    state,
                    &uri,
                    json!({"kind": "missing"}),
                    |_, doc, text| {
                        let kind = match doc {
                            Document::Workspace(_) => "workspace",
                            Document::Library(_) => "library",
                        };
                        json!({
                            "kind": kind,
                            "nonEmpty": !text.text.is_empty(),
                            "snippet": text.text.lines().next().unwrap_or_default(),
                        })
                    },
                )
            })
            .request::<LibraryUris, _>(|state, _| {
                let db = &state.workspace.db;
                let classpath = vlie_salsa::Db::classpath(db).unwrap();
                let jar_index = classpath
                    .jars(db)
                    .iter()
                    .enumerate()
                    .find_map(|(idx, entry)| {
                        vlie_library_index::jar_class_index(db, entry.jar_id(db))
                            .class_path_for("java.lang.String")
                            .map(|_| idx as u32)
                    })
                    .expect("JDK platform holds java.lang.String");
                let archive = vlie_ide_symbol_queries::archive::archive_hex(db, jar_index).unwrap();
                let doc_path = vlie_ide_symbol_queries::archive::document_path(
                    &archive,
                    "java/lang/String",
                    vlie_core::Language::Java,
                );
                let lib_uri = vlie_lsp_session::uri::library(&doc_path);
                let extracted_path = state.library_root.join(&doc_path);
                let extracted_uri = vlie_lsp_session::uri::from_path(&extracted_path);
                std::future::ready(Ok(json!({
                    "libUri": lib_uri,
                    "extractedUri": extracted_uri,
                })))
            })
            .request::<DocComplete, _>(move |state, uri| {
                let started = complete_tx.clone();
                let armed = Arc::clone(&armed_cl);
                on_document_to_completion::<WillRenameFilesRequest, _, _>(
                    state,
                    &uri,
                    "missing".to_owned(),
                    move |db, doc, text, mapper| {
                        if armed.swap(false, Ordering::AcqRel) {
                            hold_until_cancelled(db, &started);
                        }
                        let file = doc.workspace().unwrap().file_id(db);
                        let mapped = mapper
                            .uri(file, std::path::Path::new("/fallback/Hello.java"))
                            .0;
                        format!("{mapped}:{}", text.text.trim())
                    },
                )
            })
            .request::<TriggerReload, _>(|state, _| {
                state.reload();
                std::future::ready(Ok(Value::Null))
            });
    });

    wire.initialize_full(json!({})).await;
    let ws_uri = "file:///docprobe/Hello.java";
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": ws_uri, "languageId": "java", "version": 1, "text": "class Hello {}"
            }
        }),
    )
    .await;
    wire.wait_for_usage_collection().await;

    // 1. Workspace document.
    wire.send_request(1, "test/docProbe", json!(ws_uri)).await;
    assert_eq!(
        wire.response(1).await["result"],
        json!({"kind": "workspace", "nonEmpty": true, "snippet": "class Hello {}"})
    );

    // 2 & 3. Library `vlie-lib:` URI and extracted file URI under `library_root`.
    wire.send_request(2, "test/libraryUris", Value::Null).await;
    let uris = wire.response(2).await["result"].clone();
    wire.send_request(3, "test/docProbe", uris["libUri"].clone())
        .await;
    let lib_res = wire.response(3).await["result"].clone();
    assert_eq!(lib_res["kind"], "library");
    assert_eq!(lib_res["nonEmpty"], true);

    wire.send_request(4, "test/docProbe", uris["extractedUri"].clone())
        .await;
    let ext_res = wire.response(4).await["result"].clone();
    assert_eq!(ext_res, lib_res);

    // 4. Missing workspace file and non-file/non-library scheme fall back to `empty`.
    for missing in ["file:///docprobe/Absent.java", "untitled:Scratch.java"] {
        wire.send_request(5, "test/docProbe", json!(missing)).await;
        assert_eq!(
            wire.response(5).await["result"],
            json!({"kind": "missing"}),
            "{missing}"
        );
    }

    // 5. `on_document_to_completion` survives `reload()` and resolves the new FileId.
    wire.send_request(6, "test/docComplete", json!(ws_uri))
        .await;
    complete_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    wire.send_request(7, "test/triggerReload", Value::Null)
        .await;
    assert_eq!(wire.response(7).await["result"], Value::Null);
    assert_eq!(
        wire.response(6).await["result"],
        format!("{ws_uri}:class Hello {{}}")
    );
}

/// REQ-1355: `on_document_superseding` cancels an in-flight request with
/// `-32800 RequestCancelled` when a newer request for the same document or
/// `didClose` arrives, without disturbing requests on other documents.
#[tokio::test(flavor = "multi_thread")]
async fn on_document_superseding_cancels_on_newer_request_or_did_close() {
    enum Complete {}
    impl Request for Complete {
        type Params = Value;
        type Result = String;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/complete");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let (entered_tx, entered_rx) = mpsc::channel::<i64>();
    let mut wire = Wire::serve(move |router| {
        router.request::<Complete, _>(move |state, params| {
            let uri = Uri(params["uri"].as_str().unwrap().to_owned());
            let hold = params["hold"].as_bool().unwrap_or(false);
            let tag = params["tag"].as_i64().unwrap_or(0);
            let ticket = state.completions.begin(&uri);
            let entered = entered_tx.clone();
            on_document_superseding::<CompletionRequest, _, _>(
                state,
                &uri,
                "empty".to_owned(),
                ticket,
                move |_, _, text, cancel| {
                    if hold {
                        entered.send(tag).unwrap();
                        let deadline = std::time::Instant::now() + Duration::from_secs(15);
                        while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    }
                    format!("{tag}:{}", text.text)
                },
            )
        });
    });

    wire.initialize_full(json!({})).await;
    let uri_a = "file:///sup/A.java";
    let uri_b = "file:///sup/B.java";
    for (uri, text) in [(uri_a, "class A {}"), (uri_b, "class B {}")] {
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": text}}),
        )
        .await;
    }
    wire.wait_for_usage_collection().await;

    // Start held request #1 on A.java.
    wire.send_request(
        1,
        "test/complete",
        json!({"uri": uri_a, "hold": true, "tag": 1}),
    )
    .await;
    assert_eq!(entered_rx.recv_timeout(Duration::from_secs(10)).unwrap(), 1);

    // Request #2 on B.java finishes without superseding request #1 on A.java.
    wire.send_request(
        2,
        "test/complete",
        json!({"uri": uri_b, "hold": false, "tag": 2}),
    )
    .await;
    assert_eq!(wire.response(2).await["result"], "2:class B {}");

    // Newer request #3 on A.java supersedes #1 with -32800 and succeeds itself.
    wire.send_request(
        3,
        "test/complete",
        json!({"uri": uri_a, "hold": false, "tag": 3}),
    )
    .await;
    assert_eq!(wire.response(1).await["error"]["code"], -32800);
    assert_eq!(wire.response(3).await["result"], "3:class A {}");

    // Start held request #4 on A.java and close A.java -> #4 answers -32800.
    wire.send_request(
        4,
        "test/complete",
        json!({"uri": uri_a, "hold": true, "tag": 4}),
    )
    .await;
    assert_eq!(entered_rx.recv_timeout(Duration::from_secs(10)).unwrap(), 4);
    wire.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri_a}}),
    )
    .await;
    assert_eq!(wire.response(4).await["error"]["code"], -32800);
}
