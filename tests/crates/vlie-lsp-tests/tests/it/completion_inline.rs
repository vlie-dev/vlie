// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::task::Poll;

use async_lsp::AnyRequest;
use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem, Uri};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::position::Encoding;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_lsp_tests::state::{closed_client, seed_in_memory_workspace};
use vlie_salsa::AvailabilityLevel;

fn inline_router(root: &Path, files: &[(&str, &str)], encoding: Encoding) -> Router<ServerState> {
    let mut router = vlie_lsp::router(closed_client());
    let state = router.state_mut();
    state.encoding = encoding;
    seed_in_memory_workspace(state, root, files, AvailabilityLevel::FullSemantic);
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

async fn inline_at(router: &mut Router<ServerState>, params: Value) -> Value {
    let req: AnyRequest = serde_json::from_value(json!({
        "id": 1,
        "method": "textDocument/inlineCompletion",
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
async fn inline_completion_suggests_unique_prefix_in_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = inline_router(dir.path(), &[], Encoding::Utf16);

    let java_text = "class A {\n    int uniqueBanner = 1;\n    void f() { int x = uni }\n}\n";
    let java_uri = open(&mut router, &dir.path().join("A.java"), false, java_text);
    let java_ans = inline_at(
        &mut router,
        json!({
            "textDocument": {"uri": java_uri},
            "position": {"line": 2, "character": 26},
            "context": {"triggerKind": 1},
        }),
    )
    .await;
    assert_eq!(java_ans[0]["insertText"], "uniqueBanner", "{java_ans}");
    assert_eq!(
        java_ans[0]["range"],
        json!({"start": {"line": 2, "character": 23}, "end": {"line": 2, "character": 26}})
    );

    let kt_text = "class B {\n    val uniqueMetric = 2\n    fun f() { val x = uni }\n}\n";
    let kt_uri = open(&mut router, &dir.path().join("B.kt"), true, kt_text);
    let kt_ans = inline_at(
        &mut router,
        json!({
            "textDocument": {"uri": kt_uri},
            "position": {"line": 2, "character": 25},
            "context": {"triggerKind": 1},
        }),
    )
    .await;
    assert_eq!(kt_ans[0]["insertText"], "uniqueMetric", "{kt_ans}");
    assert_eq!(
        kt_ans[0]["range"],
        json!({"start": {"line": 2, "character": 22}, "end": {"line": 2, "character": 25}})
    );
}

#[tokio::test]
async fn empty_prefix_tie_comment_unimported_and_missing_documents_return_null() {
    let root = Path::new("/virtual/completion-inline-empty");
    let local_dir = root.join("local");

    let mut router = inline_router(
        root,
        &[(
            "remote/RemoteOnlyType.java",
            "package remote;\npublic class RemoteOnlyType {}\n",
        )],
        Encoding::Utf16,
    );
    let text = concat!(
        "package local;\n",
        "class Cases {\n",
        "    int abFirst = 1;\n",
        "    int abSecond = 2;\n",
        "    void f() {\n",
        "        int empty = \n",
        "        int tied = ab\n",
        "        // abFirst\n",
        "        RemoteOnlyT\n",
        "    }\n",
        "}\n",
    );
    let cases_uri = open(&mut router, &local_dir.join("Cases.java"), false, text);

    // 1. Empty prefix after `= ` -> null.
    // 2. Tied candidates `abFirst` / `abSecond` -> null.
    // 3. Inside line comment -> null.
    // 4. Candidate requiring an auto-import (`remote.RemoteOnlyType`) -> null.
    for (line, character) in [(5, 20), (6, 21), (7, 15), (8, 19)] {
        let ans = inline_at(
            &mut router,
            json!({
                "textDocument": {"uri": cases_uri},
                "position": {"line": line, "character": character},
                "context": {"triggerKind": 1},
            }),
        )
        .await;
        assert!(ans.is_null(), "line {line} col {character}: {ans}");
    }

    // 5. Missing document and read-only library URI -> null.
    for missing in [
        Uri("file:///missing/NoSuch.kt".into()),
        Uri("vlie-lib:///0123456789abcdef0123456789abcdef/p/Lib.class".into()),
    ] {
        let ans = inline_at(
            &mut router,
            json!({
                "textDocument": {"uri": missing.0},
                "position": {"line": 0, "character": 0},
                "context": {"triggerKind": 1},
            }),
        )
        .await;
        assert!(ans.is_null());
    }
}

#[tokio::test]
async fn selected_completion_info_and_position_encodings_gate_inline_items() {
    let dir = tempfile::tempdir().unwrap();
    // `😀` is 4 UTF-8 bytes and 2 UTF-16 code units.
    let kt_text = concat!(
        "class E {\n",
        "    val alphaTarget = 1\n",
        "    /* 😀 */ fun f() { val x = alp }\n",
        "}\n",
    );
    let expected_range_utf16 = json!({
        "start": {"line": 2, "character": 31},
        "end": {"line": 2, "character": 34},
    });
    let expected_range_utf8 = json!({
        "start": {"line": 2, "character": 33},
        "end": {"line": 2, "character": 36},
    });

    for (encoding, cursor_col, expected_range) in [
        (Encoding::Utf16, 34, expected_range_utf16.clone()),
        (Encoding::Utf8, 36, expected_range_utf8),
    ] {
        let mut router = inline_router(dir.path(), &[], encoding);
        let kt_uri = open(&mut router, &dir.path().join("E.kt"), true, kt_text);
        let ans = inline_at(
            &mut router,
            json!({
                "textDocument": {"uri": kt_uri},
                "position": {"line": 2, "character": cursor_col},
                "context": {"triggerKind": 1},
            }),
        )
        .await;
        assert_eq!(ans[0]["insertText"], "alphaTarget", "{encoding:?}: {ans}");
        assert_eq!(ans[0]["range"], expected_range, "{encoding:?}: {ans}");
    }

    // Exercise `selectedCompletionInfo` branches: matching prefix passes; bad range,
    // non-prefix text, or already-complete text returns `null`.
    let mut router = inline_router(dir.path(), &[], Encoding::Utf16);
    let kt_uri = open(&mut router, &dir.path().join("Sel.kt"), true, kt_text);

    let accepted = inline_at(
        &mut router,
        json!({
            "textDocument": {"uri": kt_uri},
            "position": {"line": 2, "character": 34},
            "context": {
                "triggerKind": 1,
                "selectedCompletionInfo": {
                    "range": expected_range_utf16,
                    "text": "alphaT",
                }
            },
        }),
    )
    .await;
    assert_eq!(accepted[0]["insertText"], "alphaTarget");

    let wrong_range = json!({
        "start": {"line": 2, "character": 30},
        "end": {"line": 2, "character": 34},
    });
    for (range, text) in [
        (wrong_range, "alphaT"),
        (expected_range_utf16.clone(), "other"),
        (expected_range_utf16, "alphaTarget"),
    ] {
        let rejected = inline_at(
            &mut router,
            json!({
                "textDocument": {"uri": kt_uri},
                "position": {"line": 2, "character": 34},
                "context": {
                    "triggerKind": 1,
                    "selectedCompletionInfo": {"range": range, "text": text},
                }
            }),
        )
        .await;
        assert!(rejected.is_null(), "text={text}: {rejected}");
    }
}
