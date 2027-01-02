// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::task::Poll;

use async_lsp::AnyRequest;
use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp_tests::state::closed_state;
use vlie_salsa::AvailabilityLevel;

async fn call(router: &mut Router<ServerState>, method: &str, params: Value) -> Value {
    let req: AnyRequest = serde_json::from_value(json!({
        "id": 1,
        "method": method,
        "params": params,
    }))
    .unwrap();
    std::future::poll_fn(|cx| match router.poll_ready(cx) {
        Poll::Ready(ready) => Poll::Ready(ready),
        Poll::Pending => Poll::Pending,
    })
    .await
    .unwrap();
    router.call(req).await.unwrap()
}

fn bare_completion_router(dir: &std::path::Path) -> Router<ServerState> {
    let mut state = closed_state();
    state.client.filter().set_client(json!({
        "textDocument": {
            "completion": {
                "completionItem": {
                    "documentationFormat": ["markdown"]
                }
            }
        }
    }));
    vlie_lsp_tests::state::seed_in_memory_workspace(
        &mut state,
        dir,
        &[],
        AvailabilityLevel::FullSemantic,
    );
    let filter = state.client.filter().clone();
    let mut router = Router::new(state, filter);
    vlie_lsp::executor::register(&mut router);
    vlie_lsp::completion::register(&mut router);
    router
}

#[test]
fn register_wires_completion_resolve_and_inline_completion_on_a_bare_router() {
    let dir = tempfile::tempdir().unwrap();
    let router = bare_completion_router(dir.path());
    let requests: BTreeSet<&str> = router.handled_requests().collect();
    let expected: BTreeSet<&str> = [
        "completionItem/resolve",
        "textDocument/completion",
        "textDocument/inlineCompletion",
    ]
    .into_iter()
    .collect();
    assert_eq!(requests, expected);
    assert_eq!(router.handled_notifications().count(), 0);
}

#[tokio::test]
async fn bare_router_dispatches_all_three_completion_requests_end_to_end() {
    let cases = [
        (
            "A.java",
            LanguageKind::Java,
            concat!(
                "class A {\n",
                "    /** Java alpha field doc. */\n",
                "    int alphaValue = 1;\n",
                "    void f() { int x = alphaV }\n",
                "}\n",
            ),
            "alphaValue",
            "Java alpha field doc.",
            json!({"line": 3, "character": 29}),
        ),
        (
            "A.kt",
            LanguageKind::Custom("kotlin".into()),
            concat!(
                "class A {\n",
                "    /** Kotlin beta property doc. */\n",
                "    val betaValue = 1\n",
                "    fun f() { val x = betaV }\n",
                "}\n",
            ),
            "betaValue",
            "Kotlin beta property doc.",
            json!({"line": 3, "character": 27}),
        ),
    ];

    for (file_name, language_id, text, expected_label, expected_doc, cursor) in cases {
        let dir = tempfile::tempdir().unwrap();
        let mut router = bare_completion_router(dir.path());
        let doc_path = dir.path().join(file_name);
        vlie_lsp_tests::state::register_in_memory_file(router.state_mut(), &doc_path, text);
        let doc_uri = vlie_lsp::uri::from_path(&doc_path);
        let uri_str = doc_uri.0.as_str();
        router.state_mut().did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: doc_uri.clone(),
                language_id,
                version: 1,
                text: text.to_owned(),
            },
        });

        let listed = call(
            &mut router,
            "textDocument/completion",
            json!({
                "textDocument": {"uri": uri_str},
                "position": cursor,
            }),
        )
        .await;
        let item = listed["items"]
            .as_array()
            .and_then(|items| items.iter().find(|item| item["label"] == expected_label))
            .cloned()
            .unwrap_or_else(|| panic!("missing {expected_label} in {listed}"));
        assert!(item.get("data").is_some(), "{item}");

        let resolved = call(&mut router, "completionItem/resolve", item).await;
        let doc = resolved["documentation"]["value"]
            .as_str()
            .unwrap_or_default();
        assert!(
            doc.contains(expected_doc),
            "expected {expected_doc:?} in {resolved}"
        );

        let inline = call(
            &mut router,
            "textDocument/inlineCompletion",
            json!({
                "textDocument": {"uri": uri_str},
                "position": cursor,
                "context": {"triggerKind": 1},
            }),
        )
        .await;
        assert_eq!(inline[0]["insertText"], expected_label, "{inline}");
    }
}
