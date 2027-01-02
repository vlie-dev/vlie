// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use gen_lsp_types::ParameterInformationLabel;
use vlie_lsp::assist::{parameters, signature_help};
use vlie_lsp::capabilities::CapabilityFilter;

#[test]
fn label_offsets_count_in_utf16_units() {
    let label = "f(é😀: Int, b: Int)";
    let first = label.find(',').unwrap() as u32;
    let second = label.find("b: Int").unwrap() as u32;
    let end = label.find(')').unwrap() as u32;
    let ranges = [(2, first), (second, end)];
    let encoded = parameters(label, &ranges, true);
    assert_eq!(encoded[0].label, ParameterInformationLabel::Tuple((2, 10)));
    assert_eq!(encoded[1].label, ParameterInformationLabel::Tuple((12, 18)));
    let plain = parameters(label, &ranges, false);
    assert_eq!(
        plain[0].label,
        ParameterInformationLabel::String("é😀: Int".into())
    );
}

/// REQ-8777, REQ-9878: each overload marks the parameter it passes the
/// argument at the cursor to, for a client that declares
/// `activeParameterSupport`; any other gets the active overload's alone.
#[test]
fn each_overload_marks_its_own_active_parameter() {
    let text = "fun g(a: Int, b: Int) {}\nfun g(b: Int, a: Int, c: Int) {}\nfun g() {}\n\
                fun f() { g(b = 1, a = 2) }\n";
    let mut db = vlie_salsa::TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let at = u32::try_from(text.find("1, a").unwrap()).unwrap();
    let help = vlie_ide_signature::signature_help(db.db(), file, at.into()).unwrap();
    for (support, each, active) in [
        (
            json!({"activeParameterSupport": true}),
            [json!(1), json!(0), json!(null)],
            json!(null),
        ),
        (json!({}), [json!(null), json!(null), json!(null)], json!(1)),
    ] {
        let capabilities = json!({"textDocument": {"signatureHelp": {
            "signatureInformation": support
        }}});
        let filter = CapabilityFilter::new();
        filter.set_client(capabilities);
        let shown = signature_help(help.clone(), filter.negotiated());
        let shown = serde_json::to_value(shown).unwrap();
        assert_eq!(shown["activeSignature"], json!(0), "{shown}");
        let found = [0, 1, 2].map(|index| shown["signatures"][index]["activeParameter"].clone());
        assert_eq!(found, each, "{shown}");
        assert_eq!(shown["activeParameter"], active, "{shown}");
    }
}

fn position_at(text: &str, needle: &str, delta: usize) -> serde_json::Value {
    let offset = text.find(needle).expect("needle in test source") + delta;
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |at| at + 1);
    json!({"line": line, "character": character})
}

async fn assist_call(
    router: &mut vlie_lsp::router::Router<vlie_lsp::server::ServerState>,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    use async_lsp::AnyRequest;
    use std::task::Poll;
    use tower::Service as _;

    let req: AnyRequest =
        serde_json::from_value(json!({"id": 1, "method": method, "params": params})).unwrap();
    std::future::poll_fn(|cx| match router.poll_ready(cx) {
        Poll::Ready(ready) => Poll::Ready(ready),
        Poll::Pending => Poll::Pending,
    })
    .await
    .unwrap();
    router.call(req).await.unwrap()
}

fn assist_router(
    root: &std::path::Path,
    files: &[(&str, &str)],
    capabilities: serde_json::Value,
) -> vlie_lsp::router::Router<vlie_lsp::server::ServerState> {
    let client = vlie_lsp_tests::state::closed_client();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client);
    vlie_lsp_tests::state::seed_in_memory_workspace(
        router.state_mut(),
        root,
        files,
        vlie_salsa::AvailabilityLevel::FullSemantic,
    );
    router
}

