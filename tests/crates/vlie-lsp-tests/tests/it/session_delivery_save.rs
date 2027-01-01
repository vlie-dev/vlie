// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_delivery::declarations::declaration_hash;
use vlie_lsp_session::delivery::documents::republished_on_save;
use vlie_lsp_session::uri;

fn open(state: &mut ServerState, path: &str, text: &str) -> FileId {
    state.did_open(gen_lsp_types::DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: uri::from_path(std::path::Path::new(path)),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: text.to_owned(),
        },
    });
    state
        .open_document(std::path::Path::new(path))
        .unwrap()
        .file
}

fn edit(state: &mut ServerState, path: &str, text: &str) {
    let path = std::path::Path::new(path);
    let version = state.open_document(path).unwrap().version + 1;
    state.did_change(gen_lsp_types::DidChangeTextDocumentParams {
        text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
            text_document_identifier: gen_lsp_types::TextDocumentIdentifier {
                uri: uri::from_path(path),
            },
            version,
        },
        content_changes: vec![gen_lsp_types::TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
            gen_lsp_types::TextDocumentContentChangeWholeDocument {
                text: text.to_owned(),
            },
        )],
    });
}

/// REQ-9830: a save that changes only a body republishes no other open
/// document, and one that changes a declaration republishes every
/// document that can read it.
#[tokio::test]
async fn a_save_republishes_others_only_when_declarations_change() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let a = open(
        &mut state,
        "/w/A.java",
        "class A { int f() { return 1; } }\n",
    );
    let b = open(
        &mut state,
        "/w/B.java",
        "class B { int g() { return new A().f(); } }\n",
    );
    edit(
        &mut state,
        "/w/A.java",
        "class A { int f() { return 2; } }\n",
    );
    assert!(republished_on_save(&mut state, a).is_empty());
    edit(
        &mut state,
        "/w/A.java",
        "class A { long f() { return 2; } }\n",
    );
    assert_eq!(
        republished_on_save(&mut state, a),
        FxHashSet::from_iter([b])
    );
    // The others were published against that save's declarations.
    assert!(republished_on_save(&mut state, a).is_empty());

    edit(&mut state, "/w/A.java", "class A {}");
    let current = declaration_hash(&state.workspace.db, a).unwrap();
    state.delivery.probe().saved_declarations.insert(a, current);
    edit(
        &mut state,
        "/w/A.java",
        "class A { long f() { return 2; } }\n",
    );
    assert_eq!(
        republished_on_save(&mut state, a),
        FxHashSet::from_iter([b])
    );
}
