// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use std::time::Duration;
use vlie_lsp_delivery::{Mode, internal_error_lines, log_internal_errors, sources};
use vlie_lsp_session::delivery::{renumber, schedule};
use vlie_lsp_session::diagnostics::file_diagnostics;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::{router::Router, uri};
use vlie_lsp_tests::report;
use vlie_salsa::Db as _;
use vlie_test_mocks::database_with_logs;

#[tokio::test]
async fn review_sync_debounce_owns_one_resettable_timer() {
    let mut state = vlie_lsp_tests::state::closed_state();
    schedule(&mut state);
    let sender = state.delivery.debounce_reset().unwrap().clone();
    for _ in 0..100 {
        schedule(&mut state);
    }
    assert!(sender.same_channel(state.delivery.debounce_reset().unwrap()));
    assert_eq!(*sender.borrow(), state.delivery.generation());
}

#[tokio::test]
async fn internal_errors_for_both_languages_reach_the_client_log() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    let (server, client) = vlie_lsp_session::transport::Session::new(|client| {
        Router::new((), client.filter().clone())
    });
    let mut errors = report(2);
    for (item, code) in errors.items.iter_mut().zip(["J90001", "K90001"]) {
        item.code = Some(gen_lsp_types::Code::String(code.into()));
        item.message = gen_lsp_types::Message::String(format!("failure {code}"));
    }
    log_internal_errors(&client, &Uri::from("file:///input"), &errors);
    // A final notification marks the end even when no error was logged.
    vlie_lsp_session::window::log_error(&client, "done");
    let (pipe, peer) = tokio::io::duplex(4096);
    let (read, write) = tokio::io::split(pipe);
    let mut reader = BufReader::new(peer);
    let read_messages = async {
        for code in ["J90001", "K90001"] {
            let mut header = String::new();
            reader.read_line(&mut header).await.unwrap();
            let size = header
                .trim()
                .strip_prefix("Content-Length: ")
                .unwrap()
                .parse::<usize>()
                .unwrap();
            header.clear();
            reader.read_line(&mut header).await.unwrap();
            let mut body = vec![0; size];
            tokio::io::AsyncReadExt::read_exact(&mut reader, &mut body)
                .await
                .unwrap();
            let message: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(message["method"], "window/logMessage");
            assert_eq!(
                message["params"]["message"],
                format!("file:///input: failure {code}")
            );
        }
    };
    tokio::select! {
        result = server.run(futures::io::BufReader::new(read.compat()), write.compat_write()) => panic!("{result:?}"),
        () = read_messages => {}
    }
}