fn open_doc(
    router: &mut vlie_lsp::router::Router<vlie_lsp::server::ServerState>,
    path: &std::path::Path,
    kotlin: bool,
    text: &str,
) -> String {
    use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
    vlie_lsp_tests::state::register_in_memory_file(router.state_mut(), path, text);
    let uri = vlie_lsp::uri::from_path(path);
    let language_id = if kotlin {
        LanguageKind::Custom("kotlin".into())
    } else {
        LanguageKind::Java
    };
    router.state_mut().did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri.clone(),
            language_id,
            version: 1,
            text: text.to_owned(),
        },
    });
    uri.0
}

#[tokio::test]
async fn hover_renders_java_and_kotlin_declarations_and_null_on_comments_or_whitespace() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = assist_router(
        dir.path(),
        &[],
        json!({"textDocument": {"hover": {"contentFormat": ["markdown"]}}}),
    );

    let java_src = concat!(
        "// Leading file comment\n\n",
        "/** Java calculator service. */\n",
        "public class Calculator {\n",
        "    /** Adds two integers. */\n",
        "    public int add(int left, int right) { return left + right; }\n",
        "}\n",
    );
    let java_uri = open_doc(
        &mut router,
        &dir.path().join("Calculator.java"),
        false,
        java_src,
    );

    let class_hover = assist_call(
        &mut router,
        "textDocument/hover",
        json!({
            "textDocument": {"uri": java_uri},
            "position": position_at(java_src, "Calculator {", 2),
        }),
    )
    .await;
    assert_eq!(class_hover["contents"]["kind"], "markdown");
    let class_md = class_hover["contents"]["value"].as_str().unwrap();
    assert!(class_md.contains("Calculator"), "{class_hover}");
    assert!(
        class_md.contains("Java calculator service."),
        "{class_hover}"
    );

    let method_hover = assist_call(
        &mut router,
        "textDocument/hover",
        json!({
            "textDocument": {"uri": java_uri},
            "position": position_at(java_src, "add(int", 1),
        }),
    )
    .await;
    assert!(
        method_hover["contents"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Adds two integers.")),
        "{method_hover}"
    );

    // Comment and blank line positions return `null`.
    for pos in [
        json!({"line": 0, "character": 5}),
        json!({"line": 1, "character": 0}),
    ] {
        let none = assist_call(
            &mut router,
            "textDocument/hover",
            json!({"textDocument": {"uri": java_uri}, "position": pos}),
        )
        .await;
        assert!(none.is_null(), "expected null at {pos}: {none}");
    }

    let kt_src = concat!(
        "// Kotlin comment\n\n",
        "/** Kotlin greeter function. */\n",
        "fun greetUser(name: String): String = name\n",
    );
    let kt_uri = open_doc(&mut router, &dir.path().join("Greet.kt"), true, kt_src);
    let kt_hover = assist_call(
        &mut router,
        "textDocument/hover",
        json!({
            "textDocument": {"uri": kt_uri},
            "position": position_at(kt_src, "greetUser", 3),
        }),
    )
    .await;
    assert!(
        kt_hover["contents"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Kotlin greeter function.")),
        "{kt_hover}"
    );
    let kt_comment = assist_call(
        &mut router,
        "textDocument/hover",
        json!({"textDocument": {"uri": kt_uri}, "position": {"line": 0, "character": 4}}),
    )
    .await;
    assert!(kt_comment.is_null(), "{kt_comment}");
}

#[tokio::test(flavor = "multi_thread")]
async fn hover_serves_read_only_library_documents_and_refuses_signature_help_there() {
    use crate::handler_wire::Wire;
    use vlie_lsp_tests::wire::ServeWire as _;

    let mut wire = Wire::serve(|_| {});
    wire.initialize_full(json!({
        "workspace": {"textDocumentContent": {}},
        "textDocument": {"hover": {"contentFormat": ["markdown"]}}
    }))
    .await;
    let src = "class UseLib { String text; }\n";
    let uri = "file:///assist/UseLib.java";
    wire.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": src}}),
    )
    .await;
    wire.wait_for_usage_collection().await;

    wire.send_request(
        1,
        "textDocument/definition",
        json!({"textDocument": {"uri": uri}, "position": position_at(src, "String", 2)}),
    )
    .await;
    let def = wire.response(1).await;
    let lib_loc = &def["result"][0];
    let lib_uri = lib_loc["uri"].as_str().expect("vlie-lib URI");
    assert!(lib_uri.starts_with("vlie-lib:"), "{def}");

    wire.send_request(
        2,
        "textDocument/hover",
        json!({"textDocument": {"uri": lib_uri}, "position": lib_loc["range"]["start"]}),
    )
    .await;
    let hover = wire.response(2).await;
    assert!(
        hover["result"]["contents"]["value"]
            .as_str()
            .is_some_and(|md| md.contains("String")),
        "{hover}"
    );

    // Signature help on a read-only library document answers `null`.
    wire.send_request(
        3,
        "textDocument/signatureHelp",
        json!({"textDocument": {"uri": lib_uri}, "position": lib_loc["range"]["start"]}),
    )
    .await;
    let sig = wire.response(3).await;
    assert!(sig["result"].is_null(), "{sig}");
}

