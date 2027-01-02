// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::Service as _;
use vlie_core::ContentHash;
use vlie_lsp::lenses::SHOW_REFERENCES;
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_salsa::AvailabilityLevel;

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

fn setup(
    dir: &Path,
    files: &[(&str, &str)],
    capabilities: Value,
) -> (Router<ServerState>, Vec<Uri>) {
    let client = vlie_lsp_tests::state::closed_client();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client);
    let (canonical, _) = vlie_lsp_tests::state::seed_in_memory_workspace(
        router.state_mut(),
        dir,
        files,
        AvailabilityLevel::FullSemantic,
    );
    let mut uris = Vec::with_capacity(files.len());
    for &(name, text) in files {
        let file_uri = uri::from_path(&canonical.join(name));
        let language = if name.ends_with(".java") {
            "java"
        } else {
            "kotlin"
        };
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": file_uri,
                    "languageId": language,
                    "version": 1,
                    "text": text,
                }
            }),
        ));
        uris.push(file_uri);
    }
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    (router, uris)
}

fn lazy_caps() -> Value {
    json!({"textDocument": {"codeLens": {"resolveSupport": {"properties": ["command"]}}}})
}

#[tokio::test]
async fn java_and_kotlin_code_lenses_count_references_and_implementations() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
public interface Shape {
    int area();
}
public class Square implements Shape {
    int side;
    public int area() { return side * side; }
    public static void main(String[] args) {
        Shape s = new Square();
        s.area();
    }
}
";
    let kotlin = "\
package p
class Rect : Shape {
    override fun area(): Int = 4
}
fun main() {
    val first: Shape = Rect()
    first.area()
}
";
    // 1. Eager client without resolveSupport gets every lens command populated upfront.
    let (mut eager, eager_uris) = setup(
        dir.path(),
        &[("Shape.java", java), ("Rect.kt", kotlin)],
        json!({}),
    );
    let eager_list = eager
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": eager_uris[0]}}),
        ))
        .await
        .unwrap();
    let eager_titles: Vec<&str> = eager_list
        .as_array()
        .unwrap()
        .iter()
        .map(|lens| {
            assert_eq!(lens["command"]["command"], json!(SHOW_REFERENCES));
            lens["command"]["title"].as_str().unwrap()
        })
        .collect();
    assert!(
        eager_titles.contains(&"2 implementations"),
        "{eager_titles:?}"
    );
    assert!(eager_titles.contains(&"0 references"), "{eager_titles:?}");

    // 2. Lazy client lists lenses without command and resolves counts on demand.
    let (mut lazy, lazy_uris) = setup(
        dir.path(),
        &[("Shape.java", java), ("Rect.kt", kotlin)],
        lazy_caps(),
    );
    let java_lenses = lazy
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": lazy_uris[0]}}),
        ))
        .await
        .unwrap();
    let mut java_resolved = Vec::new();
    for lens in java_lenses.as_array().unwrap() {
        assert!(lens.get("command").is_none());
        let resolved = lazy
            .call(req("codeLens/resolve", lens.clone()))
            .await
            .unwrap();
        let args = resolved["command"]["arguments"].as_array().unwrap();
        assert_eq!(args[0], json!(lazy_uris[0]));
        assert_eq!(args[1], resolved["range"]["start"]);
        assert!(args[2].is_array());
        java_resolved.push((
            resolved["range"]["start"]["line"].as_u64().unwrap(),
            resolved["command"]["title"].as_str().unwrap().to_owned(),
            args[2].as_array().unwrap().len(),
        ));
    }
    // `Shape` on line 1 has 4 references (Square, main Shape, Rect, Kt main Shape)
    // and 2 implementations (Square and Rect); `main` on line 7 has 0 references.
    assert!(
        java_resolved
            .iter()
            .any(|(line, title, count)| *line == 1 && title == "2 implementations" && *count == 2),
        "{java_resolved:?}"
    );
    assert!(
        java_resolved
            .iter()
            .any(|(line, title, count)| *line == 7 && title == "0 references" && *count == 0),
        "{java_resolved:?}"
    );

    // Kotlin `Rect` has 1 reference (`Rect()` in Kotlin `main`), testing singular noun.
    let kt_lenses = lazy
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": lazy_uris[1]}}),
        ))
        .await
        .unwrap();
    let rect_resolved = lazy
        .call(req("codeLens/resolve", kt_lenses[0].clone()))
        .await
        .unwrap();
    assert_eq!(rect_resolved["command"]["title"], "1 reference");
    assert_eq!(
        rect_resolved["command"]["arguments"][2]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn resolving_after_non_moving_edit_succeeds_while_shifted_or_deleted_fails() {
    let dir = tempfile::tempdir().unwrap();
    let kotlin = "\
open class Target {
    open fun ping(): Int = 1
}
fun useOne(t: Target): Int = t.ping()
";
    let (mut router, uris) = setup(dir.path(), &[("Target.kt", kotlin)], lazy_caps());
    let listed = router
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": uris[0]}}),
        ))
        .await
        .unwrap();
    let ping_lens = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|lens| lens["range"]["start"]["line"] == 1)
        .unwrap()
        .clone();

    // Appending a second caller below `ping` changes content hash without moving `ping`,
    // so resolve succeeds and reflects the updated 2 references.
    let appended = format!("{kotlin}fun useTwo(t: Target): Int = t.ping()\n");
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 2},
            "contentChanges": [{"text": appended}],
        }),
    ));
    let updated = router
        .call(req("codeLens/resolve", ping_lens.clone()))
        .await
        .unwrap();
    assert_eq!(updated["command"]["title"], "2 references");

    // Prepending a line above `Target` shifts `ping`'s range, making the listed lens stale.
    let shifted = format!("// header line\n{kotlin}");
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 3},
            "contentChanges": [{"text": shifted}],
        }),
    ));
    let moved_err = router
        .call(req("codeLens/resolve", ping_lens.clone()))
        .await
        .unwrap_err();
    assert_eq!(moved_err.code, ErrorCode::CONTENT_MODIFIED);

    // Deleting `ping` entirely also refuses the stale lens with CONTENT_MODIFIED.
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 4},
            "contentChanges": [{"text": "open class Target {}\n"}],
        }),
    ));
    let deleted_err = router
        .call(req("codeLens/resolve", ping_lens))
        .await
        .unwrap_err();
    assert_eq!(deleted_err.code, ErrorCode::CONTENT_MODIFIED);
}

