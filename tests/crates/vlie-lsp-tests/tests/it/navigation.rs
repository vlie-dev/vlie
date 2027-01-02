// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::{Location, Range, Uri};
use serde_json::{Value, json};
use tower::{Layer as _, Service as _};
use vlie_ide_declaration_rendering::library::document_archive;
use vlie_lsp::{
    convert::Converter,
    navigation::{Partial, ReferenceSink},
    partial::{PartialResults, PartialResultsLayer},
    position::Encoding,
    router::Router,
    server::ServerState,
    uri,
};
use vlie_lsp_tests::wire::Wire;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry, VlieDatabase};

#[tokio::test]
async fn retry_rejects_locations_absent_from_the_completed_answer() {
    let (client, _wire) = Wire::capture();
    let state = ServerState::new(client);
    let db = VlieDatabase::new();
    let uris = state.uri_mapper();
    let location = Location {
        uri: gen_lsp_types::Uri("file:///Target.java".into()),
        range: Range::default(),
    };
    let token = gen_lsp_types::ProgressToken::String("references".into());
    let _guard = state
        .client()
        .partials()
        .register(token.clone(), "textDocument/references")
        .unwrap();
    let partial = Partial::new(state.client().partial_sender(token).unwrap());
    partial.send(vec![location.clone()]).unwrap();
    let sink = || {
        ReferenceSink::new(
            Converter::new(&db, &uris, state.encoding),
            Some(partial.clone()),
        )
    };
    let changed = sink().finish().unwrap_err();
    assert_eq!(changed.code, async_lsp::ErrorCode::CONTENT_MODIFIED);
    let mut unchanged = sink();
    unchanged.take(vec![location]);
    assert_eq!(unchanged.finish().unwrap(), Vec::<Location>::new());
}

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
    out.extend_from_slice(&0x0421u16.to_be_bytes());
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

fn harness(
    dir: &Path,
    files: &[(&str, &str)],
    jars: Vec<JarEntry>,
    encoding: Encoding,
    level: AvailabilityLevel,
    capabilities: Value,
) -> (Service, crate::handler_wire::Wire, Vec<Uri>) {
    let (client, wire) = crate::handler_wire::Wire::capture();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client.clone());
    let canonical = {
        let state = router.state_mut();
        state.encoding = encoding;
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
    (PartialResultsLayer::new(client).layer(router), wire, uris)
}

#[tokio::test]
async fn definition_declaration_type_definition_and_implementation_negotiate_links() {
    let dir = tempfile::tempdir().unwrap();
    let service = "\
package p;
public interface Service {
    Result run();
}
";
    let result_java = "package p;\npublic class Result {}\n";
    let java_impl = "\
package p;
public class JavaService implements Service {
    public Result run() { return new Result(); }
    Result call(Service svc) { return svc.run(); }
}
";
    let kotlin = "\
package p
class KtService : Service {
    override fun run(): Result = Result()
}
fun invoke(svc: Service): Result {
    val out = svc.run()
    return out
}
";
    let files = [
        ("Service.java", service),
        ("Result.java", result_java),
        ("JavaService.java", java_impl),
        ("Use.kt", kotlin),
    ];

    for links in [false, true] {
        let caps = json!({
            "textDocument": {
                "definition": {"linkSupport": links},
                "declaration": {"linkSupport": links},
                "typeDefinition": {"linkSupport": links},
                "implementation": {"linkSupport": links},
            }
        });
        let (mut svc, _wire, uris) = harness(
            dir.path(),
            &files,
            Vec::new(),
            Encoding::Utf16,
            AvailabilityLevel::FullSemantic,
            caps,
        );
        let uri_key = if links { "targetUri" } else { "uri" };

        // 1. Definition from Kotlin `svc.run()` -> Java `Service.run`, and from Java `svc.run()`.
        for (doc_uri, text, needle) in [
            (&uris[3], kotlin, "run()\n    return"),
            (&uris[2], java_impl, "run(); }"),
        ] {
            let def = svc
                .call(req(
                    "textDocument/definition",
                    json!({"textDocument": {"uri": doc_uri}, "position": pos(text, needle)}),
                ))
                .await
                .unwrap();
            assert_eq!(def[0][uri_key], json!(uris[0]), "links={links}: {def}");
            if links {
                assert!(def[0]["originSelectionRange"].is_object());
                assert_ne!(def[0]["targetRange"], def[0]["targetSelectionRange"]);
            }
        }

        // 2. Declaration at Java and Kotlin call sites resolves `Service.run` in `Service.java`.
        for (doc_uri, text, needle) in [
            (&uris[3], kotlin, "run()\n    return"),
            (&uris[2], java_impl, "run(); }"),
        ] {
            let decl = svc
                .call(req(
                    "textDocument/declaration",
                    json!({"textDocument": {"uri": doc_uri}, "position": pos(text, needle)}),
                ))
                .await
                .unwrap();
            assert_eq!(decl[0][uri_key], json!(uris[0]), "links={links}: {decl}");
        }

        // 3. Type definition on Kotlin `out` and Java `svc` jumps to `Result` and `Service`.
        let kt_type_def = svc
            .call(req(
                "textDocument/typeDefinition",
                json!({"textDocument": {"uri": uris[3]}, "position": pos(kotlin, "out\n")}),
            ))
            .await
            .unwrap();
        assert_eq!(kt_type_def[0][uri_key], json!(uris[1]));

        let java_type_def = svc
            .call(req(
                "textDocument/typeDefinition",
                json!({"textDocument": {"uri": uris[2]}, "position": pos(java_impl, "svc.run()")}),
            ))
            .await
            .unwrap();
        assert_eq!(java_type_def[0][uri_key], json!(uris[0]));

        // 4. Implementation on `Service` and `Service.run` finds both Java and Kotlin implementors.
        for needle in ["Service {", "run();"] {
            let impls = svc
                .call(req(
                    "textDocument/implementation",
                    json!({"textDocument": {"uri": uris[0]}, "position": pos(service, needle)}),
                ))
                .await
                .unwrap();
            let found_uris: Vec<&str> = impls
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry[uri_key].as_str().unwrap())
                .collect();
            assert!(found_uris.contains(&uris[2].0.as_str()), "{impls}");
            assert!(found_uris.contains(&uris[3].0.as_str()), "{impls}");
        }

        // Cursor on leading whitespace returns null.
        let none = svc
            .call(req(
                "textDocument/definition",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": {"line": 2, "character": 0},
                }),
            ))
            .await
            .unwrap();
        assert!(none.is_null());
    }
}

