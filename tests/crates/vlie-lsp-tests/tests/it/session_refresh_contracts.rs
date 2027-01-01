// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use gen_lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    LanguageKind, Position, Range, TextDocumentContentChangeEvent,
    TextDocumentContentChangePartial, TextDocumentContentChangeWholeDocument,
    TextDocumentIdentifier, TextDocumentItem, VersionedTextDocumentIdentifier,
};
use serde_json::json;
use vlie_salsa::AvailabilityLevel;

use vlie_lsp_delivery::refresh::{Cause, Feature};
use vlie_lsp_session::refresh::take_due;
use vlie_lsp_session::server::ServerState;

fn open(state: &mut ServerState, path: &str, language: &'static str, text: &str) {
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: vlie_lsp_session::uri::from_path(Path::new(path)),
            language_id: LanguageKind::from(language),
            version: 1,
            text: text.to_owned(),
        },
    });
}

fn change(
    state: &mut ServerState,
    path: &str,
    version: i32,
    change: TextDocumentContentChangeEvent,
) {
    state.did_change(DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier {
                uri: vlie_lsp_session::uri::from_path(Path::new(path)),
            },
            version,
        },
        content_changes: vec![change],
    });
}

fn replace(state: &mut ServerState, path: &str, version: i32, text: &str) {
    change(
        state,
        path,
        version,
        TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
            TextDocumentContentChangeWholeDocument {
                text: text.to_owned(),
            },
        ),
    );
}

/// The features waiting for a refresh that a level's rise stales.
fn level_features(state: &ServerState) -> Vec<Feature> {
    state
        .refresh
        .pending()
        .iter()
        .copied()
        .filter(|feature| Cause::LevelReached.stales().contains(feature))
        .collect()
}

/// REQ-1383: the first open document raises the level, which stales the
/// tokens and the pulled diagnostics a client holds; a later one opens
/// at the level already reached, in Java and Kotlin.
#[tokio::test]
async fn a_reached_level_stales_tokens_and_pulled_diagnostics_once() {
    let documents = [
        ("/w/A.java", "java", "class A {}\n"),
        ("/w/B.kt", "kotlin", "class B\n"),
    ];
    for first in [0, 1] {
        let mut state = vlie_lsp_tests::state::closed_state();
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
            level_features(&state),
            [Feature::Diagnostics, Feature::SemanticTokens],
            "{path}"
        );
        let _ = vlie_lsp_session::refresh::take_due(&mut state);
        state.open_files_parsed();
        assert_eq!(level_features(&state), [], "{path}");
        let (path, language, text) = documents[1 - first];
        open(&mut state, path, language, text);
        assert_eq!(
            state.workspace.db.availability(),
            AvailabilityLevel::OpenFilesParsed
        );
    }
}

/// REQ-9927: only a feature which can receive declaration refreshes
/// keeps declaration hashes. Folding-only and push-diagnostic clients
/// still receive their other updates.
#[tokio::test]
async fn declaration_tracking_follows_refresh_capabilities() {
    let clients = [
        (
            json!({"workspace": {"foldingRange": {"refreshSupport": true}}}),
            false,
        ),
        (
            json!({"workspace": {"diagnostics": {"refreshSupport": true}}}),
            false,
        ),
        (
            json!({"textDocument": {"diagnostic": {}}, "workspace": {"diagnostics": {"refreshSupport": true}}}),
            true,
        ),
        (
            json!({"workspace": {"semanticTokens": {"refreshSupport": true}}}),
            true,
        ),
        (
            json!({"workspace": {"inlayHint": {"refreshSupport": true}}}),
            true,
        ),
        (
            json!({"workspace": {"inlineValue": {"refreshSupport": true}}}),
            true,
        ),
        (
            json!({"workspace": {"codeLens": {"refreshSupport": true}}}),
            true,
        ),
    ];
    for (path, language, before, after) in [
        ("/w/A.java", "java", "class A {}", "class A { int n; }"),
        ("/w/A.kt", "kotlin", "class A {}", "class A { val n = 1 }"),
    ] {
        for (capabilities, expected) in &clients {
            let mut state = vlie_lsp_tests::state::closed_state();
            state.client.filter().set_client(capabilities.clone());
            state
                .delivery
                .configure(state.client.filter(), state.encoding);
            open(&mut state, path, language, before);
            assert_eq!(
                state.refresh.tracks_declarations(),
                *expected,
                "{language}: {capabilities}"
            );
            take_due(&mut state);
            replace(&mut state, path, 2, after);
            assert_eq!(
                !state.refresh.pending_declarations().is_empty(),
                *expected,
                "{language}: {capabilities}"
            );
            assert!(!state.refresh.pending().contains(&Feature::SemanticTokens));
            let due = take_due(&mut state);
            assert_eq!(
                due.contains(&Feature::SemanticTokens),
                *expected,
                "{language}: {capabilities}"
            );
        }
    }
}

