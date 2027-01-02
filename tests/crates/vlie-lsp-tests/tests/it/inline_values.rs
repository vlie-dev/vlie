// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::Service as _;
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

fn line_range(line: u32, end_col: u32) -> Value {
    json!({"start": {"line": line, "character": 0}, "end": {"line": line, "character": end_col}})
}

fn setup(dir: &Path, files: &[(&str, &str)]) -> (Router<ServerState>, Vec<Uri>) {
    let client = vlie_lsp_tests::state::closed_client();
    let mut router = vlie_lsp::router(client);
    let mut uris = Vec::with_capacity(files.len());
    for &(name, text) in files {
        let file_uri = uri::from_path(&dir.join(name));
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

#[tokio::test]
async fn java_and_kotlin_inline_values_track_scope_shadowing_and_stop_line() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
class Calc {
    int compute(int param) {
        int step = param + 1;
        int doubled = step * 2;
        int result = doubled;
        int later = result + 5;
        return later;
    }
}
";
    let kotlin = "\
fun runBlock(block: () -> Unit) {}
fun compute(x: Int): Int {
    val outer = x
    runBlock {
        val x = 2
        val inner = x + outer
        return inner
    }
    return outer
}
";
    let (mut router, uris) = setup(dir.path(), &[("Calc.java", java), ("Calc.kt", kotlin)]);

    let java_values = router
        .call(req(
            "textDocument/inlineValue",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 10, "character": 0}
                },
                "context": {"frameId": 1, "stoppedLocation": line_range(4, 30)},
            }),
        ))
        .await
        .unwrap();
    let java_found: Vec<(&str, u64)> = java_values
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            assert_eq!(v["caseSensitiveLookup"], json!(true));
            (
                v["variableName"].as_str().unwrap(),
                v["range"]["start"]["line"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        java_found,
        [
            ("param", 1),
            ("step", 2),
            ("param", 2),
            ("doubled", 3),
            ("step", 3),
            ("doubled", 4),
        ]
    );

    let kt_values = router
        .call(req(
            "textDocument/inlineValue",
            json!({
                "textDocument": {"uri": uris[1]},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 12, "character": 0}
                },
                "context": {"frameId": 2, "stoppedLocation": line_range(6, 20)},
            }),
        ))
        .await
        .unwrap();
    let kt_found: Vec<(&str, u64)> = kt_values
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["variableName"].as_str().unwrap(),
                v["range"]["start"]["line"].as_u64().unwrap(),
            )
        })
        .collect();
    assert!(kt_found.contains(&("outer", 2)) && kt_found.contains(&("outer", 5)));
    assert!(kt_found.contains(&("x", 4)) && kt_found.contains(&("inner", 5)));
    assert!(!kt_found.contains(&("x", 1)) && !kt_found.contains(&("x", 2)));
}

#[tokio::test]
async fn viewport_range_boundaries_non_body_stops_and_missing_documents() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
class Sample {
    int field;
    int work(int a) {
        int b = a + 1;
        int c = b + 2;
        return c;
    }
}
";
    let (mut router, uris) = setup(dir.path(), &[("Sample.java", java)]);

    let clipped = router
        .call(req(
            "textDocument/inlineValue",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {
                    "start": {"line": 3, "character": 40},
                    "end": {"line": 3, "character": 0}
                },
                "context": {"frameId": 0, "stoppedLocation": line_range(5, 18)},
            }),
        ))
        .await
        .unwrap();
    let clipped_names: Vec<&str> = clipped
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["variableName"].as_str().unwrap())
        .collect();
    assert_eq!(clipped_names, ["b", "a"]);

    let on_field = router
        .call(req(
            "textDocument/inlineValue",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 8, "character": 0}},
                "context": {"frameId": 0, "stoppedLocation": line_range(1, 15)},
            }),
        ))
        .await
        .unwrap();
    assert_eq!(on_field, json!([]));

    let missing = uri::from_path(&dir.path().join("Missing.java"));
    let absent = router
        .call(req(
            "textDocument/inlineValue",
            json!({
                "textDocument": {"uri": missing},
                "range": line_range(0, 10),
                "context": {"frameId": 0, "stoppedLocation": line_range(0, 5)},
            }),
        ))
        .await
        .unwrap();
    assert!(absent.is_null());
}