#[tokio::test]
async fn references_honor_include_declaration_partial_streaming_and_readiness() {
    let dir = tempfile::tempdir().unwrap();
    let java = "\
package p;
public class Counter {
    public int bump() { return 1; }
    int twice() { return bump() + bump(); }
}
";
    let kotlin = "\
package p
fun useCounter(c: Counter): Int = c.bump()
";

    // Before FullSemantic, references fail explicitly with REQUEST_FAILED.
    let (mut unindexed, _wire, unindexed_uris) = harness(
        dir.path(),
        &[("Counter.java", java)],
        Vec::new(),
        Encoding::Utf16,
        AvailabilityLevel::OpenFilesParsed,
        json!({}),
    );
    let err = unindexed
        .call(req(
            "textDocument/references",
            json!({
                "textDocument": {"uri": unindexed_uris[0]},
                "position": pos(java, "bump() {"),
                "context": {"includeDeclaration": true},
            }),
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::REQUEST_FAILED);

    let (mut svc, mut wire, uris) = harness(
        dir.path(),
        &[("Counter.java", java), ("UseCounter.kt", kotlin)],
        Vec::new(),
        Encoding::Utf16,
        AvailabilityLevel::FullSemantic,
        json!({}),
    );
    let without_decl = svc
        .call(req(
            "textDocument/references",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": pos(java, "bump() {"),
                "context": {"includeDeclaration": false},
            }),
        ))
        .await
        .unwrap();
    let with_decl = svc
        .call(req(
            "textDocument/references",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": pos(java, "bump() {"),
                "context": {"includeDeclaration": true},
            }),
        ))
        .await
        .unwrap();
    assert_eq!(without_decl.as_array().unwrap().len(), 3);
    assert_eq!(with_decl.as_array().unwrap().len(), 4);

    // Partial streaming sends locations over $/progress and answers [].
    let streamed = svc
        .call(req(
            "textDocument/references",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": pos(java, "bump() {"),
                "context": {"includeDeclaration": false},
                "partialResultToken": "refs-token",
            }),
        ))
        .await
        .unwrap();
    assert_eq!(streamed, json!([]));
    let mut total_streamed = 0usize;
    while let Ok(msg) = tokio::time::timeout(
        std::time::Duration::from_millis(50),
        wire.until(|m| m["method"] == "$/progress" && m["params"]["token"] == "refs-token"),
    )
    .await
    {
        total_streamed += msg["params"]["value"].as_array().unwrap().len();
        if total_streamed == 3 {
            break;
        }
    }
    assert_eq!(total_streamed, 3);
}

