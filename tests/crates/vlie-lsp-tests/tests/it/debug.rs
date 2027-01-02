// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::task::Poll;

use async_lsp::AnyRequest;
use gen_lsp_types::{
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, LanguageKind, TextDocumentIdentifier,
    TextDocumentItem, Uri,
};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp_tests::state::closed_client;
use vlie_salsa::{AvailabilityLevel, Db as _, Workspace};

fn debug_router(level: AvailabilityLevel) -> Router<ServerState> {
    let mut router = vlie_lsp::router(closed_client());
    let state = router.state_mut();
    let empty = Workspace::new(&state.workspace.db, Arc::from([]));
    state.workspace.db.set_workspace(empty);
    state.workspace.db.set_availability(level);
    router
}

fn open(router: &mut Router<ServerState>, uri_str: &str, kotlin: bool, text: &str) {
    let language_id = if kotlin {
        LanguageKind::Custom("kotlin".into())
    } else {
        LanguageKind::Java
    };
    router.state_mut().did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: Uri(uri_str.to_owned()),
            language_id,
            version: 1,
            text: text.to_owned(),
        },
    });
}

fn close(router: &mut Router<ServerState>, uri_str: &str) {
    router.state_mut().did_close(DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier {
            uri: Uri(uri_str.to_owned()),
        },
    });
}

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

#[tokio::test]
async fn syntax_tree_and_item_tree_inspect_java_and_kotlin_documents() {
    let mut router = debug_router(AvailabilityLevel::FullSemantic);

    let java_uri = "file:///debug/Sample.java";
    open(
        &mut router,
        java_uri,
        false,
        "package demo;\npublic class Sample {\n    public int count = 42;\n}\n",
    );
    let kt_uri = "file:///debug/Sample.kt";
    open(
        &mut router,
        kt_uri,
        true,
        "package demo\nclass KtSample(val count: Int) {\n    fun greet(): Int = count\n}\n",
    );

    // Without range selection.
    let java_cst = call(
        &mut router,
        "vlie/syntaxTree",
        json!({"textDocument": {"uri": java_uri}}),
    )
    .await;
    let java_cst_str = java_cst.as_str().expect("java syntax tree text");
    assert!(java_cst_str.contains("SOURCE_FILE"), "{java_cst_str}");
    assert!(java_cst_str.contains("Sample"), "{java_cst_str}");
    assert!(java_cst_str.contains("count"), "{java_cst_str}");

    let java_items = call(
        &mut router,
        "vlie/itemTree",
        json!({"textDocument": {"uri": java_uri}}),
    )
    .await;
    let java_items_str = java_items.as_str().expect("java item tree text");
    assert!(java_items_str.contains("demo"), "{java_items_str}");
    assert!(java_items_str.contains("Sample"), "{java_items_str}");

    // With extra range selection property in params (accepted by DocumentParams).
    let selection = json!({
        "start": {"line": 1, "character": 0},
        "end": {"line": 2, "character": 10},
    });
    let kt_cst = call(
        &mut router,
        "vlie/syntaxTree",
        json!({"textDocument": {"uri": kt_uri}, "range": selection}),
    )
    .await;
    let kt_cst_str = kt_cst.as_str().expect("kotlin syntax tree text");
    assert!(kt_cst_str.contains("KT_SOURCE_FILE"), "{kt_cst_str}");
    assert!(kt_cst_str.contains("KtSample"), "{kt_cst_str}");

    let kt_items = call(
        &mut router,
        "vlie/itemTree",
        json!({"textDocument": {"uri": kt_uri}, "range": selection}),
    )
    .await;
    let kt_items_str = kt_items.as_str().expect("kotlin item tree text");
    assert!(kt_items_str.contains("KtSample"), "{kt_items_str}");
    assert!(kt_items_str.contains("greet"), "{kt_items_str}");
}