/// A reload's new file ids keep the open documents' last publishes, so a
/// close still clears them, and drop every other file's.
#[tokio::test]
async fn a_renumbered_document_keeps_its_last_publish() {
    use std::path::Path;
    use vlie_lsp_delivery::WorkingSetView;
    use vlie_lsp_delivery::push::ComputedReport;
    use vlie_lsp_session::delivery::push::publish_computed;
    use vlie_lsp_session::server::OpenDocument;
    use vlie_vfs::FileLanguage;

    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let path_a = Path::new("/A.java");
    let path_b = Path::new("/B.java");
    let open = state.workspace.vfs.intern_file(path_a, FileLanguage::Java);
    let other = state.workspace.vfs.intern_file(path_b, FileLanguage::Java);
    let new = state
        .workspace
        .vfs
        .intern_file(Path::new("/renumbered/A.java"), FileLanguage::Java);
    let uri_a = uri::from_path(path_a);
    let uri_b = uri::from_path(path_b);
    state.open.insert(
        path_a.to_owned(),
        OpenDocument {
            file: open,
            version: 1,
        },
    );
    state.delivery.remember_opened(&state.workspace.db, open);
    let held_a = report(1);
    let held_b = report(2);
    publish_computed(
        &mut state,
        vec![
            ComputedReport {
                file: open,
                uri: uri_a.clone(),
                version: Some(1),
                report: held_a.clone(),
            },
            ComputedReport {
                file: other,
                uri: uri_b.clone(),
                version: None,
                report: held_b.clone(),
            },
        ],
    );
    for expected in [&uri_a, &uri_b] {
        let sent = wire
            .until(|message| message["method"] == "textDocument/publishDiagnostics")
            .await;
        assert_eq!(sent["params"]["uri"], expected.0);
    }
    state.delivery.queue_closed(&state.open);
    renumber(&mut state, &[(open, new)]);
    state.open.get_mut(path_a).unwrap().file = new;
    assert_eq!(state.delivery.last_active, Some(new));
    assert_eq!(
        state.delivery.retained_paths().collect::<Vec<_>>(),
        [path_a.to_owned()]
    );
    let view = WorkingSetView {
        sets: &state.workspace.working_sets,
        db: &state.workspace.db,
        vfs: &state.workspace.vfs,
    };
    assert!(state.delivery.closed_targets(&state.open, &view).is_empty());
    let cleared = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["uri"], uri_b.0);
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));

    // The renumbered open file's result still deduplicates. The old closed
    // file's result was forgotten, so an identical computation is sent.
    publish_computed(
        &mut state,
        vec![
            ComputedReport {
                file: new,
                uri: uri_a,
                version: Some(1),
                report: held_a,
            },
            ComputedReport {
                file: other,
                uri: uri_b.clone(),
                version: None,
                report: held_b,
            },
        ],
    );
    let sent = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(sent["params"]["uri"], uri_b.0);
    assert_eq!(sent["params"]["diagnostics"].as_array().unwrap().len(), 2);
}

/// REQ-9822: an internal error, `J90001` or `K90001`, is logged, and no
/// other diagnostic is.
#[test]
fn internal_errors_are_logged() {
    let mut report = report(4);
    for (item, code) in report.items.iter_mut().zip(["J90001", "J90002", "K90001"]) {
        item.code = Some(gen_lsp_types::Code::String(code.into()));
        item.message = gen_lsp_types::Message::String(format!("failure {code}"));
    }
    let uri = Uri::from("file:///A.kt");
    let lines: Vec<_> = internal_error_lines(&uri, &report).collect();
    assert_eq!(
        lines,
        [
            "file:///A.kt: failure J90001",
            "file:///A.kt: failure K90001"
        ]
    );
}

async fn wait_for_snapshots(state: &ServerState) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("background job snapshots settled");
}

#[tokio::test]
async fn pull_after_slow_warm_keeps_syntax_cap() {
    for (path, language_id, text) in [
        (
            "/w/A.java",
            gen_lsp_types::LanguageKind::Java,
            "class A { int n = true; }",
        ),
        (
            "/w/A.kt",
            gen_lsp_types::LanguageKind::from("kotlin"),
            "val n: Int = true",
        ),
    ] {
        let mut state = vlie_lsp_tests::state::closed_state();
        state.client.filter().set_client(serde_json::json!({
            "textDocument": {"diagnostic": {}}
        }));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        assert_eq!(state.delivery.mode(), Mode::Pull);
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        state
            .workspace
            .db
            .set_parse_observations(vlie_salsa::FullParseObservations::with_elapsed(|_| {
                Duration::from_secs(6)
            }));
        let doc_uri = uri::from_path(std::path::Path::new(path));
        state.did_open(gen_lsp_types::DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: doc_uri,
                language_id,
                version: 1,
                text: text.to_owned(),
            },
        });
        wait_for_snapshots(&state).await;
        let id = state
            .workspace
            .vfs
            .lookup(std::path::Path::new(path))
            .unwrap();
        let views = sources(&state.workspace.db, &state.workspace.vfs.ids_of(id)).unwrap();
        assert!(
            state
                .workspace
                .db
                .full_parse_observations()
                .is_slow(id, views[0].content_hash(&state.workspace.db))
        );
        assert!(
            file_diagnostics(
                &state.workspace.db,
                &views,
                state.delivery.rendering,
                &state.uri_mapper(),
            )
            .items
            .is_empty(),
            "{path}"
        );
    }
}

