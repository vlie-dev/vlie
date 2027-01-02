// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::{Layer as _, Service as _};
use vlie_lsp::partial::{PartialResults, PartialResultsLayer};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_salsa::AvailabilityLevel;

type Service = PartialResults<Router<ServerState>>;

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

fn pos(text: &str, needle: &str) -> Value {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{text}"));
    let before = &text[..offset];
    let line = before.bytes().filter(|&b| b == b'\n').count();
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let character = text[line_start..offset].encode_utf16().count();
    json!({"line": line, "character": character})
}

fn harness(
    dir: &Path,
    files: &[(&str, &str)],
    capabilities: Value,
) -> (Service, crate::handler_wire::Wire, Vec<Uri>) {
    let (client, wire) = crate::handler_wire::Wire::capture();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client.clone());
    let (canonical, _) = vlie_lsp_tests::state::seed_in_memory_workspace(
        router.state_mut(),
        dir,
        files,
        AvailabilityLevel::FullSemantic,
    );
    let mut uris = Vec::with_capacity(files.len());
    for &(name, text) in files {
        let file_uri = uri::from_path(&canonical.join(name));
        let lang = if name.ends_with(".java") {
            "java"
        } else {
            "kotlin"
        };
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {"uri": file_uri, "languageId": lang, "version": 1, "text": text}
            }),
        ));
        uris.push(file_uri);
    }
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    (PartialResultsLayer::new(client).layer(router), wire, uris)
}

#[tokio::test]
async fn document_symbol_switches_between_hierarchical_and_flat_forms_for_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
@Deprecated
public class Box {
    public int size;
    public Box() {}
    public int read() { return size; }
    public enum Kind { FAST }
}
";
    let kotlin = "\
package p
typealias Alias = KtHolder
class KtHolder(val count: Int) {
    companion object {
        fun create(): KtHolder = KtHolder(1)
    }
    @Deprecated(\"old\")
    fun legacy(): Int = count
}
fun topLevel(): Int = 0
";

    // 1. Hierarchical DocumentSymbol tree with tagSupport converting @Deprecated to tags: [1].
    let (mut hier, _wire, hier_uris) = harness(
        dir.path(),
        &[("Box.java", java), ("Holder.kt", kotlin)],
        json!({
            "textDocument": {"documentSymbol": {
                "hierarchicalDocumentSymbolSupport": true,
                "tagSupport": {"valueSet": [1]},
                "symbolKind": {"valueSet": (1..=26).collect::<Vec<i32>>()},
            }}
        }),
    );
    let java_tree = hier
        .call(req(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": hier_uris[0]}}),
        ))
        .await
        .unwrap();
    assert_eq!(java_tree[0]["name"], "Box");
    assert_eq!(java_tree[0]["tags"], json!([1]));
    assert!(java_tree[0].get("deprecated").is_none());
    let java_children: Vec<&str> = java_tree[0]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(java_children, ["size", "Box", "read", "Kind"]);

    let kt_tree = hier
        .call(req(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": hier_uris[1]}}),
        ))
        .await
        .unwrap();
    let kt_top: Vec<&str> = kt_tree
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(kt_top, ["Alias", "KtHolder", "topLevel"]);
    let kt_children = kt_tree[1]["children"].as_array().unwrap();
    assert!(kt_children.iter().any(|c| c["name"] == "Companion"));
    assert!(
        kt_children
            .iter()
            .any(|c| c["name"] == "legacy" && c["tags"] == json!([1]))
    );

    // 2. Flat SymbolInformation list when `hierarchicalDocumentSymbolSupport` is false,
    // preserving legacy `deprecated: true` when `tagSupport` is absent.
    let (mut flat, _wire, flat_uris) = harness(
        dir.path(),
        &[("Box.java", java), ("Holder.kt", kotlin)],
        json!({"textDocument": {"documentSymbol": {"hierarchicalDocumentSymbolSupport": false}}}),
    );
    let flat_java = flat
        .call(req(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": flat_uris[0]}}),
        ))
        .await
        .unwrap();
    let flat_list = flat_java.as_array().unwrap();
    assert!(flat_list.iter().all(|s| s.get("children").is_none()));
    assert_eq!(flat_list[0]["name"], "Box");
    assert_eq!(flat_list[0]["deprecated"], json!(true));
    assert!(flat_list[0].get("containerName").is_none());
    let read_sym = flat_list.iter().find(|s| s["name"] == "read").unwrap();
    assert_eq!(read_sym["containerName"], "Box");
    assert_eq!(read_sym["location"]["uri"], json!(flat_uris[0]));
    let enum_member = flat_list.iter().find(|s| s["name"] == "FAST").unwrap();
    assert_eq!(enum_member["containerName"], "Kind");

