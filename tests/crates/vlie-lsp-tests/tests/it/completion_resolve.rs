// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::task::Poll;

use async_lsp::{AnyRequest, ErrorCode, ResponseError};
use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem, Uri};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_core::ContentHash;
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_lsp_tests::state::{closed_client, seed_in_memory_workspace};
use vlie_salsa::AvailabilityLevel;

fn resolve_router(root: &Path, files: &[(&str, &str)], capabilities: Value) -> Router<ServerState> {
    let client = closed_client();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client);
    seed_in_memory_workspace(
        router.state_mut(),
        root,
        files,
        AvailabilityLevel::FullSemantic,
    );
    router
}

fn open(router: &mut Router<ServerState>, path: &Path, kotlin: bool, text: &str) -> String {
    vlie_lsp_tests::state::register_in_memory_file(router.state_mut(), path, text);
    let file_uri = uri::from_path(path);
    let language_id = if kotlin {
        LanguageKind::Custom("kotlin".into())
    } else {
        LanguageKind::Java
    };
    router.state_mut().did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: file_uri.clone(),
            language_id,
            version: 1,
            text: text.to_owned(),
        },
    });
    file_uri.0
}

async fn call_result(
    router: &mut Router<ServerState>,
    method: &str,
    params: Value,
) -> Result<Value, ResponseError> {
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
    router.call(req).await
}

fn position_after(text: &str, needle: &str) -> Value {
    let offset = text.find(needle).expect("needle in source") + needle.len();
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |at| at + 1);
    json!({"line": line, "character": character})
}

#[tokio::test]
async fn resolve_renders_docs_and_lazy_auto_imports_in_java_and_kotlin() {
    let root = Path::new("/virtual/completion-resolve");
    let app = root.join("app");

    let lazy_caps = json!({
        "textDocument": {
            "completion": {
                "completionItem": {
                    "documentationFormat": ["markdown"],
                    "resolveSupport": {"properties": ["additionalTextEdits"]}
                }
            }
        }
    });
    let mut router = resolve_router(
        root,
        &[
            (
                "remote/JavaHelper.java",
                "package remote;\n/** Remote Java helper documentation. */\npublic class JavaHelper {}\n",
            ),
            (
                "remote/KtHelper.kt",
                "package remote\n/** Remote Kotlin helper documentation. */\nclass KtHelper\n",
            ),
        ],
        lazy_caps,
    );

    let java_use = "package app;\nclass UseJava {\n    void f() {\n        JavaHel\n    }\n}\n";
    let java_uri = open(&mut router, &app.join("UseJava.java"), false, java_use);
    let listed_java = call_result(
        &mut router,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": java_uri},
            "position": position_after(java_use, "JavaHel"),
        }),
    )
    .await
    .unwrap();
    let java_item = listed_java["items"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["label"] == "JavaHelper"))
        .cloned()
        .unwrap_or_else(|| panic!("missing JavaHelper in {listed_java}"));
    assert!(
        java_item.get("additionalTextEdits").is_none(),
        "lazy client defers import edit until resolve: {java_item}"
    );

    let resolved_java = call_result(&mut router, "completionItem/resolve", java_item)
        .await
        .unwrap();
    assert_eq!(resolved_java["documentation"]["kind"], "markdown");
    assert!(
        resolved_java["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| doc.contains("Remote Java helper documentation.")),
        "{resolved_java}"
    );
    let java_edits = resolved_java["additionalTextEdits"].as_array().unwrap();
    assert!(
        java_edits.iter().any(|edit| edit["newText"]
            .as_str()
            .is_some_and(|t| t.contains("import remote.JavaHelper;"))),
        "{resolved_java}"
    );

    let kt_use = "package app\nclass UseKt {\n    fun f() {\n        KtHel\n    }\n}\n";
    let kt_uri = open(&mut router, &app.join("UseKt.kt"), true, kt_use);
    let listed_kt = call_result(
        &mut router,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": kt_uri},
            "position": position_after(kt_use, "KtHel"),
        }),
    )
    .await
    .unwrap();
    let kt_item = listed_kt["items"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["label"] == "KtHelper"))
        .cloned()
        .unwrap_or_else(|| panic!("missing KtHelper in {listed_kt}"));
    assert!(kt_item.get("additionalTextEdits").is_none());

    let resolved_kt = call_result(&mut router, "completionItem/resolve", kt_item)
        .await
        .unwrap();
    assert!(
        resolved_kt["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| doc.contains("Remote Kotlin helper documentation.")),
        "{resolved_kt}"
    );
    let kt_edits = resolved_kt["additionalTextEdits"].as_array().unwrap();
    assert!(
        kt_edits.iter().any(|edit| edit["newText"]
            .as_str()
            .is_some_and(|t| t.contains("import remote.KtHelper"))),
        "{resolved_kt}"
    );
}

