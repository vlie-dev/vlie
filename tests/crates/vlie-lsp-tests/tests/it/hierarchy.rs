// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::{Layer as _, Service as _};
use vlie_core::ContentHash;
use vlie_ide_declaration_rendering::library::document_archive;
use vlie_lsp::partial::{PartialResults, PartialResultsLayer};
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry};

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

fn nth_pos(text: &str, needle: &str, nth: usize) -> Value {
    let offset = text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {needle:?} #{nth} in:\n{text}"))
        .0;
    let before = &text[..offset];
    let line = before.bytes().filter(|&b| b == b'\n').count();
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let character = text[line_start..offset].encode_utf16().count();
    json!({"line": line, "character": character})
}

fn pos(text: &str, needle: &str) -> Value {
    nth_pos(text, needle, 0)
}

fn lang_id(name: &str) -> &'static str {
    if name.ends_with(".java") {
        "java"
    } else {
        "kotlin"
    }
}

fn class_bytes(name: &str, methods: &[(&str, &str)]) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut entry = vec![1];
        entry.extend_from_slice(&u16::try_from(s.len()).unwrap().to_be_bytes());
        entry.extend_from_slice(s.as_bytes());
        entry
    };
    let simple = name.rsplit_once('/').map_or(name, |(_, simple)| simple);
    let source = format!("{simple}.java");
    let mut pool = vec![
        utf8(name),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("SourceFile"),
        utf8(&source),
    ];
    for &(method, descriptor) in methods {
        pool.push(utf8(method));
        pool.push(utf8(descriptor));
    }
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    out.extend_from_slice(&u16::try_from(pool.len() + 1).unwrap().to_be_bytes());
    for entry in &pool {
        out.extend_from_slice(entry);
    }
    out.extend_from_slice(&0x0601u16.to_be_bytes());
    out.extend_from_slice(&[0, 2, 0, 4, 0, 0, 0, 0]);
    out.extend_from_slice(&u16::try_from(methods.len()).unwrap().to_be_bytes());
    for index in (7u16..).step_by(2).take(methods.len()) {
        out.extend_from_slice(&0x0401u16.to_be_bytes());
        out.extend_from_slice(&index.to_be_bytes());
        out.extend_from_slice(&(index + 1).to_be_bytes());
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 1, 0, 5, 0, 0, 0, 2, 0, 6]);
    out
}

fn write_jar(dir: &Path, file_name: &str, classes: &[(&str, &[(&str, &str)])]) -> JarEntry {
    let path = dir.join(file_name);
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for &(class_name, methods) in classes {
        zip.start_file(format!("{class_name}.class"), options)
            .unwrap();
        zip.write_all(&class_bytes(class_name, methods)).unwrap();
    }
    zip.finish().unwrap();
    let digest = vlie_runtime::hash_archive(&path).unwrap();
    JarEntry::new(path, *digest.as_bytes())
}

fn harness(
    dir: &Path,
    files: &[(&str, &str)],
    jars: Vec<JarEntry>,
    capabilities: Value,
) -> (Service, crate::handler_wire::Wire, Vec<Uri>) {
    let (client, wire) = crate::handler_wire::Wire::capture();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client.clone());
    let canonical = {
        let state = router.state_mut();
        let (canonical, _) = vlie_lsp_tests::state::seed_in_memory_workspace(
            state,
            dir,
            files,
            AvailabilityLevel::FullSemantic,
        );
        if !jars.is_empty() {
            let classpath = ClasspathInput::new(&state.workspace.db, jars.into());
            state.workspace.db.set_classpath(classpath);
        }
        canonical
    };
    let mut uris = Vec::with_capacity(files.len());
    for &(name, text) in files {
        let file_uri = uri::from_path(&canonical.join(name));
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": file_uri,
                    "languageId": lang_id(name),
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
    (PartialResultsLayer::new(client).layer(router), wire, uris)
}