    let flat_kt = flat
        .call(req(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": flat_uris[1]}}),
        ))
        .await
        .unwrap();
    assert!(
        flat_kt
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "create" && s["containerName"] == "Companion")
    );
}

#[tokio::test]
async fn folding_range_honors_line_folding_only_and_range_limit_trimming() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
/*
 * Header block comment
 */
import java.io.File;
import java.io.IOException;

public class Folds {
    public int first() {
        return 1;
    }
    public int second() {
        return 2;
    }
}
";
    let kotlin = "\
/*
 * Kotlin comment
 */
import kotlin.math.abs
import kotlin.math.max

class KtFolds {
    fun run(): Int {
        return 1
    }
}
";

    // Full character offsets when `lineFoldingOnly` is false.
    let (mut detailed, _wire, uris) = harness(
        dir.path(),
        &[("Folds.java", java), ("KtFolds.kt", kotlin)],
        json!({"textDocument": {"foldingRange": {"lineFoldingOnly": false}}}),
    );
    let java_folds = detailed
        .call(req(
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": uris[0]}}),
        ))
        .await
        .unwrap();
    let folds = java_folds.as_array().unwrap();
    assert!(folds.len() >= 4, "{java_folds}");
    assert!(folds.iter().all(|f| f.get("startCharacter").is_some()));
    assert!(folds.iter().any(|f| f["kind"] == "comment"));
    assert!(folds.iter().any(|f| f["kind"] == "imports"));
    // Block folds keep the closing brace line visible (`endLine == close_brace_line - 1`).
    assert!(
        folds
            .iter()
            .any(|f| f.get("kind").is_none() && f["startLine"] == 7 && f["endLine"] == 8),
        "{java_folds}"
    );

    let kt_folds = detailed
        .call(req(
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": uris[1]}}),
        ))
        .await
        .unwrap();
    assert!(kt_folds.as_array().unwrap().len() >= 3);

    // `lineFoldingOnly: true` omits `startCharacter`, and `rangeLimit: 2` trims to 2 items.
    let (mut limited, _wire, lim_uris) = harness(
        dir.path(),
        &[("Folds.java", java)],
        json!({"textDocument": {"foldingRange": {"lineFoldingOnly": true, "rangeLimit": 2}}}),
    );
    let two = limited
        .call(req(
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": lim_uris[0]}}),
        ))
        .await
        .unwrap();
    let two_list = two.as_array().unwrap();
    assert_eq!(two_list.len(), 2);
    assert!(two_list.iter().all(|f| f.get("startCharacter").is_none()));

    // `rangeLimit: 0` short-circuits immediately to an empty list.
    let (mut zero, _wire, zero_uris) = harness(
        dir.path(),
        &[("Folds.java", java)],
        json!({"textDocument": {"foldingRange": {"rangeLimit": 0}}}),
    );
    let none = zero
        .call(req(
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": zero_uris[0]}}),
        ))
        .await
        .unwrap();
    assert_eq!(none, json!([]));
}