#[tokio::test]
async fn signature_help_tracks_commas_nested_calls_and_non_call_positions() {
    let dir = tempfile::tempdir().unwrap();
    let mut router = assist_router(
        dir.path(),
        &[],
        json!({"textDocument": {"signatureHelp": {"signatureInformation": {
            "activeParameterSupport": true
        }}}}),
    );

    let java_src = concat!(
        "class Calls {\n",
        "    int inner(int x, int y) { return x + y; }\n",
        "    int outer(int a, int b, int c) { return a + b + c; }\n",
        "    void test() {\n",
        "        outer(10, inner(20, 30), 40);\n",
        "        int plain = 5;\n",
        "    }\n",
        "}\n",
    );
    let java_uri = open_doc(&mut router, &dir.path().join("Calls.java"), false, java_src);

    for (needle, delta, expected_fn, expected_param) in [
        ("10, inner", 0, "outer", 0u64),
        ("inner(20", 0, "outer", 1),
        ("20, 30)", 0, "inner", 0),
        ("30), 40)", 0, "inner", 1),
        ("40);", 0, "outer", 2),
    ] {
        let help = assist_call(
            &mut router,
            "textDocument/signatureHelp",
            json!({
                "textDocument": {"uri": java_uri},
                "position": position_at(java_src, needle, delta),
            }),
        )
        .await;
        let active = help["activeSignature"].as_u64().unwrap() as usize;
        let sig = &help["signatures"][active];
        assert!(
            sig["label"].as_str().unwrap().contains(expected_fn),
            "{needle}: {help}"
        );
        assert_eq!(
            sig["activeParameter"].as_u64(),
            Some(expected_param),
            "{needle}: {help}"
        );
    }

    // Outside any call (statement without parens) -> `null`.
    let no_call = assist_call(
        &mut router,
        "textDocument/signatureHelp",
        json!({
            "textDocument": {"uri": java_uri},
            "position": position_at(java_src, "plain = 5", 2),
        }),
    )
    .await;
    assert!(no_call.is_null(), "{no_call}");

    let kt_src = concat!(
        "fun innerKt(x: Int, y: Int): Int = x + y\n",
        "fun outerKt(a: Int, b: Int, c: Int): Int = a + b + c\n",
        "fun runKt() {\n",
        "    outerKt(1, innerKt(2, 3), 4)\n",
        "    val plain = 9\n",
        "}\n",
    );
    let kt_uri = open_doc(&mut router, &dir.path().join("Calls.kt"), true, kt_src);
    for (needle, expected_fn, expected_param) in [
        ("1, innerKt", "outerKt", 0u64),
        ("2, 3)", "innerKt", 0),
        ("3), 4)", "innerKt", 1),
        ("4)", "outerKt", 2),
    ] {
        let help = assist_call(
            &mut router,
            "textDocument/signatureHelp",
            json!({
                "textDocument": {"uri": kt_uri},
                "position": position_at(kt_src, needle, 0),
            }),
        )
        .await;
        let active = help["activeSignature"].as_u64().unwrap() as usize;
        let sig = &help["signatures"][active];
        assert!(
            sig["label"].as_str().unwrap().contains(expected_fn),
            "{help}"
        );
        assert_eq!(sig["activeParameter"].as_u64(), Some(expected_param));
    }
    let kt_none = assist_call(
        &mut router,
        "textDocument/signatureHelp",
        json!({
            "textDocument": {"uri": kt_uri},
            "position": position_at(kt_src, "plain = 9", 2),
        }),
    )
    .await;
    assert!(kt_none.is_null());
}