/// REQ-8797, REQ-9858: `didOpen` computes diagnostics immediately without
/// arming the 200 ms edit debounce in both push and pull modes, whereas
/// `didChange` schedules the debounce.
#[tokio::test]
async fn did_open_bypasses_debounce_in_push_and_pull_modes() {
    use parking_lot::Mutex;
    use std::path::Path;
    use std::sync::Arc;

    use gen_lsp_types::{
        DidChangeTextDocumentParams, DidOpenTextDocumentParams, LanguageKind,
        TextDocumentContentChangeEvent, TextDocumentContentChangeWholeDocument,
        TextDocumentIdentifier, TextDocumentItem, VersionedTextDocumentIdentifier,
    };

    for (mode, path, lang, text) in [
        (Mode::Push, "/w/A.java", "java", "class A {}\n"),
        (Mode::Pull, "/w/A.kt", "kotlin", "class A\n"),
    ] {
        let mut state = vlie_lsp_tests::state::closed_state();
        let mut capabilities = serde_json::json!({
            "workspace": {"semanticTokens": {"refreshSupport": true}}
        });
        if mode == Mode::Pull {
            capabilities["textDocument"] = serde_json::json!({"diagnostic": {}});
        }
        state.client.filter().set_client(capabilities);
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        state.workspace.db = database_with_logs(logs.clone());
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        assert_eq!(state.delivery.mode(), mode);

        let doc_uri = uri::from_path(Path::new(path));
        let language_id: LanguageKind = serde_json::from_value(serde_json::json!(lang)).unwrap();
        assert_eq!(state.workspace.jobs.started("publish"), 0);
        assert_eq!(state.workspace.jobs.started("warm"), 0);
        state.did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: doc_uri.clone(),
                language_id,
                version: 1,
                text: text.to_owned(),
            },
        });
        assert_eq!(
            state.delivery.generation(),
            0,
            "didOpen must not schedule the edit debounce ({mode:?})"
        );
        let (expected_publish, expected_warm) = match mode {
            Mode::Push => (1, 0),
            Mode::Pull => (0, 1),
        };
        assert_eq!(
            state.workspace.jobs.started("publish"),
            expected_publish,
            "didOpen must start the expected publish job ({mode:?})"
        );
        assert_eq!(
            state.workspace.jobs.started("warm"),
            expected_warm,
            "didOpen must start the expected warm job ({mode:?})"
        );
        assert!(state.refresh.tracks_declarations());

        wait_for_snapshots(&state).await;
        let ran = logs.lock().take().unwrap();
        assert!(
            ran.iter()
                .any(|event| event.contains("syntax_diagnostics(")),
            "didOpen must execute diagnostics queries before any pull ({mode:?}): {ran:?}"
        );
        assert_eq!(state.delivery.retained_paths().count(), 0);
        // No result has been recorded before delivery. The empty report for
        // this open file must still be sent on the first successful delivery.
        let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
        let previous = std::mem::replace(&mut state.client, client);
        let file = state.open_document(Path::new(path)).unwrap().file;
        vlie_lsp_session::delivery::push::publish_computed(
            &mut state,
            vec![vlie_lsp_delivery::push::ComputedReport {
                file,
                uri: doc_uri.clone(),
                version: Some(1),
                report: vlie_lsp_protocol::diagnostics::FileReport::empty(),
            }],
        );
        let first = wire
            .until(|message| message["method"] == "textDocument/publishDiagnostics")
            .await;
        assert_eq!(first["params"]["diagnostics"], serde_json::json!([]));
        state.client = previous;

        state.did_change(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                text_document_identifier: TextDocumentIdentifier { uri: doc_uri },
                version: 2,
            },
            content_changes: vec![
                TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                    TextDocumentContentChangeWholeDocument {
                        text: format!("{text}\n"),
                    },
                ),
            ],
        });
        assert_eq!(
            state.delivery.generation(),
            1,
            "didChange must arm the edit debounce ({mode:?})"
        );
    }
}
