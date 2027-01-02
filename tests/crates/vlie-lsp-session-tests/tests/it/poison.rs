// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_lsp::ErrorCode;
use gen_lsp_types::{
    DidOpenTextDocumentParams, HoverParams, HoverRequest, LanguageKind, TextDocumentItem,
};
use serde_json::json;
use vlie_lsp_delivery::refresh::{Cause, Requested};
use vlie_lsp_editor_state::poison::DocumentChange;
use vlie_lsp_session::poison::refusal;
use vlie_lsp_session::position::Encoding;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::uri;
use vlie_vfs::Vfs;

use crate::support::wire::ServeWire as _;

fn seed_diagnostic_cache(state: &ServerState, file: vlie_core::FileId) {
    let source = state.workspace.db.lookup_file(file).unwrap();
    let report = vlie_analysis::UnitReport {
        unit: source,
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    };
    let level = state.workspace.db.availability();
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .insert_report(&state.workspace.db, &report, level)
    );
}

#[test]
fn refusal_returns_none_for_clean_documents_and_non_file_uris() {
    let tmp = tempfile::tempdir().unwrap();
    let clean_path = tmp.path().join("Clean.java");
    let poisoned_path = tmp.path().join("Broken.kt");
    std::fs::write(&clean_path, "class Clean {}\n").unwrap();
    std::fs::write(&poisoned_path, "class Broken\n").unwrap();

    let mut state = crate::support::state::closed_state();
    let clean_uri = uri::from_path(&clean_path);
    let poisoned_uri = uri::from_path(&poisoned_path);
    let lib_uri = uri::library("01010101010101010101010101010101/p/Lib.java");

    assert!(refusal(&mut state, &clean_uri).is_none());
    assert!(refusal(&mut state, &lib_uri).is_none());

    assert!(!state.change_document_checked(&poisoned_uri, DocumentChange::Edit, |_| false));
    assert!(refusal(&mut state, &clean_uri).is_none());
    assert!(refusal(&mut state, &lib_uri).is_none());
    let err = refusal(&mut state, &poisoned_uri).unwrap();
    assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
    assert!(
        err.message.contains("reopen the document"),
        "{}",
        err.message
    );

    let mut ran_lib = false;
    assert!(
        state.change_document_checked(&lib_uri, DocumentChange::Edit, |_| {
            ran_lib = true;
            true
        })
    );
    assert!(ran_lib);
}

#[tokio::test]
async fn refusal_detects_divergent_unsaved_overlay_from_peer_and_canonicalizes_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let real_dir = root.join("real");
    std::fs::create_dir_all(&real_dir).unwrap();
    let java_path = real_dir.join("Shared.java");
    std::fs::write(&java_path, "class Shared { int disk = 0; }\n").unwrap();

    let mut state = crate::support::state::closed_state();
    let seeded_file = state
        .workspace
        .vfs
        .intern_file(&java_path, vlie_vfs::FileLanguage::Java);
    vlie_salsa::apply_vfs_changes(
        &mut state.workspace.db,
        &[vlie_salsa::VfsChange::create(
            seeded_file,
            "class Shared { int disk = 0; }\n".into(),
            vlie_core::Language::Java,
            vlie_core::logical_path(&java_path),
            salsa::Durability::MEDIUM,
        )],
    );
    let ws = vlie_salsa::Workspace::new(&state.workspace.db, Arc::from([seeded_file]));
    state.workspace.db.set_workspace_handle(ws);
    let doc_uri = uri::from_path(&java_path);
    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: doc_uri.clone(),
            language_id: LanguageKind::Java,
            version: 1,
            text: "class Shared { int mine = 1; }\n".to_owned(),
        },
    });
    assert!(refusal(&mut state, &doc_uri).is_none());

    let file = state.workspace.vfs.lookup(&java_path).unwrap();
    let peer_text: Arc<str> = Arc::from("class Shared { int peer = 2; }\n");
    state.workspace.overlays.set(
        state.connection_id + 1,
        Vfs::canonical_path(&java_path),
        peer_text.clone(),
        vlie_lsp_editor_state::overlays::Document {
            uri: doc_uri.clone(),
            version: 2,
            encoding: Encoding::Utf16,
        },
    );
    state.set_text(file, &peer_text, salsa::Durability::LOW);

    let err = refusal(&mut state, &doc_uri).unwrap();
    assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
    assert_eq!(
        err.message,
        "another editor holds a different unsaved version of the document"
    );

    #[cfg(unix)]
    {
        let link_dir = root.join("symlink_view");
        std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();
        let symlink_uri = uri::from_path(&link_dir.join("Shared.java"));
        let sym_err = refusal(&mut state, &symlink_uri).unwrap();
        assert_eq!(sym_err.code, ErrorCode::CONTENT_MODIFIED);
        assert!(sym_err.message.contains("another editor"));
    }

    let own_text: Arc<str> = Arc::from("class Shared { int mine = 1; }\n");
    state.set_text(file, &own_text, salsa::Durability::LOW);
    assert!(refusal(&mut state, &doc_uri).is_none());
}

