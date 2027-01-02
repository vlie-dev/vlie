// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::Service as _;
use vlie_core::{ContentHash, Language};
use vlie_ide_declaration_rendering::library::document_archive;
use vlie_ide_decorations::inlay_hints::HintKinds;
use vlie_lsp::inlay::language_of;
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_lsp::workspace::EditorSettings;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry};

#[test]
fn encoded_file_uri_uses_document_language() {
    assert_eq!(
        language_of(&Uri("file:///w/A%2Ekt".into())),
        Some(Language::Kotlin)
    );
    assert_eq!(
        language_of(&Uri("file:///w/a.kts".into())),
        Some(Language::KotlinScript)
    );
    assert_eq!(
        language_of(&Uri("file:///w/A.java".into())),
        Some(Language::Java)
    );
    assert_eq!(language_of(&Uri("file:///w/A.txt".into())), None);
    assert_eq!(language_of(&Uri("vlie-lib:///A.java".into())), None);
}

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

fn label_text(hint: &Value) -> String {
    match &hint["label"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["value"].as_str())
            .collect(),
        _ => String::new(),
    }
}

fn whole_range() -> Value {
    json!({"start": {"line": 0, "character": 0}, "end": {"line": 100, "character": 0}})
}

fn router_with(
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

#[tokio::test]
async fn java_and_kotlin_hints_cover_types_parameters_receivers_and_returns() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
class Box {}
interface Sizer { int size(Box b); }
class Demo {
    void send(int timeout) {}
    void run() {
        var box = new Box();
        Sizer fn = item -> 1;
        send(30);
    }
}
";
    let kotlin = "\
/** Builder receiver docs. */
class Dsl
fun <T> dsl(block: Dsl.() -> T) {}
fun connect(timeout: Int) {}
fun demo() {
    val count = 1
    connect(25)
    dsl {
        42
    }
}
";
    let resolve_caps = json!({
        "textDocument": {
            "inlayHint": {"resolveSupport": {"properties": ["tooltip", "label.location"]}}
        }
    });
    let (mut router, uris) = router_with(
        dir.path(),
        &[("Demo.java", java), ("Demo.kt", kotlin)],
        resolve_caps,
    );

    let java_hints = router
        .call(req(
            "textDocument/inlayHint",
            json!({"textDocument": {"uri": uris[0]}, "range": whole_range()}),
        ))
        .await
        .unwrap();
    let java_items: Vec<(String, Option<u64>, bool, bool)> = java_hints
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                label_text(h),
                h["kind"].as_u64(),
                h["paddingLeft"].as_bool().unwrap(),
                h["paddingRight"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        java_items,
        [
            (": Box".to_owned(), Some(1), false, false),
            (": Box".to_owned(), Some(1), false, false),
            ("timeout:".to_owned(), Some(2), false, true),
        ]
    );

    let kt_hints = router
        .call(req(
            "textDocument/inlayHint",
            json!({"textDocument": {"uri": uris[1]}, "range": whole_range()}),
        ))
        .await
        .unwrap();
    let kt_items: Vec<(String, Option<u64>, bool, bool)> = kt_hints
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                label_text(h),
                h["kind"].as_u64(),
                h["paddingLeft"].as_bool().unwrap(),
                h["paddingRight"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kt_items,
        [
            (": Int".to_owned(), Some(1), false, false),
            ("timeout:".to_owned(), Some(2), false, true),
            ("this: Dsl".to_owned(), Some(1), true, true),
            ("^dsl".to_owned(), None, false, true),
        ]
    );
}

