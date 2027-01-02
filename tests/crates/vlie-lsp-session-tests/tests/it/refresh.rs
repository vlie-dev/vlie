// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use crate::support::state::take_due;
use gen_lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, LanguageKind,
    TextDocumentContentChangeEvent, TextDocumentContentChangeWholeDocument, TextDocumentIdentifier,
    TextDocumentItem, VersionedTextDocumentIdentifier,
};
use serde_json::json;
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use vlie_lsp_delivery::Mode;
use vlie_lsp_delivery::refresh::{Cause, Feature, RefreshDue, Requested};
use vlie_lsp_session::refresh::{
    document_changed, document_closed, document_opened, register, request,
};
use vlie_lsp_session::router::Router;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::uri;
use vlie_salsa::{AvailabilityLevel, VfsChange, apply_vfs_changes};

fn open(state: &mut ServerState, path: &str, language: &'static str, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri::from_path(Path::new(path)),
            language_id: LanguageKind::from(language),
            version: 1,
            text: text.to_owned(),
        },
    });
}

fn edit(state: &mut ServerState, path: &str, text: &str) {
    let path_ref = Path::new(path);
    let version = state.open_document(path_ref).unwrap().version + 1;
    let change = TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        TextDocumentContentChangeWholeDocument {
            text: text.to_owned(),
        },
    );
    state.did_change(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier {
                uri: uri::from_path(path_ref),
            },
            version,
        },
        content_changes: vec![change],
    });
}

fn level_features(state: &mut ServerState) -> Vec<Feature> {
    take_due(state)
        .into_iter()
        .filter(|feature| Cause::LevelReached.stales().contains(feature))
        .collect()
}

#[tokio::test]
async fn a_reached_level_stales_tokens_and_pulled_diagnostics_once() {
    let documents = [
        ("/w/A.java", "java", "class A {}\n"),
        ("/w/B.kt", "kotlin", "class B\n"),
    ];
    for first in [0, 1] {
        let mut state = crate::support::state::closed_state();
        assert_eq!(
            state.workspace.db.availability(),
            AvailabilityLevel::Lexical
        );
        let (path, language, text) = documents[first];
        open(&mut state, path, language, text);
        assert_eq!(
            state.workspace.db.availability(),
            AvailabilityLevel::OpenFilesParsed
        );
        assert_eq!(
            level_features(&mut state),
            [Feature::Diagnostics, Feature::SemanticTokens],
            "{path}"
        );
        state.open_files_parsed();
        assert_eq!(level_features(&mut state), [], "{path}");
        let (path, language, text) = documents[1 - first];
        open(&mut state, path, language, text);
        assert_eq!(
            state.workspace.db.availability(),
            AvailabilityLevel::OpenFilesParsed
        );
    }
}

#[tokio::test]
async fn request_and_take_due_coalesce_causes_and_gate_diagnostics_on_pull_mode() {
    for mode in [Mode::Push, Mode::Pull] {
        let mut state = crate::support::state::closed_state();
        let mut caps = json!({
            "workspace": {
                "diagnostics": {"refreshSupport": true},
                "semanticTokens": {"refreshSupport": true},
                "foldingRange": {"refreshSupport": false},
                "inlayHint": {"refreshSupport": true},
                "inlineValue": {"refreshSupport": false},
                "codeLens": {"refreshSupport": true}
            }
        });
        if mode == Mode::Pull {
            caps["textDocument"] = json!({"diagnostic": {}});
        }
        state.client.filter().set_client(caps);
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        assert_eq!(state.delivery.mode(), mode);

        request(&mut state, Cause::InlayHintSettingsChanged);
        request(&mut state, Cause::UsagesCollected);
        request(&mut state, Cause::DocumentPoisoned);
        request(&mut state, Cause::InlayHintSettingsChanged);
        assert_eq!(
            take_due(&mut state),
            [
                Feature::InlayHints,
                Feature::CodeLenses,
                Feature::Diagnostics
            ]
        );
        assert!(take_due(&mut state).is_empty());

        let m = state.delivery.mode();
        assert_eq!(
            Feature::Diagnostics.supported(&state.client, m),
            mode == Mode::Pull
        );
        assert!(Feature::SemanticTokens.supported(&state.client, m));
        assert!(!Feature::FoldingRanges.supported(&state.client, m));
        assert!(Feature::InlayHints.supported(&state.client, m));
        assert!(!Feature::InlineValues.supported(&state.client, m));
        assert!(Feature::CodeLenses.supported(&state.client, m));
    }
}