#[tokio::test]
async fn call_hierarchy_prepares_and_traverses_java_and_kotlin_calls() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
public class Worker {
    public Worker() {}
    public int step(KtFlow flow, int x) { return flow.helper(x); }
    public int runTwice(KtFlow flow) { return step(flow, 1) + step(flow, 2); }
}
";
    let kotlin = "\
package p
class KtFlow {
    fun helper(v: Int): Int = v + 1
}
fun entry(flow: KtFlow): Int {
    val w = Worker()
    return w.step(flow, 10)
}
";
    let (mut svc, _wire, uris) = harness(
        dir.path(),
        &[("Worker.java", java), ("Flow.kt", kotlin)],
        Vec::new(),
        json!({}),
    );

    let step_decl = svc
        .call(req(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "step(KtFlow")}),
        ))
        .await
        .unwrap();
    let step_item = step_decl[0].clone();
    assert_eq!(step_item["name"], "step");
    assert_eq!(step_item["uri"], json!(uris[0]));
    assert!(step_item["data"]["v"] == 3);

    // Preparing at a Kotlin call site resolves the same Java target method.
    let step_from_call = svc
        .call(req(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "step(flow, 10)")}),
        ))
        .await
        .unwrap();
    assert_eq!(step_from_call[0]["name"], "step");
    assert_eq!(step_from_call[0]["uri"], json!(uris[0]));

    let incoming = svc
        .call(req(
            "callHierarchy/incomingCalls",
            json!({"item": step_item}),
        ))
        .await
        .unwrap();
    let callers = incoming.as_array().unwrap();
    let run_twice = callers
        .iter()
        .find(|call| call["from"]["name"] == "runTwice")
        .unwrap();
    assert_eq!(run_twice["from"]["uri"], json!(uris[0]));
    assert_eq!(run_twice["fromRanges"].as_array().unwrap().len(), 2);
    let kt_entry = callers
        .iter()
        .find(|call| call["from"]["name"] == "entry")
        .unwrap();
    assert_eq!(kt_entry["from"]["uri"], json!(uris[1]));
    assert_eq!(kt_entry["fromRanges"].as_array().unwrap().len(), 1);

    // Outgoing calls from Java `step` reach Kotlin `helper`.
    let step_outgoing = svc
        .call(req(
            "callHierarchy/outgoingCalls",
            json!({"item": step_decl[0]}),
        ))
        .await
        .unwrap();
    assert!(
        step_outgoing
            .as_array()
            .unwrap()
            .iter()
            .any(|call| call["to"]["name"] == "helper" && call["to"]["uri"] == json!(uris[1])),
        "{step_outgoing}"
    );

    // Outgoing calls from Kotlin `entry` reach both Java constructor and `step`.
    let entry_item = svc
        .call(req(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "entry(flow")}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let outgoing = svc
        .call(req(
            "callHierarchy/outgoingCalls",
            json!({"item": entry_item}),
        ))
        .await
        .unwrap();
    let callee_names: Vec<&str> = outgoing
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|call| call["to"]["name"].as_str())
        .collect();
    assert!(callee_names.contains(&"Worker"), "{callee_names:?}");
    assert!(callee_names.contains(&"step"), "{callee_names:?}");
}

#[tokio::test]
async fn call_hierarchy_streams_incoming_and_outgoing_partial_results() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
public class Hub {
    public int target() { return leaf(); }
    public int leaf() { return 1; }
}
";
    let kotlin = "\
package p
fun caller(h: Hub): Int = h.target()
";
    let (mut svc, mut wire, uris) = harness(
        dir.path(),
        &[("Hub.java", java), ("Caller.kt", kotlin)],
        Vec::new(),
        json!({}),
    );
    let item = svc
        .call(req(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "target()")}),
        ))
        .await
        .unwrap()[0]
        .clone();

    let inc_resp = svc
        .call(req(
            "callHierarchy/incomingCalls",
            json!({"item": item, "partialResultToken": "inc-stream"}),
        ))
        .await
        .unwrap();
    assert_eq!(inc_resp, json!([]));
    let inc_progress = wire
        .until(|m| m["method"] == "$/progress" && m["params"]["token"] == "inc-stream")
        .await;
    assert_eq!(
        inc_progress["params"]["value"][0]["from"]["name"],
        json!("caller")
    );

    let out_resp = svc
        .call(req(
            "callHierarchy/outgoingCalls",
            json!({"item": item, "partialResultToken": "out-stream"}),
        ))
        .await
        .unwrap();
    assert_eq!(out_resp, json!([]));
    let out_progress = wire
        .until(|m| m["method"] == "$/progress" && m["params"]["token"] == "out-stream")
        .await;
    assert_eq!(
        out_progress["params"]["value"][0]["to"]["name"],
        json!("leaf")
    );
}