#[tokio::test]
async fn document_highlight_moniker_and_workspace_symbol_resolve_cover_java_and_kotlin() {
    let dir = tempfile::tempdir().unwrap();
    let jar_path = dir.path().join("ext.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
    zip.start_file("p/Ext.class", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&class_bytes("p/Ext", &[("ping", "()I")]))
        .unwrap();
    zip.finish().unwrap();
    let digest = vlie_runtime::hash_archive(&jar_path).unwrap();
    let jar = JarEntry::new(jar_path, *digest.as_bytes());
    let lib_uri = uri::library(&format!("{}/p/Ext.java", document_archive(&jar)));

    let java = "\
package p;
public class Box {
    public int step(Ext ext) {
        int count = ext.ping();
        count = count + 1;
        return count;
    }
    int other(int count) { return count; }
}
";
    let kotlin = "\
package p
class KtBox {
    fun calc(): Int {
        var total = 0
        total = total + 1
        return total
    }
}
";
    let (mut svc, _wire, uris) = harness(
        dir.path(),
        &[("Box.java", java), ("KtBox.kt", kotlin)],
        vec![jar],
        Encoding::Utf16,
        AvailabilityLevel::FullSemantic,
        json!({"workspace": {"textDocumentContent": {}}}),
    );

    // DocumentHighlight covers declaration, write, and reads in the target scope only.
    let java_hl = svc
        .call(req(
            "textDocument/documentHighlight",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "count = count")}),
        ))
        .await
        .unwrap();
    assert_eq!(java_hl.as_array().unwrap().len(), 4);
    assert!(
        java_hl
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["kind"] == 1 && h["range"]["start"]["line"].as_u64().unwrap() < 7)
    );

    let kt_hl = svc
        .call(req(
            "textDocument/documentHighlight",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "total + 1")}),
        ))
        .await
        .unwrap();
    assert_eq!(kt_hl.as_array().unwrap().len(), 4);

    // Moniker distinguishes public exports, package-private document symbols, locals, and imports.
    let export_moniker = svc
        .call(req(
            "textDocument/moniker",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "step(Ext")}),
        ))
        .await
        .unwrap();
    assert_eq!(export_moniker[0]["scheme"], "jvm");
    assert_eq!(export_moniker[0]["unique"], "scheme");
    assert_eq!(export_moniker[0]["kind"], "export");

    let kt_export = svc
        .call(req(
            "textDocument/moniker",
            json!({"textDocument": {"uri": uris[1]}, "position": pos(kotlin, "calc()")}),
        ))
        .await
        .unwrap();
    assert_eq!(kt_export[0]["scheme"], "jvm");
    assert_eq!(kt_export[0]["unique"], "scheme");
    assert_eq!(kt_export[0]["kind"], "export");

    let pkg_private_moniker = svc
        .call(req(
            "textDocument/moniker",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "other(int")}),
        ))
        .await
        .unwrap();
    assert_eq!(pkg_private_moniker[0]["unique"], "document");
    assert_eq!(pkg_private_moniker[0]["kind"], "export");

    let local_moniker = svc
        .call(req(
            "textDocument/moniker",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "count = ext")}),
        ))
        .await
        .unwrap();
    assert!(local_moniker.is_null(), "{local_moniker}");

    let import_moniker = svc
        .call(req(
            "textDocument/moniker",
            json!({"textDocument": {"uri": uris[0]}, "position": pos(java, "ping()")}),
        ))
        .await
        .unwrap();
    assert_eq!(import_moniker[0]["kind"], "import");

    // Library document moniker also answers as `import`.
    let lib_text = svc
        .call(req(
            "workspace/textDocumentContent",
            json!({"uri": lib_uri}),
        ))
        .await
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let lib_moniker = svc
        .call(req(
            "textDocument/moniker",
            json!({"textDocument": {"uri": lib_uri}, "position": pos(&lib_text, "ping")}),
        ))
        .await
        .unwrap();
    assert_eq!(lib_moniker[0]["kind"], "import");

    // `workspaceSymbol/resolve` echoes the already-located symbol back unchanged.
    let sym = json!({
        "name": "Box",
        "kind": 5,
        "location": {"uri": uris[0], "range": Range::default()},
    });
    assert_eq!(
        svc.call(req("workspaceSymbol/resolve", sym.clone()))
            .await
            .unwrap(),
        sym
    );
}

#[tokio::test]
async fn position_encodings_utf8_utf16_and_utf32_align_non_ascii_navigation() {
    let java = "/* é 😀 */ public class Target {}\n";
    let kotlin = "/* é 😀 */ fun use(t: Target): Target = t\n";
    // Prefix `"/* é 😀 */ "` has 14 UTF-8 bytes, 11 UTF-16 units, and 10 Unicode scalar values.
    // `"public class "` is 13 ASCII chars; `"fun use(t: "` is 11 ASCII chars.
    for (encoding, decl_col, use_col) in [
        (Encoding::Utf8, 27u64, 25u64),
        (Encoding::Utf16, 24, 22),
        (Encoding::Utf32, 23, 21),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut svc, _wire, uris) = harness(
            dir.path(),
            &[("Target.java", java), ("Use.kt", kotlin)],
            Vec::new(),
            encoding,
            AvailabilityLevel::FullSemantic,
            json!({}),
        );
        let def = svc
            .call(req(
                "textDocument/definition",
                json!({
                    "textDocument": {"uri": uris[1]},
                    "position": {"line": 0, "character": use_col},
                }),
            ))
            .await
            .unwrap();
        assert_eq!(def[0]["uri"], json!(uris[0]), "{encoding:?}: {def}");
        assert_eq!(
            def[0]["range"]["start"],
            json!({"line": 0, "character": decl_col}),
            "{encoding:?}: {def}"
        );
        assert_eq!(
            def[0]["range"]["end"],
            json!({"line": 0, "character": decl_col + 6}),
            "{encoding:?}: {def}"
        );
    }
}