#[tokio::test]
async fn document_removal_poison_and_malformed_payloads_handle_resolve_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let java = "class Ephemeral {\n    int count() { return 1; }\n}\n";
    let (mut router, uris) = setup(
        dir.path(),
        &[("Ephemeral.java", java), ("Poisoned.java", java)],
        lazy_caps(),
    );
    let eph_lens = router
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": uris[0]}}),
        ))
        .await
        .unwrap()[0]
        .clone();

    // Missing data, wrong ResolveItem variant, or an already resolved command returns unchanged.
    let mut no_data = eph_lens.clone();
    no_data.as_object_mut().unwrap().remove("data");
    assert_eq!(
        router
            .call(req("codeLens/resolve", no_data.clone()))
            .await
            .unwrap(),
        no_data
    );
    let mut wrong_item = eph_lens.clone();
    wrong_item["data"] =
        ResolveData::new(&uris[0], &ContentHash::of(java), ResolveItem::DocumentLink)
            .to_value()
            .unwrap();
    assert_eq!(
        router
            .call(req("codeLens/resolve", wrong_item.clone()))
            .await
            .unwrap(),
        wrong_item
    );

    // Closing an unsaved-only document deletes it from the workspace; listing returns null
    // and resolving the previously listed lens fails with CONTENT_MODIFIED.
    let _ = router.notify(note(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uris[0]}}),
    ));
    assert!(
        router
            .call(req(
                "textDocument/codeLens",
                json!({"textDocument": {"uri": uris[0]}}),
            ))
            .await
            .unwrap()
            .is_null()
    );
    let closed_err = router
        .call(req("codeLens/resolve", eph_lens))
        .await
        .unwrap_err();
    assert_eq!(closed_err.code, ErrorCode::CONTENT_MODIFIED);

    // Poisoning `Poisoned.java` via a reversed-range edit refuses both list and resolve.
    let poison_lens = router
        .call(req(
            "textDocument/codeLens",
            json!({"textDocument": {"uri": uris[1]}}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[1], "version": 2},
            "contentChanges": [{
                "range": {"start": {"line": 1, "character": 5}, "end": {"line": 0, "character": 2}},
                "text": "x",
            }],
        }),
    ));
    assert_eq!(
        router
            .call(req("codeLens/resolve", poison_lens))
            .await
            .unwrap_err()
            .code,
        ErrorCode::CONTENT_MODIFIED
    );
}