#[tokio::test]
async fn type_hierarchy_traverses_cross_language_types_and_anonymous_classes() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
public interface Shape {}
class Base {}
class Leaf extends Mid {
    Shape make() { return new Shape() {}; }
}
";
    let kotlin = "\
package p
open class Mid : Base(), Shape {
    fun anon(): Shape = object : Shape {}
}
";
    let (mut svc, _wire, uris) = harness(
        dir.path(),
        &[("Types.java", java), ("Mid.kt", kotlin)],
        Vec::new(),
        json!({}),
    );

    let mid_item = svc
        .call(req(
            "textDocument/prepareTypeHierarchy",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "Mid :")}),
        ))
        .await
        .unwrap()[0]
        .clone();
    assert_eq!(mid_item["name"], "Mid");

    let supers = svc
        .call(req("typeHierarchy/supertypes", json!({"item": mid_item})))
        .await
        .unwrap();
    let super_names: Vec<&str> = supers
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    assert_eq!(super_names.len(), 2);
    assert!(super_names.contains(&"Base") && super_names.contains(&"Shape"));

    let shape_item = svc
        .call(req(
            "textDocument/prepareTypeHierarchy",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "Shape {}")}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let subs = svc
        .call(req("typeHierarchy/subtypes", json!({"item": shape_item})))
        .await
        .unwrap();
    let sub_list = subs.as_array().unwrap();
    assert!(sub_list.iter().any(|item| item["name"] == "Mid"), "{subs}");
    let java_anon = sub_list
        .iter()
        .find(|item| item["name"] == "<anonymous Shape>" && item["uri"] == json!(uris[0]))
        .unwrap()
        .clone();
    assert_eq!(java_anon["data"]["item"]["kind"], "anonymous");
    assert!(
        sub_list
            .iter()
            .any(|item| item["name"] == "<anonymous Shape>" && item["uri"] == json!(uris[1])),
        "{subs}"
    );

    // Following an anonymous subtype's supertypes works while the document text is current.
    let anon_supers = svc
        .call(req("typeHierarchy/supertypes", json!({"item": java_anon})))
        .await
        .unwrap();
    assert_eq!(anon_supers[0]["name"], "Shape");

    // Editing the document invalidates the anonymous class offset hash, returning null.
    let _ = svc.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 2},
            "contentChanges": [{"text": format!("// header shift\n{java}")}],
        }),
    ));
    let stale_anon = svc
        .call(req("typeHierarchy/supertypes", json!({"item": java_anon})))
        .await
        .unwrap();
    assert!(stale_anon.is_null(), "{stale_anon}");
}