#[tokio::test]
async fn range_clipping_reversed_bounds_library_and_missing_documents() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
class Box {}
class Clip {
    void take(int first) {}
    void top() { var a = new Box(); }
    void bottom() { take(9); }
}
";
    let (mut router, uris) = router_with(dir.path(), &[("Clip.java", java)], json!({}));

    let top_only = router
        .call(req(
            "textDocument/inlayHint",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {
                    "start": {"line": 3, "character": 0},
                    "end": {"line": 3, "character": 40}
                },
            }),
        ))
        .await
        .unwrap();
    assert_eq!(top_only.as_array().unwrap().len(), 1);
    assert_eq!(label_text(&top_only[0]), ": Box");

    let reversed = router
        .call(req(
            "textDocument/inlayHint",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {
                    "start": {"line": 4, "character": 40},
                    "end": {"line": 4, "character": 0}
                },
            }),
        ))
        .await
        .unwrap();
    assert_eq!(reversed.as_array().unwrap().len(), 1);
    assert_eq!(label_text(&reversed[0]), "first:");

    let missing = uri::from_path(&dir.path().join("Absent.java"));
    assert!(
        router
            .call(req(
                "textDocument/inlayHint",
                json!({"textDocument": {"uri": missing}, "range": whole_range()}),
            ))
            .await
            .unwrap()
            .is_null()
    );

    let jar_path = dir.path().join("tiny.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
    zip.start_file("p/Tiny.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 5];
    for (idx, text) in [(2u16, "p/Tiny"), (4, "java/lang/Object")] {
        bytes.push(7);
        bytes.extend_from_slice(&idx.to_be_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&u16::try_from(text.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    for word in [0x21u16, 1, 3, 0, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    zip.write_all(&bytes).unwrap();
    zip.finish().unwrap();
    let digest = vlie_runtime::hash_archive(&jar_path).unwrap();
    let entry = JarEntry::new(jar_path, *digest.as_bytes());
    let lib_uri = uri::library(&format!("{}/p/Tiny.java", document_archive(&entry)));
    {
        let db = &mut router.state_mut().workspace.db;
        let cp = ClasspathInput::new(db, vec![entry].into());
        db.set_classpath(cp);
    }
    let lib_hints = router
        .call(req(
            "textDocument/inlayHint",
            json!({"textDocument": {"uri": lib_uri}, "range": whole_range()}),
        ))
        .await
        .unwrap();
    assert_eq!(lib_hints, json!([]));
}

#[tokio::test]
async fn editor_settings_toggle_each_inlay_hint_kind_independently() {
    let dir = tempfile::tempdir().unwrap();
    let kotlin = "\
class Dsl
fun <T> dsl(block: Dsl.() -> T) {}
fun take(limit: Int) {}
fun f() {
    val x = 1
    take(5)
    dsl {
        9
    }
}
";
    let (mut router, uris) = router_with(dir.path(), &[("Toggles.kt", kotlin)], json!({}));

    for (section, expected) in [
        (
            json!({"inlayHints": {
                "types": true, "parameterNames": false,
                "lambdaReceivers": false, "lambdaReturns": false
            }}),
            vec![": Int"],
        ),
        (
            json!({"inlayHints": {
                "types": false, "parameterNames": true,
                "lambdaReceivers": false, "lambdaReturns": false
            }}),
            vec!["limit:"],
        ),
        (
            json!({"inlayHints": {
                "types": false, "parameterNames": false,
                "lambdaReceivers": true, "lambdaReturns": false
            }}),
            vec!["this: Dsl"],
        ),
        (
            json!({"inlayHints": {
                "types": false, "parameterNames": false,
                "lambdaReceivers": false, "lambdaReturns": true
            }}),
            vec!["^dsl"],
        ),
        (
            json!({"inlayHints": {
                "types": false, "parameterNames": false,
                "lambdaReceivers": false, "lambdaReturns": false
            }}),
            Vec::<&str>::new(),
        ),
    ] {
        router.state_mut().settings = EditorSettings::from_sections(&[section]);
        assert_ne!(router.state().settings.inlay_hints, HintKinds::default());
        let found = router
            .call(req(
                "textDocument/inlayHint",
                json!({"textDocument": {"uri": uris[0]}, "range": whole_range()}),
            ))
            .await
            .unwrap();
        let labels: Vec<String> = found.as_array().unwrap().iter().map(label_text).collect();
        assert_eq!(labels, expected);
    }
}

#[tokio::test]
async fn resolve_populates_locations_and_tooltips_or_refuses_poisoned_documents() {
    let dir = tempfile::tempdir().unwrap();
    let kotlin = "\
/** Receiver docs. */
class Dsl
fun dsl(block: Dsl.() -> Unit) {}
fun f() {
    dsl {}
}
";
    let (mut eager, eager_uris) = router_with(
        dir.path(),
        &[("Eager.kt", kotlin)],
        json!({"textDocument": {"inlayHint": {"resolveSupport": {"properties": ["tooltip"]}}}}),
    );
    let eager_hints = eager
        .call(req(
            "textDocument/inlayHint",
            json!({"textDocument": {"uri": eager_uris[0]}, "range": whole_range()}),
        ))
        .await
        .unwrap();
    assert_eq!(eager_hints[0]["tooltip"]["kind"], "plaintext");
    assert!(
        eager_hints[0]["tooltip"]["value"]
            .as_str()
            .unwrap()
            .contains("Receiver docs.")
    );
    assert_eq!(
        eager_hints[0]["label"][1]["location"]["uri"],
        json!(eager_uris[0])
    );

    let lazy_caps = json!({
        "textDocument": {
            "hover": {"contentFormat": ["markdown"]},
            "inlayHint": {"resolveSupport": {"properties": ["tooltip", "label.location"]}}
        }
    });
    let (mut lazy, lazy_uris) = router_with(dir.path(), &[("Lazy.kt", kotlin)], lazy_caps);
    let listed = lazy
        .call(req(
            "textDocument/inlayHint",
            json!({"textDocument": {"uri": lazy_uris[0]}, "range": whole_range()}),
        ))
        .await
        .unwrap();
    let raw_hint = listed[0].clone();
    assert!(raw_hint.get("tooltip").is_none());
    assert!(raw_hint["label"][1].get("location").is_none());

    let resolved = lazy
        .call(req("inlayHint/resolve", raw_hint.clone()))
        .await
        .unwrap();
    assert_eq!(resolved["tooltip"]["kind"], "markdown");
    assert_eq!(resolved["label"][1]["location"]["uri"], json!(lazy_uris[0]));

    let mut bad_hint = raw_hint.clone();
    bad_hint["data"] = ResolveData::new(
        &lazy_uris[0],
        &ContentHash::of(kotlin),
        ResolveItem::DocumentLink,
    )
    .to_value()
    .unwrap();
    assert_eq!(
        lazy.call(req("inlayHint/resolve", bad_hint.clone()))
            .await
            .unwrap(),
        bad_hint
    );

    let mut truncated_label = raw_hint.clone();
    truncated_label["label"] = json!([{"value": "this: Dsl"}]);
    assert_eq!(
        lazy.call(req("inlayHint/resolve", truncated_label.clone()))
            .await
            .unwrap(),
        truncated_label
    );

    let _ = lazy.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": lazy_uris[0], "version": 2},
            "contentChanges": [{
                "range": {"start": {"line": 2, "character": 5}, "end": {"line": 1, "character": 0}},
                "text": "x"
            }]
        }),
    ));
    let err = lazy
        .call(req("inlayHint/resolve", raw_hint))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
}
