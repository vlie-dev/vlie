// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;
use std::task::Poll;

use async_lsp::AnyRequest;
use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, Position, TextDocumentItem};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::position::PositionCodec;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_lsp_tests::state::closed_client;
use vlie_parse_queries::LineIndex;
use vlie_salsa::{AvailabilityLevel, Db as _, Workspace};

fn fmt_router() -> Router<ServerState> {
    let mut router = vlie_lsp::router(closed_client());
    let state = router.state_mut();
    let empty = Workspace::new(&state.workspace.db, Arc::from([]));
    state.workspace.db.set_workspace(empty);
    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::Lexical);
    router
}

fn open(router: &mut Router<ServerState>, path: &Path, kotlin: bool, text: &str) -> String {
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

fn apply_edits(source: &str, edits: &[Value]) -> String {
    let lines = LineIndex::new(source);
    let codec = PositionCodec::new(vlie_lsp::position::Encoding::Utf16, source, &lines);
    let mut byte_edits: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|edit| {
            let start = Position::new(
                edit["range"]["start"]["line"].as_u64().unwrap() as u32,
                edit["range"]["start"]["character"].as_u64().unwrap() as u32,
            );
            let end = Position::new(
                edit["range"]["end"]["line"].as_u64().unwrap() as u32,
                edit["range"]["end"]["character"].as_u64().unwrap() as u32,
            );
            (
                codec.offset(start) as usize,
                codec.offset(end) as usize,
                edit["newText"].as_str().unwrap(),
            )
        })
        .collect();
    byte_edits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut out = source.to_owned();
    for (start, end, replacement) in byte_edits {
        out.replace_range(start..end, replacement);
    }
    out
}

#[tokio::test]
async fn full_formatting_formats_java_and_kotlin_and_returns_empty_when_clean() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = fmt_router();

    let java_ugly = "class   Sample{int   x=1+2;void  run( ){return;}}\n";
    let java_uri = open(
        &mut router,
        &dir.path().join("Sample.java"),
        false,
        java_ugly,
    );
    let java_edits = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": java_uri},
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let formatted_java = apply_edits(java_ugly, java_edits.as_array().unwrap());
    assert_eq!(
        formatted_java,
        "class Sample {\n    int x = 1 + 2;\n    void run() {\n        return;\n    }\n}\n"
    );

    // Re-opening with the already-formatted text yields a no-op empty `[]` edit list.
    open(
        &mut router,
        &dir.path().join("Sample.java"),
        false,
        &formatted_java,
    );
    let noop_java = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": java_uri},
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    assert_eq!(noop_java, json!([]));

    let kt_ugly = "class  Greeter(val  name:String){fun  hi():String{return   name}}\n";
    let kt_uri = open(&mut router, &dir.path().join("Greeter.kt"), true, kt_ugly);
    let kt_edits = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": kt_uri},
            "options": {"tabSize": 2, "insertSpaces": true},
        }),
    )
    .await;
    let formatted_kt = apply_edits(kt_ugly, kt_edits.as_array().unwrap());
    assert!(
        formatted_kt.contains("class Greeter(val name: String)"),
        "{formatted_kt}"
    );
    assert!(
        formatted_kt.contains("\n  fun hi(): String"),
        "{formatted_kt}"
    );

    open(
        &mut router,
        &dir.path().join("Greeter.kt"),
        true,
        &formatted_kt,
    );
    let noop_kt = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": kt_uri},
            "options": {"tabSize": 2, "insertSpaces": true},
        }),
    )
    .await;
    assert_eq!(noop_kt, json!([]));
}

