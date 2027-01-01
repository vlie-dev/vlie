// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;
use gen_lsp_types::Uri;
use rustc_hash::FxHashMap;
use vlie_core::FileId;
use vlie_lsp_session::{uri, router::Router};
use vlie_lsp_delivery::{Mode, internal_error_lines, log_internal_errors, sources};
use vlie_lsp_session::delivery::{renumber, schedule};
use vlie_lsp_session::diagnostics::file_diagnostics;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_tests::report;
use vlie_salsa::Db as _;

#[tokio::test]
async fn review_sync_debounce_owns_one_resettable_timer() {
    let mut state = vlie_lsp_tests::state::closed_state();
    schedule(&mut state);
    let sender = state.delivery.probe().debounce_reset.as_ref().unwrap().clone();
    for _ in 0..100 {
        schedule(&mut state);
    }
    assert!(sender.same_channel(state.delivery.probe().debounce_reset.as_ref().unwrap()));
    assert_eq!(*sender.borrow(), state.delivery.probe().generation);
}

#[tokio::test]
async fn internal_errors_for_both_languages_reach_the_client_log() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    let (server, client) =
        vlie_lsp_session::transport::Session::new(|client| Router::new((), client.filter().clone()));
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
#[test]
fn a_renumbered_document_keeps_its_last_publish() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let (open, other, new) = (FileId::new(3), FileId::new(4), FileId::new(0));
    state.delivery.probe().published.insert(open, "open".to_owned());
    state.delivery.probe().published.insert(other, "other".to_owned());
    state.delivery.last_active = Some(open);
    state
        .delivery.probe()
        .prior_diagnostics
        .insert(open, Uri::from("file:///A.java"));
    state.delivery.probe().closed.push_back(other);
    renumber(&mut state, &[(open, new)]);
    assert_eq!(state.delivery.last_active, Some(new));
    assert!(state.delivery.probe().prior_diagnostics.contains_key(&new));
    assert!(state.delivery.probe().closed.is_empty());
    assert_eq!(
        *state.delivery.probe().published,
        FxHashMap::from_iter([(new, "open".to_owned())])
    );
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
        *state.delivery.probe().mode = Mode::Pull;
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        state.workspace.db.set_parse_observations(
            vlie_salsa::FullParseObservations::with_elapsed(|_| Duration::from_secs(6)),
        );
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
        state.client.filter().set_client(serde_json::json!({
            "workspace": {"semanticTokens": {"refreshSupport": true}}
        }));
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        state.workspace.db = vlie_salsa::VlieDatabase::with_logs(logs.clone());
        *state.delivery.probe().mode = mode;

        let doc_uri = uri::from_path(Path::new(path));
        let language_id: LanguageKind =
            serde_json::from_value(serde_json::json!(lang)).unwrap();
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
            state.delivery.probe().generation, 0,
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
        assert!(state.delivery.probe().published.is_empty());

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
            state.delivery.probe().generation, 1,
            "didChange must arm the edit debounce ({mode:?})"
        );
    }
}