#[tokio::test]
async fn selection_range_and_linked_editing_range_cover_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
class Loops {
    int scan(boolean stop) {
        outer: while (true) {
            if (stop) break outer;
            continue outer;
        }
        solo: while (false) {}
        return 1;
    }
}
";
    let kotlin = "\
fun runBlock(b: () -> Unit) { b() }
fun loops(stop: Boolean): Int {
    loop@ while (true) {
        if (stop) break@loop
    }
    runBlock mark@{
        return@mark
    }
    return 0
}
";
    let (mut svc, _wire, uris) = harness(
        dir.path(),
        &[("Loops.java", java), ("Loops.kt", kotlin)],
        json!({}),
    );

    // 1. Multiple positions in `textDocument/selectionRange` return monotonically expanding chains.
    for (doc_uri, positions) in [
        (
            &uris[0],
            vec![pos(java, "stop) break"), pos(java, "return 1")],
        ),
        (
            &uris[1],
            vec![pos(kotlin, "stop) break"), pos(kotlin, "return 0")],
        ),
    ] {
        let sel = svc
            .call(req(
                "textDocument/selectionRange",
                json!({"textDocument": {"uri": doc_uri}, "positions": positions}),
            ))
            .await
            .unwrap();
        let chains = sel.as_array().unwrap();
        assert_eq!(chains.len(), 2);
        for chain in chains {
            let mut depth = 0usize;
            let mut cursor = chain;
            while let Some(parent) = cursor.get("parent") {
                let c_start = (
                    cursor["range"]["start"]["line"].as_u64().unwrap(),
                    cursor["range"]["start"]["character"].as_u64().unwrap(),
                );
                let p_start = (
                    parent["range"]["start"]["line"].as_u64().unwrap(),
                    parent["range"]["start"]["character"].as_u64().unwrap(),
                );
                assert!(p_start <= c_start, "parent must enclose child: {chain}");
                cursor = parent;
                depth += 1;
            }
            assert!(depth >= 3, "expected nested AST ancestors: {chain}");
        }
    }

    // 2. `textDocument/linkedEditingRange` links paired statement/lambda labels and returns null
    // on an unpaired label (`solo:`) or ordinary variable identifier.
    let java_linked = svc
        .call(req(
            "textDocument/linkedEditingRange",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "outer;")}),
        ))
        .await
        .unwrap();
    assert_eq!(java_linked["ranges"].as_array().unwrap().len(), 3);

    let solo = svc
        .call(req(
            "textDocument/linkedEditingRange",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "solo:")}),
        ))
        .await
        .unwrap();
    assert!(solo.is_null());

    let kt_loop_linked = svc
        .call(req(
            "textDocument/linkedEditingRange",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "loop\n")}),
        ))
        .await
        .unwrap();
    assert_eq!(kt_loop_linked["ranges"].as_array().unwrap().len(), 2);

    let kt_lambda_linked = svc
        .call(req(
            "textDocument/linkedEditingRange",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "mark@{")}),
        ))
        .await
        .unwrap();
    assert_eq!(kt_lambda_linked["ranges"].as_array().unwrap().len(), 2);

    let not_label = svc
        .call(req(
            "textDocument/linkedEditingRange",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "stop: Boolean")}),
        ))
        .await
        .unwrap();
    assert!(not_label.is_null());
}

#[tokio::test]
async fn document_links_and_workspace_symbol_filtering_and_partial_streaming() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
/** Docs at https://vlie.dev/guide and {@link AlphaWidget}. */
@Deprecated
public class AlphaWidget {
    public void paintWidget() {}
}
";
    let kotlin = "\
package p
/** Kotlin docs [AlphaWidget]. */
class BetaWidget {
    fun renderWidget() {}
}
";
    let (mut svc, mut wire, uris) = harness(
        dir.path(),
        &[("AlphaWidget.java", java), ("BetaWidget.kt", kotlin)],
        json!({"workspace": {"symbol": {"tagSupport": {"valueSet": [1]}}}}),
    );

    // 1. Document links list immediate URL targets alongside lazy declaration links.
    let java_links = svc
        .call(req(
            "textDocument/documentLink",
            json!({"textDocument": {"uri": uris[0]}}),
        ))
        .await
        .unwrap();
    let links = java_links.as_array().unwrap();
    assert!(
        links
            .iter()
            .any(|l| l["target"] == "https://vlie.dev/guide")
    );
    let decl_link = links
        .iter()
        .find(|l| l.get("target").is_none())
        .unwrap()
        .clone();
    let resolved = svc
        .call(req("documentLink/resolve", decl_link))
        .await
        .unwrap();
    assert!(
        resolved["target"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{}#L", uris[0].0))
    );

    // 2. `workspace/symbol` filters across Java & Kotlin and streams via `partialResultToken`.
    let matched = svc
        .call(req("workspace/symbol", json!({"query": "Widget"})))
        .await
        .unwrap();
    let names: Vec<&str> = matched
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"AlphaWidget") && names.contains(&"BetaWidget"));
    assert!(names.contains(&"paintWidget") && names.contains(&"renderWidget"));
    let alpha = matched
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "AlphaWidget")
        .unwrap();
    assert_eq!(alpha["tags"], json!([1]));

    let empty = svc
        .call(req(
            "workspace/symbol",
            json!({"query": "NoSuchDeclarationAnywhere"}),
        ))
        .await
        .unwrap();
    assert_eq!(empty, json!([]));

    let streamed = svc
        .call(req(
            "workspace/symbol",
            json!({"query": "BetaWidget", "partialResultToken": "ws-sym"}),
        ))
        .await
        .unwrap();
    assert_eq!(streamed, json!([]));
    let progress = wire
        .until(|m| m["method"] == "$/progress" && m["params"]["token"] == "ws-sym")
        .await;
    assert_eq!(progress["params"]["value"][0]["name"], "BetaWidget");
}