#[tokio::test]
async fn empty_malformed_missing_closed_and_gated_documents_behave_predictably() {
    // 1. At `Lexical` -> `OpenFilesParsed` (after `did_open`), `vlie/syntaxTree` runs
    //    while `vlie/itemTree` (minimum level `FullyParsed`) answers `null`.
    let mut early = debug_router(AvailabilityLevel::Lexical);
    let gated_uri = "file:///debug/Gated.java";
    open(&mut early, gated_uri, false, "class Gated {}\n");
    assert!(
        call(
            &mut early,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": gated_uri}})
        )
        .await
        .is_string()
    );
    assert!(
        call(
            &mut early,
            "vlie/itemTree",
            json!({"textDocument": {"uri": gated_uri}})
        )
        .await
        .is_null()
    );

    let mut router = debug_router(AvailabilityLevel::FullSemantic);

    // 2. Empty Java & Kotlin documents produce valid root syntax & item trees.
    for (empty_uri, kotlin, root_kind) in [
        ("file:///debug/Empty.java", false, "SOURCE_FILE"),
        ("file:///debug/Empty.kt", true, "KT_SOURCE_FILE"),
    ] {
        open(&mut router, empty_uri, kotlin, "");
        let cst = call(
            &mut router,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": empty_uri}}),
        )
        .await;
        assert!(
            cst.as_str().is_some_and(|s| s.contains(root_kind)),
            "{empty_uri}: {cst}"
        );
        let items = call(
            &mut router,
            "vlie/itemTree",
            json!({"textDocument": {"uri": empty_uri}}),
        )
        .await;
        assert!(items.is_string(), "{empty_uri}: {items}");
    }

    // 3. Malformed syntax recovers `ERROR` nodes in CST and surviving items in ItemTree.
    for (broken_uri, kotlin, source, recovered_name) in [
        (
            "file:///debug/Broken.java",
            false,
            "package p;\nclass SurvivingJava { int ok; void broken( }\n",
            "SurvivingJava",
        ),
        (
            "file:///debug/Broken.kt",
            true,
            "package p\nclass SurvivingKt { val ok = 1; fun broken( = }\n",
            "SurvivingKt",
        ),
    ] {
        open(&mut router, broken_uri, kotlin, source);
        let cst = call(
            &mut router,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": broken_uri}}),
        )
        .await;
        let cst_str = cst.as_str().expect("recovered syntax tree");
        assert!(cst_str.contains("ERROR"), "{broken_uri}: {cst_str}");
        assert!(cst_str.contains(recovered_name), "{broken_uri}: {cst_str}");

        let items = call(
            &mut router,
            "vlie/itemTree",
            json!({"textDocument": {"uri": broken_uri}}),
        )
        .await;
        assert!(
            items.as_str().is_some_and(|s| s.contains(recovered_name)),
            "{broken_uri}: {items}"
        );
    }

    // 4. Closing an unsaved in-memory buffer removes it, and missing URIs return `null`.
    let transient = "file:///debug/Transient.java";
    open(&mut router, transient, false, "class Transient {}\n");
    close(&mut router, transient);

    for missing in [transient, "file:///debug/NeverOpened.kt"] {
        assert!(
            call(
                &mut router,
                "vlie/syntaxTree",
                json!({"textDocument": {"uri": missing}})
            )
            .await
            .is_null()
        );
        assert!(
            call(
                &mut router,
                "vlie/itemTree",
                json!({"textDocument": {"uri": missing}})
            )
            .await
            .is_null()
        );
    }
}

#[tokio::test]
async fn metrics_reports_counts_availability_and_idle_gated_memory() {
    let mut router = debug_router(AvailabilityLevel::Lexical);

    let initial = call(&mut router, "vlie/metrics", Value::Null).await;
    assert_eq!(initial["availability"], "Lexical");
    assert_eq!(initial["files"], 0);
    assert_eq!(initial["openDocuments"], 0);
    assert_eq!(initial["semanticTokenDocuments"], 0);
    assert_eq!(initial["libraryDocuments"], 0);
    assert_eq!(initial["workingSet"], json!([]));
    assert!(initial["workCounts"].is_object());
    assert!(initial.get("memory").is_none());

    let java_uri = "file:///debug/Metrics.java";
    let kt_uri = "file:///debug/Metrics.kt";
    open(
        &mut router,
        java_uri,
        false,
        "class Metrics { int x = 1; }\n",
    );
    open(&mut router, kt_uri, true, "class KtMetrics(val x: Int)\n");
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    router
        .state_mut()
        .semantic
        .store(&Uri(java_uri.to_owned()), Arc::from([0u32, 0, 5, 1, 0]));
    router
        .state_mut()
        .library
        .serve("/0123456789abcdef0123456789abcdef/p/Lib.class".into(), 99);

    // Populate query memos before requesting `memory: true`.
    let _ = call(
        &mut router,
        "vlie/syntaxTree",
        json!({"textDocument": {"uri": java_uri}}),
    )
    .await;
    let _ = call(
        &mut router,
        "vlie/itemTree",
        json!({"textDocument": {"uri": kt_uri}}),
    )
    .await;

    let with_memory = call(&mut router, "vlie/metrics", json!({"memory": true})).await;
    assert_eq!(with_memory["availability"], "FullSemantic");
    assert_eq!(with_memory["files"], 2);
    assert_eq!(with_memory["openDocuments"], 2);
    assert_eq!(with_memory["semanticTokenDocuments"], 1);
    assert_eq!(with_memory["libraryDocuments"], 1);
    if let Some(memory) = with_memory.get("memory") {
        assert!(memory["rssBytes"].as_u64().unwrap_or(0) > 0, "{memory}");
        let queries = memory["queries"].as_array().unwrap();
        assert!(!queries.is_empty(), "{memory}");
        for pair in queries.windows(2) {
            let a = pair[0]["bytes"].as_u64().unwrap();
            let b = pair[1]["bytes"].as_u64().unwrap();
            assert!(a >= b, "queries must sort by bytes descending: {queries:?}");
        }
    }

    // Holding a live snapshot marks the server busy, so `memory` is skipped.
    let held_snapshot = router.state().snapshot();
    let busy_metrics = call(&mut router, "vlie/metrics", json!({"memory": true})).await;
    assert!(
        busy_metrics.get("memory").is_none(),
        "busy database must skip exclusive memory walk: {busy_metrics}"
    );
    drop(held_snapshot);

    // Closing documents and library URIs updates every counter.
    close(&mut router, java_uri);
    let lib_uri = vlie_lsp::uri::library("0123456789abcdef0123456789abcdef/p/Lib.class");
    close(&mut router, &lib_uri.0);
    let after_close = call(&mut router, "vlie/metrics", json!({"memory": false})).await;
    assert_eq!(after_close["openDocuments"], 1);
    assert_eq!(after_close["semanticTokenDocuments"], 0);
    assert_eq!(after_close["libraryDocuments"], 0);
    assert!(after_close.get("memory").is_none());
}