#[tokio::test]
async fn declaration_hashes_compare_at_window_end_and_across_close_in_java_and_kotlin() {
    for (path, lang, v1, body_edit, decl_edit) in [
        (
            "/w/Decl.java",
            "java",
            "class Decl { int calc() { return 1; } }\n",
            "class Decl { int calc() { return 2; } }\n",
            "class Decl { long calc() { return 2L; } }\n",
        ),
        (
            "/w/Decl.kt",
            "kotlin",
            "class Decl { fun calc(): Int { return 1 } }\n",
            "class Decl { fun calc(): Int { return 2 } }\n",
            "class Decl { fun calc(): Long { return 2L } }\n",
        ),
    ] {
        let mut state = crate::support::state::closed_state();
        state.client.filter().set_client(json!({
            "textDocument": {"diagnostic": {}},
            "workspace": {
                "diagnostics": {"refreshSupport": true},
                "semanticTokens": {"refreshSupport": true},
                "inlayHint": {"refreshSupport": true},
                "inlineValue": {"refreshSupport": true},
                "codeLens": {"refreshSupport": true}
            }
        }));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);

        open(&mut state, path, lang, v1);
        let file = state.open_document(Path::new(path)).unwrap().file;
        let _ = take_due(&mut state);

        // Duplicate `document_opened` preserves baseline and causes no spurious declaration diff.
        document_opened(&mut state, file);
        assert_eq!(take_due(&mut state), [Feature::InlineValues]);

        edit(&mut state, path, body_edit);
        assert_eq!(take_due(&mut state), [Feature::InlineValues]);

        edit(&mut state, path, decl_edit);
        edit(&mut state, path, body_edit);
        assert_eq!(take_due(&mut state), [Feature::InlineValues]);

        edit(&mut state, path, decl_edit);
        let due = take_due(&mut state);
        for expected in Cause::DeclarationsChanged.stales() {
            assert!(due.contains(expected), "{path}: missing {expected:?}");
        }

        // Declaration change persisted before `document_closed` preserves `DeclarationsChanged`.
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(
                file,
                Arc::from(v1),
                salsa::Durability::LOW,
            )],
        );
        document_changed(&mut state, file);
        state.open.remove(Path::new(path));
        document_closed(&mut state, file);
        let closed_due = take_due(&mut state);
        assert!(closed_due.contains(&Feature::Diagnostics));
        assert!(closed_due.contains(&Feature::CodeLenses));
    }
}

#[tokio::test]
async fn registered_refresh_loop_sends_only_capability_and_mode_supported_requests() {
    for (mode, expected_methods) in [
        (
            Mode::Pull,
            vec![
                "workspace/diagnostic/refresh",
                "workspace/semanticTokens/refresh",
                "workspace/inlayHint/refresh",
                "workspace/codeLens/refresh",
            ],
        ),
        (
            Mode::Push,
            vec![
                "workspace/semanticTokens/refresh",
                "workspace/inlayHint/refresh",
                "workspace/codeLens/refresh",
            ],
        ),
    ] {
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (session, client) = vlie_lsp_session::transport::Session::new(move |client| {
            let mut caps = json!({
                "workspace": {
                    "diagnostics": {"refreshSupport": true},
                    "semanticTokens": {"refreshSupport": true},
                    "foldingRange": {"refreshSupport": false},
                    "inlayHint": {"refreshSupport": true},
                    "inlineValue": {"refreshSupport": false},
                    "codeLens": {"refreshSupport": true}
                }
            });
            if mode == Mode::Pull {
                caps["textDocument"] = json!({"diagnostic": {}});
            }
            client.filter().set_client(caps);
            let filter = client.filter().clone();
            let mut state = ServerState::new(client);
            state
                .delivery
                .configure(state.client.filter(), state.encoding);
            let mut router = Router::new(state, filter);
            register(&mut router);
            router.event::<bool>(|state, _| {
                vlie_lsp_session::window::log_info(&state.client, "refresh-barrier");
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
        let mut wire = crate::support::wire::Wire::over(client_io);

        client.emit(Requested(Cause::Indexed)).unwrap();
        client.emit(RefreshDue).unwrap();

        let mut received = Vec::new();
        for _ in 0..expected_methods.len() {
            let req = wire
                .until(|m| m.get("id").is_some() && m.get("method").is_some())
                .await;
            let method = req["method"].as_str().unwrap().to_owned();
            wire.send(json!({"jsonrpc": "2.0", "id": req["id"], "result": null}))
                .await;
            received.push(method);
        }
        client.emit(true).unwrap();
        wire.until(|m| m["params"]["message"] == "refresh-barrier")
            .await;

        assert_eq!(received, expected_methods, "{mode:?}");
        assert!(!wire.seen().iter().any(|m| {
            m["method"] == "workspace/foldingRange/refresh"
                || m["method"] == "workspace/inlineValue/refresh"
                || (mode == Mode::Push && m["method"] == "workspace/diagnostic/refresh")
        }));
        drop(wire);
        let _ = server_task.await;
    }
}