/// REQ-9883, REQ-9927: a client that supports refresh still gets its
/// syntax answer without synchronous declaration hashing. At the end
/// of the window only a changed declaration stales semantic tokens.
#[tokio::test]
async fn declaration_refresh_checks_wait_for_the_window() {
    use vlie_ide_symbol_queries::document::SyntaxDocument;
    use vlie_lsp_session::idle::test_utils::log_queries;

    for (path, language, original, declared) in [
        (
            "/w/A.java",
            "java",
            "class A {\n    int f() {\n        return 1;\n    }\n}\n",
            "class A {\n    int f() {\n         return 1;\n    }\n    int n;\n}\n",
        ),
        (
            "/w/A.kt",
            "kotlin",
            "class A {\n    fun f(): Int {\n        return 1\n    }\n}\n",
            "class A {\n    fun f(): Int {\n         return 1\n    }\n    val n = 1\n}\n",
        ),
    ] {
        let mut state = vlie_lsp_tests::state::closed_state();
        state.client.filter().set_client(json!({
            "textDocument": {"diagnostic": {}},
            "workspace": {"semanticTokens": {"refreshSupport": true}}
        }));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        let logs = log_queries(&mut state);
        let hash_runs = || {
            let events = logs.lock().replace(Vec::new()).unwrap();
            events
                .iter()
                .filter(|event| event.contains("file_declaration_hash("))
                .count()
        };
        open(&mut state, path, language, original);
        assert_eq!(hash_runs(), 1, "{language}: open establishes the baseline");
        let file = state.open[Path::new(path)].file;
        let source = state.workspace.db.lookup_file(file).unwrap();
        let document = SyntaxDocument::File(source);
        let initial_folds = vlie_ide_symbol_queries::folding_ranges(&state.workspace.db, &document);
        assert_eq!(initial_folds.len(), 2, "{language}");
        take_due(&mut state);

        let at = Position::new(2, 0);
        change(
            &mut state,
            path,
            2,
            TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
                TextDocumentContentChangePartial::new(Range::new(at, at), None, " ".to_owned()),
            ),
        );
        let folds = vlie_ide_symbol_queries::folding_ranges(&state.workspace.db, &document);
        assert_eq!(folds.len(), initial_folds.len(), "{language}");
        for (old, new) in initial_folds.iter().zip(&folds) {
            assert_eq!(old.range.end() + rowan::TextSize::from(1), new.range.end());
        }
        assert_eq!(
            hash_runs(),
            0,
            "{language}: body keystroke hashed declarations"
        );
        assert_eq!(state.refresh.pending_declarations().len(), 1);
        let due = take_due(&mut state);
        assert!(
            !due.contains(&Feature::SemanticTokens),
            "{language}: {due:?}"
        );
        assert_eq!(hash_runs(), 1, "{language}: the deferred body comparison");
        assert!(state.refresh.pending_declarations().is_empty());

        replace(&mut state, path, 3, declared);
        // A save and a duplicate open during the window must not
        // compare repeatedly or overwrite the baseline of the edit.
        vlie_lsp_session::delivery::did_save(&mut state, file);
        open(&mut state, path, language, declared);
        assert_eq!(
            hash_runs(),
            0,
            "{language}: declarations hashed before the window ended"
        );
        assert_eq!(state.refresh.pending_declarations().len(), 1);
        let due = take_due(&mut state);
        assert_eq!(
            due.iter()
                .filter(|&&feature| feature == Feature::SemanticTokens)
                .count(),
            1,
            "{language}: {due:?}"
        );
        assert_eq!(hash_runs(), 1, "{language}: one declaration comparison");
        assert!(state.refresh.pending_declarations().is_empty());

        replace(&mut state, path, 4, original);
        assert_eq!(state.refresh.pending_declarations().len(), 1);
        state.reload();
        assert!(
            state.refresh.pending_declarations().is_empty(),
            "{language}: stale file ID"
        );
        assert!(!state.refresh.tracks_declarations());
    }
}

/// REQ-9927: saving and closing a declaration before the refresh
/// window ends still refreshes dependent documents, and the closed
/// file leaves no hash or pending file ID in the dispatcher.
#[tokio::test]
async fn closing_a_saved_declaration_preserves_its_refresh() {
    for (name, language, original, changed) in [
        ("A.java", "java", "class A {}", "class A { int n; }"),
        ("A.kt", "kotlin", "class A {}", "class A { val n = 1 }"),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(name);
        std::fs::write(&path, original).unwrap();
        let path = path.to_str().unwrap();
        let mut state = vlie_lsp_tests::state::closed_state();
        state.client.filter().set_client(json!({
            "textDocument": {"diagnostic": {}},
            "workspace": {"semanticTokens": {"refreshSupport": true}}
        }));
        state
            .delivery
            .configure(state.client.filter(), state.encoding);
        open(&mut state, path, language, original);
        take_due(&mut state);
        let file = state.open[Path::new(path)].file;
        replace(&mut state, path, 2, changed);
        std::fs::write(path, changed).unwrap();
        vlie_lsp_session::delivery::did_save(&mut state, file);
        assert!(state.refresh.pending_declarations().contains(&file));
        state.did_close(DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier {
                uri: vlie_lsp_session::uri::from_path(Path::new(path)),
            },
        });
        assert!(
            state.refresh.pending_declarations().is_empty(),
            "{language}"
        );
        assert!(!state.refresh.tracks_declarations(), "{language}");
        assert!(
            take_due(&mut state).contains(&Feature::SemanticTokens),
            "{language}"
        );
    }
}
