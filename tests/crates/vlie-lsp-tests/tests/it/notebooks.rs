// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::{AnyNotification, AnyRequest, LspService as _};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::uri;

fn req(method: &str, params: Value) -> AnyRequest {
    let mut body = serde_json::Map::new();
    body.insert("id".into(), Value::from(1));
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
}

fn note(method: &str, params: Value) -> AnyNotification {
    let mut body = serde_json::Map::new();
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
}

#[tokio::test]
async fn initialize_advertises_no_notebook_document_sync_capability() {
    let (client, wire) = crate::handler_wire::Wire::capture();
    let mut router = vlie_lsp::router(client);
    let result = router
        .call(req(
            "initialize",
            json!({
                "processId": null,
                "rootUri": null,
                "capabilities": {
                    "notebookDocument": {
                        "synchronization": {
                            "dynamicRegistration": true,
                            "executionSummarySupport": true,
                        }
                    }
                }
            }),
        ))
        .await
        .unwrap();
    assert!(
        result["capabilities"]
            .get("notebookDocumentSync")
            .is_none_or(Value::is_null),
        "notebookDocumentSync must not be advertised: {result}"
    );
    assert!(
        wire.seen()
            .iter()
            .all(|msg| msg["method"] != "client/registerCapability"),
        "no dynamic notebook registration should be queued"
    );
}

#[tokio::test]
async fn notebook_notifications_succeed_as_no_ops_without_mutating_open_or_overlay_state() {
    let dir = tempfile::tempdir().unwrap();
    let notebook_uri = uri::from_path(&dir.path().join("Analysis.ipynb"));
    let cell_uri = uri::from_path(&dir.path().join("Cell1.kt"));
    let mut router = vlie_lsp::router(vlie_lsp_tests::state::closed_client());

    let send_notebook_lifecycle = |router: &mut vlie_lsp::router::Router<_>| {
        for (method, params) in [
            (
                "notebookDocument/didOpen",
                json!({
                    "notebookDocument": {
                        "uri": notebook_uri,
                        "notebookType": "jupyter-notebook",
                        "version": 1,
                        "cells": [{
                            "kind": 2,
                            "document": cell_uri,
                        }],
                    },
                    "cellTextDocuments": [{
                        "uri": cell_uri,
                        "languageId": "kotlin",
                        "version": 1,
                        "text": "val cellValue = 42\n",
                    }],
                }),
            ),
            (
                "notebookDocument/didChange",
                json!({
                    "notebookDocument": {"uri": notebook_uri, "version": 2},
                    "change": {
                        "metadata": {"custom": true},
                        "cells": {
                            "textContent": [{
                                "document": {"uri": cell_uri, "version": 2},
                                "changes": [{"text": "val cellValue = 99\n"}],
                            }],
                        },
                    },
                }),
            ),
            (
                "notebookDocument/didSave",
                json!({"notebookDocument": {"uri": notebook_uri}}),
            ),
            (
                "notebookDocument/didClose",
                json!({
                    "notebookDocument": {"uri": notebook_uri},
                    "cellTextDocuments": [{"uri": cell_uri}],
                }),
            ),
        ] {
            assert!(
                router.notify(note(method, params)).is_continue(),
                "{method} must continue cleanly"
            );
        }
    };

    // 1. On an empty session, notebook notifications allocate no open document or overlay.
    send_notebook_lifecycle(&mut router);
    assert!(router.state().open.is_empty());
    assert!(router.state().workspace.overlays.is_empty());
    assert!(router.state().poisoned.is_empty());
    assert_eq!(router.state().workspace.db_mutations, 0);
    assert_eq!(router.state().workspace.internal_changes, 0);

    let cell_symbols = router
        .call(req(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": cell_uri}}),
        ))
        .await
        .unwrap();
    assert!(cell_symbols.is_null());

    // 2. Alongside a real open Kotlin document, notebook notifications leave its overlay
    // and revision counters untouched.
    let kt_path = dir.path().join("Real.kt");
    let kt_uri = uri::from_path(&kt_path);
    let kt_text = "class Real { fun ok(): Int = 1 }\n";
    assert!(
        router
            .notify(note(
                "textDocument/didOpen",
                json!({
                    "textDocument": {
                        "uri": kt_uri,
                        "languageId": "kotlin",
                        "version": 3,
                        "text": kt_text,
                    }
                }),
            ))
            .is_continue()
    );
    let mutations_before = router.state().workspace.db_mutations;
    let internal_before = router.state().workspace.internal_changes;
    assert_eq!(router.state().open.len(), 1);

    send_notebook_lifecycle(&mut router);

    assert_eq!(router.state().open.len(), 1);
    assert_eq!(router.state().open[&kt_path].version, 3);
    let file_id = router.state().open[&kt_path].file;
    assert_eq!(
        router.state_mut().overlay_text(file_id).as_deref(),
        Some(kt_text)
    );
    assert_eq!(router.state().workspace.db_mutations, mutations_before);
    assert_eq!(router.state().workspace.internal_changes, internal_before);
}