#[tokio::test]
async fn document_links_and_resolve_handle_urls_and_doc_references_in_java_and_kotlin() {
    let root = std::path::Path::new("/virtual/assist-links");
    let helper_path = root.join("pkg/Target.java");
    let helper_uri = vlie_lsp::uri::from_path(&helper_path).0;

    let mut router = assist_router(
        root,
        &[(
            "pkg/Target.java",
            "package pkg;\npublic class Target {\n    public void run() {}\n}\n",
        )],
        json!({}),
    );

    let java_src = concat!(
        "package app;\n",
        "import pkg.Target;\n",
        "/** Visit https://example.com/java and {@link Target#run()}. */\n",
        "public class Linked {}\n",
    );
    let java_path = root.join("Linked.java");
    let java_uri = open_doc(&mut router, &java_path, false, java_src);
    let java_links = assist_call(
        &mut router,
        "textDocument/documentLink",
        json!({"textDocument": {"uri": java_uri}}),
    )
    .await;
    let java_arr = java_links.as_array().unwrap();
    assert!(
        java_arr
            .iter()
            .any(|l| l["target"] == "https://example.com/java" && l.get("data").is_none()),
        "{java_links}"
    );
    let lazy_java = java_arr
        .iter()
        .find(|l| l.get("target").is_none() && l.get("data").is_some())
        .cloned()
        .unwrap_or_else(|| panic!("expected lazy declaration link: {java_links}"));
    let resolved_java = assist_call(&mut router, "documentLink/resolve", lazy_java.clone()).await;
    assert!(
        resolved_java["target"]
            .as_str()
            .is_some_and(|u| u.starts_with(&helper_uri) && u.contains("#L")),
        "{resolved_java}"
    );

    // Editing the buffer invalidates the content hash, so resolving the stale link leaves
    // `target` unset instead of jumping to a shifted range.
    open_doc(
        &mut router,
        &java_path,
        false,
        "// shifted\npackage app;\npublic class Linked {}\n",
    );
    let stale_java = assist_call(&mut router, "documentLink/resolve", lazy_java).await;
    assert!(stale_java.get("target").is_none(), "{stale_java}");

    let kt_src = concat!(
        "package app\n",
        "import pkg.Target\n",
        "/** Guide at https://example.com/kotlin for [Target]. */\n",
        "class KtLinked\n",
    );
    let kt_uri = open_doc(&mut router, &root.join("KtLinked.kt"), true, kt_src);
    let kt_links = assist_call(
        &mut router,
        "textDocument/documentLink",
        json!({"textDocument": {"uri": kt_uri}}),
    )
    .await;
    let kt_arr = kt_links.as_array().unwrap();
    assert!(
        kt_arr
            .iter()
            .any(|l| l["target"] == "https://example.com/kotlin"),
        "{kt_links}"
    );
    let lazy_kt = kt_arr
        .iter()
        .find(|l| l.get("target").is_none() && l.get("data").is_some())
        .cloned()
        .unwrap_or_else(|| panic!("expected KDoc declaration link: {kt_links}"));
    let resolved_kt = assist_call(&mut router, "documentLink/resolve", lazy_kt).await;
    assert!(
        resolved_kt["target"]
            .as_str()
            .is_some_and(|u| u.starts_with(&helper_uri)),
        "{resolved_kt}"
    );
}