#[tokio::test]
async fn rejected_panicking_and_cancelled_changes_poison_clear_cache_and_emit_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (f_false, f_panic, f_cancel) = (
        root.join("Rejected.java"),
        root.join("Panicked.kt"),
        root.join("Cancelled.java"),
    );
    std::fs::write(&f_false, "class Rejected {}\n").unwrap();
    std::fs::write(&f_panic, "class Panicked\n").unwrap();
    std::fs::write(&f_cancel, "class Cancelled {}\n").unwrap();

    let (client, mut events, _wire) = crate::support::wire::Wire::capture_events::<Requested>();
    let mut state = ServerState::new(client);
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, &root);

    seed_diagnostic_cache(&state, state.workspace.vfs.lookup(&f_false).unwrap());
    let uri_false = uri::from_path(&f_false);
    assert!(!state.change_document_checked(&uri_false, DocumentChange::Edit, |_| false));
    assert!(state.workspace.diagnostics.lock().is_empty() && state.poisoned.contains(&f_false));
    let emitted = events.within(Duration::from_millis(20)).await;
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, Cause::DocumentPoisoned);

    seed_diagnostic_cache(&state, state.workspace.vfs.lookup(&f_panic).unwrap());
    let uri_panic = uri::from_path(&f_panic);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        state.change_document(&uri_panic, DocumentChange::Edit, |_| {
            panic!("simulated crash")
        });
    }));
    assert!(caught.is_err());
    assert!(state.workspace.diagnostics.lock().is_empty() && state.poisoned.contains(&f_panic));
    let emitted = events.within(Duration::from_millis(20)).await;
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, Cause::DocumentPoisoned);

    seed_diagnostic_cache(&state, state.workspace.vfs.lookup(&f_cancel).unwrap());
    let uri_cancel = uri::from_path(&f_cancel);
    let cancelled = vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
        state.change_document(&uri_cancel, DocumentChange::Edit, |_| {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite));
        });
    }));
    assert!(cancelled.is_err());
    assert!(state.workspace.diagnostics.lock().is_empty() && state.poisoned.contains(&f_cancel));
    let emitted = events.within(Duration::from_millis(20)).await;
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, Cause::DocumentPoisoned);
}

#[tokio::test]
async fn poisoned_lifecycle_blocks_edit_allows_close_and_clears_only_on_completed_open() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let real_dir = root.join("src");
    std::fs::create_dir_all(&real_dir).unwrap();
    let path = real_dir.join("Lifecycle.java");
    std::fs::write(&path, "class Lifecycle {}\n").unwrap();
    let doc_uri = uri::from_path(&path);

    let (client, mut events, _wire) = crate::support::wire::Wire::capture_events::<Requested>();
    let mut state = ServerState::new(client);

    state.change_document(&doc_uri, DocumentChange::Open, |_| {});
    assert!(state.poisoned.is_empty() && refusal(&mut state, &doc_uri).is_none());

    assert!(!state.change_document_checked(&doc_uri, DocumentChange::Edit, |_| false));
    assert_eq!(events.within(Duration::from_millis(20)).await.len(), 1);
    assert!(state.poisoned.contains(Path::new(&path)));

    #[cfg(unix)]
    {
        let alias_dir = root.join("alias");
        std::os::unix::fs::symlink(&real_dir, &alias_dir).unwrap();
        let alias_uri = uri::from_path(&alias_dir.join("Lifecycle.java"));
        let err = refusal(&mut state, &alias_uri).unwrap();
        assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
        assert!(err.message.contains("reopen the document"));
    }

    let mut edit_ran = false;
    assert!(
        !state.change_document_checked(&doc_uri, DocumentChange::Edit, |_| {
            edit_ran = true;
            true
        })
    );
    assert!(!edit_ran && events.within(Duration::from_millis(20)).await.is_empty());

    let mut close_ran = false;
    state.change_document(&doc_uri, DocumentChange::Close, |_| close_ran = true);
    assert!(close_ran && state.poisoned.contains(Path::new(&path)));
    assert_eq!(
        refusal(&mut state, &doc_uri).unwrap().code,
        ErrorCode::CONTENT_MODIFIED
    );

    assert!(!state.change_document_checked(&doc_uri, DocumentChange::Open, |_| false));
    assert!(state.poisoned.contains(Path::new(&path)));

    assert!(state.change_document_checked(&doc_uri, DocumentChange::Open, |_| true));
    assert!(state.poisoned.is_empty() && refusal(&mut state, &doc_uri).is_none());
}

#[tokio::test]
async fn router_refuses_requests_on_poisoned_document_until_reopened() {
    let tmp = tempfile::tempdir().unwrap();
    let uri_str = uri::from_path(&tmp.path().join("RouterPoison.kt")).0;
    let hover = json!({
        "textDocument": {"uri": uri_str},
        "position": {"line": 0, "character": 0}
    });

    let mut wire = crate::support::wire::Wire::serve(|router| {
        router.request::<HoverRequest, _>(|_, _: HoverParams| std::future::ready(Ok(None)));
    });
    wire.initialize().await;

    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri_str, "languageId": "kotlin", "version": 1, "text": "class RouterPoison\n"
            }
        }),
    )
    .await;

    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri_str, "version": 2},
            "contentChanges": [{
                "range": {"start": {"line": 0, "character": 5}, "end": {"line": 0, "character": 2}},
                "text": "bad"
            }]
        }),
    )
    .await;

    wire.send_request(1, "textDocument/hover", hover.clone())
        .await;
    assert_eq!(wire.response(1).await["error"]["code"], -32801);

    wire.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri_str}}),
    )
    .await;
    wire.send_request(2, "textDocument/hover", hover.clone())
        .await;
    assert_eq!(wire.response(2).await["error"]["code"], -32801);

    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri_str, "languageId": "kotlin", "version": 3, "text": "class RouterPoison\n"
            }
        }),
    )
    .await;
    wire.send_request(3, "textDocument/hover", hover).await;
    let ok = wire.response(3).await;
    assert!(ok.get("error").is_none(), "{ok}");
}