#[tokio::test]
async fn library_hierarchy_prepares_and_answers_without_workspace_outgoing_calls() {
    let dir = tempfile::tempdir().unwrap();
    let jar = write_jar(dir.path(), "lib.jar", &[("p/LibBase", &[("ping", "()I")])]);
    let archive = document_archive(&jar);
    let lib_uri = uri::library(&format!("{archive}/p/LibBase.java"));
    let kotlin = "\
package p
class KtSub : LibBase {
    override fun ping(): Int = 7
}
fun invoke(base: LibBase): Int = base.ping()
";
    let (mut svc, _wire, uris) = harness(
        dir.path(),
        &[("Sub.kt", kotlin)],
        vec![jar],
        json!({"workspace": {"textDocumentContent": {}}}),
    );
    let rendered = svc
        .call(req(
            "workspace/textDocumentContent",
            json!({"uri": lib_uri}),
        ))
        .await
        .unwrap();
    let lib_text = rendered["text"].as_str().unwrap();

    let lib_type = svc
        .call(req(
            "textDocument/prepareTypeHierarchy",
            json!({"textDocument": {"uri": lib_uri}, "position": pos(lib_text, "LibBase")}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let lib_subs = svc
        .call(req("typeHierarchy/subtypes", json!({"item": lib_type})))
        .await
        .unwrap();
    assert_eq!(lib_subs[0]["name"], "KtSub");
    assert_eq!(lib_subs[0]["uri"], json!(uris[0]));

    let lib_call = svc
        .call(req(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": lib_uri}, "position": pos(lib_text, "ping")}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let incoming = svc
        .call(req(
            "callHierarchy/incomingCalls",
            json!({"item": lib_call}),
        ))
        .await
        .unwrap();
    assert_eq!(incoming[0]["from"]["name"], "invoke");

    let outgoing = svc
        .call(req(
            "callHierarchy/outgoingCalls",
            json!({"item": lib_call}),
        ))
        .await
        .unwrap();
    assert_eq!(outgoing, json!([]));
}

#[tokio::test]
async fn whitespace_missing_documents_and_invalid_payloads_fall_back_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let java = "   \nclass Solo {\n    int go() { return 1; }\n}\n";
    let (mut svc, _wire, uris) = harness(dir.path(), &[("Solo.java", java)], Vec::new(), json!({}));
    let missing = uri::from_path(&dir.path().join("Missing.java"));

    for method in [
        "textDocument/prepareCallHierarchy",
        "textDocument/prepareTypeHierarchy",
    ] {
        let on_space = svc
            .call(req(
                method,
                json!({"textDocument": {"uri": uris[0]}, "position": {"line": 0, "character": 1}}),
            ))
            .await
            .unwrap();
        assert!(on_space.is_null(), "{method}: {on_space}");
        let on_missing = svc
            .call(req(
                method,
                json!({"textDocument": {"uri": missing}, "position": {"line": 0, "character": 0}}),
            ))
            .await
            .unwrap();
        assert!(on_missing.is_null(), "{method}: {on_missing}");
    }

    let callable_item = svc
        .call(req(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "go()")}),
        ))
        .await
        .unwrap()[0]
        .clone();
    let wrong_data = ResolveData::new(&uris[0], &ContentHash::of(java), ResolveItem::DocumentLink)
        .to_value()
        .unwrap();

    for payload in [Value::Null, json!({"v": 99}), wrong_data] {
        let mut fake_call = callable_item.clone();
        fake_call["data"] = payload.clone();
        for method in ["callHierarchy/incomingCalls", "callHierarchy/outgoingCalls"] {
            let res = svc
                .call(req(method, json!({"item": fake_call})))
                .await
                .unwrap();
            assert!(res.is_null(), "{method} with {payload}: {res}");
        }
        let mut fake_type = callable_item.clone();
        fake_type["data"] = payload.clone();
        for method in ["typeHierarchy/supertypes", "typeHierarchy/subtypes"] {
            let res = svc
                .call(req(method, json!({"item": fake_type})))
                .await
                .unwrap();
            assert!(res.is_null(), "{method} with {payload}: {res}");
        }
    }

    // Passing a callable SymbolId into typeHierarchy/supertypes returns null.
    let mismatch = svc
        .call(req(
            "typeHierarchy/supertypes",
            json!({"item": callable_item}),
        ))
        .await
        .unwrap();
    assert!(mismatch.is_null());

    // Deleting the declaration causes on_symbol to return null gracefully.
    let _ = svc.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 2},
            "contentChanges": [{"text": "class Empty {}\n"}],
        }),
    ));
    let gone = svc
        .call(req(
            "callHierarchy/incomingCalls",
            json!({"item": callable_item}),
        ))
        .await
        .unwrap();
    assert!(gone.is_null());
}