#[tokio::test]
async fn stale_hash_refuses_local_offset_docs_and_conflicting_import_range() {
    let root = Path::new("/virtual/completion-resolve-stale");

    let caps = json!({
        "textDocument": {
            "completion": {
                "completionItem": {
                    "insertReplaceSupport": true,
                    "resolveSupport": {"properties": ["additionalTextEdits"]}
                }
            }
        }
    });
    let mut router = resolve_router(
        root,
        &[(
            "remote/Imported.java",
            "package remote;\npublic class Imported {}\n",
        )],
        caps,
    );
    let path = root.join("Local.java");
    let initial = concat!(
        "class Local {\n",
        "    void f() {\n",
        "        int localCounter = 7;\n",
        "        int x = loc\n",
        "    }\n",
        "}\n",
    );
    let local_uri = open(&mut router, &path, false, initial);

    let listed = call_result(
        &mut router,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": local_uri},
            "position": position_after(initial, "= loc"),
        }),
    )
    .await
    .unwrap();
    let local_item = listed["items"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["label"] == "localCounter"))
        .cloned()
        .unwrap();

    // While the document hash matches, local variable hover documentation resolves.
    let current_resolved = call_result(&mut router, "completionItem/resolve", local_item.clone())
        .await
        .unwrap();
    assert!(
        current_resolved["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| doc.contains("localCounter")),
        "{current_resolved}"
    );

    // After the buffer changes, the stale hash prevents reading a shifted local offset.
    open(
        &mut router,
        &path,
        false,
        "// shifted header\nclass Local {\n    void f() { int localCounter = 7; }\n}\n",
    );
    let stale_resolved = call_result(&mut router, "completionItem/resolve", local_item)
        .await
        .unwrap();
    assert!(
        stale_resolved.get("documentation").is_none(),
        "stale local offset must not resolve against edited text: {stale_resolved}"
    );

    // When a lazy import edit overlaps `textEdit` (plain or InsertReplaceEdit), resolve
    // refuses with `CONTENT_MODIFIED`.
    let current_text = concat!(
        "package local;\n",
        "class Local {\n    void f() { int localCounter = 7; }\n}\n",
    );
    open(&mut router, &path, false, current_text);
    let import_data = ResolveData::new(
        &Uri(local_uri.clone()),
        &ContentHash::of(current_text),
        ResolveItem::Completion {
            symbol: None,
            local: None,
            import: Some("remote.Imported".into()),
        },
    )
    .to_value()
    .unwrap();
    let overlapping_range = json!({
        "start": {"line": 0, "character": 0},
        "end": {"line": 2, "character": 4},
    });
    for text_edit in [
        json!({"range": overlapping_range, "newText": "Imported"}),
        json!({"insert": overlapping_range, "replace": overlapping_range, "newText": "Imported"}),
    ] {
        let err = call_result(
            &mut router,
            "completionItem/resolve",
            json!({
                "label": "Imported",
                "textEdit": text_edit,
                "data": import_data,
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
    }
}

#[tokio::test]
async fn missing_data_wrong_item_kind_and_missing_documents_pass_through() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = resolve_router(dir.path(), &[], json!({}));

    // 1. Missing `data` payload passes item back unchanged.
    let plain = json!({"label": "keyword", "detail": "unchanged"});
    let resolved = call_result(&mut router, "completionItem/resolve", plain.clone())
        .await
        .unwrap();
    assert_eq!(resolved, plain);

    // 2. Non-Completion `ResolveItem` variant passes item back unchanged.
    let existing = dir.path().join("Present.kt");
    let text = "class Present\n";
    let present_uri = open(&mut router, &existing, true, text);
    let wrong_kind = ResolveData::new(
        &Uri(present_uri),
        &ContentHash::of(text),
        ResolveItem::DocumentLink,
    )
    .to_value()
    .unwrap();
    let item_with_wrong_kind = json!({"label": "Present", "data": wrong_kind});
    let resolved = call_result(
        &mut router,
        "completionItem/resolve",
        item_with_wrong_kind.clone(),
    )
    .await
    .unwrap();
    assert_eq!(resolved, item_with_wrong_kind);

    // 3. Missing workspace document and read-only library URI pass through cleanly.
    for missing_uri in [
        "file:///missing/Deleted.java",
        "vlie-lib:///0123456789abcdef0123456789abcdef/p/Lib.class",
    ] {
        let missing_data = ResolveData::new(
            &Uri(missing_uri.to_owned()),
            &ContentHash::of(""),
            ResolveItem::Completion {
                symbol: None,
                local: Some(0),
                import: Some("p.Missing".into()),
            },
        )
        .to_value()
        .unwrap();
        let item = json!({"label": "Deleted", "data": missing_data});
        let resolved = call_result(&mut router, "completionItem/resolve", item.clone())
            .await
            .unwrap();
        assert_eq!(resolved, item, "{missing_uri}");
    }
}
