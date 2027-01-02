// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::Uri;
use serde_json::{Value, json};
use tower::Service as _;
use vlie_ide_declaration_rendering::library::document_archive;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry};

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

fn build_lib_jar(dir: &Path) -> JarEntry {
    let path = dir.join("readonly.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file("p/ReadOnly.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 5];
    for (idx, text) in [(2u16, "p/ReadOnly"), (4, "java/lang/Object")] {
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
    let digest = vlie_runtime::hash_archive(&path).unwrap();
    JarEntry::new(path, *digest.as_bytes())
}

fn setup(
    dir: &Path,
    files: &[(&str, &str)],
    jars: Vec<JarEntry>,
    level: AvailabilityLevel,
    capabilities: Value,
) -> (Router<ServerState>, Vec<Uri>) {
    let client = vlie_lsp_tests::state::closed_client();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client);
    let canonical = {
        let state = router.state_mut();
        let (canonical, _) = vlie_lsp_tests::state::seed_in_memory_workspace(
            state,
            dir,
            files,
            AvailabilityLevel::Lexical,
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
    router.state_mut().workspace.db.set_availability(level);
    (router, uris)
}

#[tokio::test]
async fn prepare_rename_returns_placeholder_or_null_and_refuses_library_documents() {
    let dir = tempfile::tempdir().unwrap();
    let jar = build_lib_jar(dir.path());
    let lib_uri = uri::library(&format!("{}/p/ReadOnly.java", document_archive(&jar)));
    let java = concat!(
        "   \n",
        "package p;\n",
        "public class Item {\n",
        "    ReadOnly dep;\n",
        "    int count(int seed) { return seed; }\n",
        "}\n",
    );
    let kotlin = "package p\nclass KtNode(val title: String) {\n    fun label() = title\n}\n";

    let (mut router, uris) = setup(
        dir.path(),
        &[("Item.java", java), ("KtNode.kt", kotlin)],
        vec![jar],
        AvailabilityLevel::FullSemantic,
        json!({"workspace": {"textDocumentContent": {}}}),
    );

    // Valid Java and Kotlin identifiers return their range and current placeholder name.
    let java_prep = router
        .call(req(
            "textDocument/prepareRename",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "count(int")}),
        ))
        .await
        .unwrap();
    assert_eq!(java_prep["placeholder"], "count");
    assert_eq!(java_prep["range"]["start"]["line"], 4);

    let kt_prep = router
        .call(req(
            "textDocument/prepareRename",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "title: String")}),
        ))
        .await
        .unwrap();
    assert_eq!(kt_prep["placeholder"], "title");

    // Whitespace and keywords without a symbol return null rather than an error.
    for (doc_uri, at) in [
        (&uris[0], json!({"line": 0, "character": 1})),
        (&uris[0], pos(java, "public class")),
        (&uris[1], pos(kotlin, "fun label")),
    ] {
        let res = router
            .call(req(
                "textDocument/prepareRename",
                json!({"textDocument": {"uri": doc_uri}, "position": at}),
            ))
            .await
            .unwrap();
        assert!(res.is_null(), "expected null at {at}: {res}");
    }

    // Preparing a rename on a library symbol reference or library document fails with
    // REQUEST_FAILED.
    let ref_err = router
        .call(req(
            "textDocument/prepareRename",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "ReadOnly dep")}),
        ))
        .await
        .unwrap_err();
    assert_eq!(ref_err.code, ErrorCode::REQUEST_FAILED);

    let lib_text = router
        .call(req(
            "workspace/textDocumentContent",
            json!({"uri": lib_uri}),
        ))
        .await
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let lib_err = router
        .call(req(
            "textDocument/prepareRename",
            json!({"textDocument": {"uri": lib_uri}, "position": pos(&lib_text, "ReadOnly")}),
        ))
        .await
        .unwrap_err();
    assert_eq!(lib_err.code, ErrorCode::REQUEST_FAILED);
}

#[tokio::test]
async fn rename_updates_java_and_kotlin_files_and_refuses_invalid_or_library_targets() {
    let dir = tempfile::tempdir().unwrap();
    let jar = build_lib_jar(dir.path());
    let lib_uri = uri::library(&format!("{}/p/ReadOnly.java", document_archive(&jar)));
    let java = "\
package p;
public class Worker {
    public int compute(int x) { return x + 1; }
    public int occupied(int x) { return x; }
    int callKt(KtEntry entry) { return entry.score(); }
}
";
    let kotlin = "\
package p
class KtEntry {
    fun score(): Int = 7
}
fun runWorker(w: Worker): Int = w.compute(3)
";

    // Before FullSemantic, `textDocument/rename` returns null gracefully.
    let (mut early, early_uris) = setup(
        dir.path(),
        &[("Worker.java", java)],
        Vec::new(),
        AvailabilityLevel::OpenFilesParsed,
        json!({}),
    );
    let early_res = early
        .call(req(
            "textDocument/rename",
            json!({
                "textDocument": {"uri": early_uris[0]},
                "position": pos(java, "compute(int"),
                "newName": "calculate",
            }),
        ))
        .await
        .unwrap();
    assert!(early_res.is_null());

    // With `documentChanges: true`, cross-language renames carry versioned TextDocumentEdits.
    let (mut router, uris) = setup(
        dir.path(),
        &[("Worker.java", java), ("KtEntry.kt", kotlin)],
        vec![jar],
        AvailabilityLevel::FullSemantic,
        json!({
            "workspace": {
                "textDocumentContent": {},
                "workspaceEdit": {"documentChanges": true},
            }
        }),
    );

    // 1. Rename Java method `compute` -> `evaluate` updates both Java and Kotlin files.
    let java_rename = router
        .call(req(
            "textDocument/rename",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": pos(java, "compute(int"),
                "newName": "evaluate",
            }),
        ))
        .await
        .unwrap();
    let doc_changes = java_rename["documentChanges"].as_array().unwrap();
    assert!(
        doc_changes.iter().any(|c| {
            c["textDocument"]["uri"] == json!(uris[0]) && c["textDocument"]["version"] == 1
        }),
        "{java_rename}"
    );
    assert!(
        doc_changes
            .iter()
            .any(|c| c["textDocument"]["uri"] == json!(uris[1])),
        "{java_rename}"
    );

    // 2. Rename Kotlin method `score` -> `points` updates both Kotlin and Java caller.
    let kt_rename = router
        .call(req(
            "textDocument/rename",
            json!({
                "textDocument": {"uri": uris[1]},
                "position": pos(kotlin, "score(): Int"),
                "newName": "points",
            }),
        ))
        .await
        .unwrap();
    let kt_changes = kt_rename["documentChanges"].as_array().unwrap();
    assert_eq!(kt_changes.len(), 2, "{kt_rename}");

    // 3. Invalid identifiers, conflicting sibling names, and library symbols fail with
    // REQUEST_FAILED.
    for bad_name in ["", "123invalid", "class", "occupied"] {
        let err = router
            .call(req(
                "textDocument/rename",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": pos(java, "compute(int"),
                    "newName": bad_name,
                }),
            ))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::REQUEST_FAILED, "bad_name={bad_name}");
    }

    let lib_err = router
        .call(req(
            "textDocument/rename",
            json!({
                "textDocument": {"uri": lib_uri},
                "position": {"line": 0, "character": 0},
                "newName": "RenamedLib",
            }),
        ))
        .await
        .unwrap_err();
    assert_eq!(lib_err.code, ErrorCode::REQUEST_FAILED);
}