#[tokio::test]
async fn range_and_ranges_formatting_scope_edits_in_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = fmt_router();

    // Line 1 needs formatting; line 2 stays untouched outside the requested range.
    let java_src = concat!(
        "class R {\n",
        "    int   first=1+2;\n",
        "    int   second=3+4;\n",
        "    int   third=5+6;\n",
        "}\n",
    );
    let java_uri = open(&mut router, &dir.path().join("R.java"), false, java_src);
    let single_edits = call(
        &mut router,
        "textDocument/rangeFormatting",
        json!({
            "textDocument": {"uri": java_uri},
            "range": {
                "start": {"line": 1, "character": 0},
                "end": {"line": 1, "character": 20},
            },
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let after_single = apply_edits(java_src, single_edits.as_array().unwrap());
    assert!(
        after_single.contains("int first = 1 + 2;"),
        "{after_single}"
    );
    assert!(after_single.contains("int   second=3+4;"), "{after_single}");

    // Multi-range formatting formats lines 1 and 3 while leaving line 2 untouched.
    let multi_edits = call(
        &mut router,
        "textDocument/rangesFormatting",
        json!({
            "textDocument": {"uri": java_uri},
            "ranges": [
                {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 20}},
                {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 20}},
            ],
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let after_multi = apply_edits(java_src, multi_edits.as_array().unwrap());
    assert!(after_multi.contains("int first = 1 + 2;"), "{after_multi}");
    assert!(after_multi.contains("int   second=3+4;"), "{after_multi}");
    assert!(after_multi.contains("int third = 5 + 6;"), "{after_multi}");

    // Kotlin single-range and multi-range formatting, plus already-formatted range no-op.
    let kt_src = concat!(
        "class K {\n",
        "    val   a=1+2\n",
        "    val   b=3+4\n",
        "    val   c=5+6\n",
        "}\n",
    );
    let kt_uri = open(&mut router, &dir.path().join("K.kt"), true, kt_src);
    let kt_multi = call(
        &mut router,
        "textDocument/rangesFormatting",
        json!({
            "textDocument": {"uri": kt_uri},
            "ranges": [
                {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 15}},
                {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 15}},
            ],
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let after_kt = apply_edits(kt_src, kt_multi.as_array().unwrap());
    assert!(after_kt.contains("val a = 1 + 2"), "{after_kt}");
    assert!(after_kt.contains("val   b=3+4"), "{after_kt}");
    assert!(after_kt.contains("val c = 5 + 6"), "{after_kt}");

    open(&mut router, &dir.path().join("K.kt"), true, &after_kt);
    let noop_range = call(
        &mut router,
        "textDocument/rangeFormatting",
        json!({
            "textDocument": {"uri": kt_uri},
            "range": {
                "start": {"line": 1, "character": 0},
                "end": {"line": 1, "character": 17},
            },
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    assert_eq!(noop_range, json!([]));
}

#[tokio::test]
async fn on_type_formatting_indents_newline_and_closing_brace_in_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = fmt_router();

    // Java `\n` inside an unindented method body indents line 2 to 8 spaces.
    let java_nl = "class T {\n    void f() {\nint x = 1;\n    }\n}\n";
    let java_uri = open(&mut router, &dir.path().join("T.java"), false, java_nl);
    let nl_edits = call(
        &mut router,
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": {"uri": java_uri},
            "position": {"line": 2, "character": 0},
            "ch": "\n",
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    assert_eq!(
        apply_edits(java_nl, nl_edits.as_array().unwrap()),
        "class T {\n    void f() {\n        int x = 1;\n    }\n}\n"
    );

    // Java `}` over-indented on its own line outdents to 4 spaces; `}` after code on the
    // same line is left untouched (`[]`).
    let java_brace = "class B {\n    void f() {\n        int x = 1;\n        }\n}\n";
    let brace_uri = open(&mut router, &dir.path().join("B.java"), false, java_brace);
    let brace_edits = call(
        &mut router,
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": {"uri": brace_uri},
            "position": {"line": 3, "character": 9},
            "ch": "}",
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    assert_eq!(
        apply_edits(java_brace, brace_edits.as_array().unwrap()),
        "class B {\n    void f() {\n        int x = 1;\n    }\n}\n"
    );

    let inline_brace = "class Inline {\n    void f() {\n        if (true) { return; }\n    }\n}\n";
    let inline_uri = open(
        &mut router,
        &dir.path().join("Inline.java"),
        false,
        inline_brace,
    );
    let inline_edits = call(
        &mut router,
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": {"uri": inline_uri},
            "position": {"line": 2, "character": 29},
            "ch": "}",
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    assert_eq!(inline_edits, json!([]));

    // Kotlin `\n` and `}` triggers.
    let kt_nl = "class Kt {\n    fun f() {\nval x = 1\n        }\n}\n";
    let kt_uri = open(&mut router, &dir.path().join("Kt.kt"), true, kt_nl);
    let kt_nl_edits = call(
        &mut router,
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": {"uri": kt_uri},
            "position": {"line": 2, "character": 0},
            "ch": "\n",
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let kt_after_nl = apply_edits(kt_nl, kt_nl_edits.as_array().unwrap());
    assert!(
        kt_after_nl.contains("\n        val x = 1\n"),
        "{kt_after_nl}"
    );

    let kt_brace_edits = call(
        &mut router,
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": {"uri": kt_uri},
            "position": {"line": 3, "character": 9},
            "ch": "}",
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let kt_after_brace = apply_edits(kt_nl, kt_brace_edits.as_array().unwrap());
    assert!(kt_after_brace.contains("\n    }\n}\n"), "{kt_after_brace}");
}

#[tokio::test]
async fn will_save_wait_until_vlie_toml_overrides_and_syntax_error_preservation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".vlie.toml"),
        concat!(
            "[format]\n",
            "indent_style = \"space\"\n",
            "indent_width = 2\n",
            "\n",
            "[format.kotlin]\n",
            "indent_style = \"tab\"\n",
        ),
    )
    .unwrap();

    let mut router = fmt_router();
    let java_src = "class SaveMe{int x=1;}\n";
    let java_uri = open(
        &mut router,
        &dir.path().join("SaveMe.java"),
        false,
        java_src,
    );
    let kt_src = "class KtSave{val x=1}\n";
    let kt_uri = open(&mut router, &dir.path().join("KtSave.kt"), true, kt_src);

    // 1. `settings.format_on_save == false` (default) -> answers `null` without formatting.
    assert!(!router.state().settings.format_on_save);
    for target in [&java_uri, &kt_uri] {
        let skipped = call(
            &mut router,
            "textDocument/willSaveWaitUntil",
            json!({"textDocument": {"uri": target}, "reason": 1}),
        )
        .await;
        assert!(skipped.is_null(), "{target}: {skipped}");
    }

    // 2. `settings.format_on_save == true` -> formats using `.vlie.toml` `[format]`
    //    (2 spaces for Java, tabs for Kotlin), overriding editor `tabSize: 4`.
    router.state_mut().settings.format_on_save = true;
    let saved_java = call(
        &mut router,
        "textDocument/willSaveWaitUntil",
        json!({"textDocument": {"uri": java_uri}, "reason": 1}),
    )
    .await;
    let formatted_java = apply_edits(java_src, saved_java.as_array().unwrap());
    assert_eq!(formatted_java, "class SaveMe {\n  int x = 1;\n}\n");

    let saved_kt = call(
        &mut router,
        "textDocument/willSaveWaitUntil",
        json!({"textDocument": {"uri": kt_uri}, "reason": 1}),
    )
    .await;
    let formatted_kt = apply_edits(kt_src, saved_kt.as_array().unwrap());
    assert_eq!(formatted_kt, "class KtSave {\n\tval x = 1\n}\n");

    // Once already formatted, `willSaveWaitUntil` answers `null` (`None`).
    open(
        &mut router,
        &dir.path().join("SaveMe.java"),
        false,
        &formatted_java,
    );
    let saved_clean = call(
        &mut router,
        "textDocument/willSaveWaitUntil",
        json!({"textDocument": {"uri": java_uri}, "reason": 1}),
    )
    .await;
    assert!(saved_clean.is_null(), "{saved_clean}");

    // 3. Syntax errors are preserved verbatim without dropping broken tokens, and missing
    //    documents return `null`.
    let broken_java = "class Broken{int ok=1; ??? @@@ }\n";
    let broken_java_uri = open(
        &mut router,
        &dir.path().join("Broken.java"),
        false,
        broken_java,
    );
    let broken_edits = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": broken_java_uri},
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let preserved_java = apply_edits(broken_java, broken_edits.as_array().unwrap());
    assert!(preserved_java.contains("??? @@@"), "{preserved_java}");
    assert!(preserved_java.contains("int ok = 1;"), "{preserved_java}");

    let broken_kt = "class BrokenKt{val ok=1\nfun bad( = ###}\n";
    let broken_kt_uri = open(&mut router, &dir.path().join("Broken.kt"), true, broken_kt);
    let broken_kt_edits = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": broken_kt_uri},
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    let preserved_kt = apply_edits(broken_kt, broken_kt_edits.as_array().unwrap());
    assert!(preserved_kt.contains("fun bad( = ###"), "{preserved_kt}");

    let missing = call(
        &mut router,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": "file:///missing/Gone.java"},
            "options": {"tabSize": 4, "insertSpaces": true},
        }),
    )
    .await;
    assert!(missing.is_null());
}
