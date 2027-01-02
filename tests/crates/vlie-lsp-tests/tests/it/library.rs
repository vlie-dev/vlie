// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;

use async_lsp::{AnyRequest, ErrorCode};
use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::Service as _;
use vlie_ide_declaration_rendering::library::document_archive;
use vlie_lsp::library::Served;
use vlie_lsp::uri;
use vlie_lsp_editor_state::library_documents::text_hash;
use vlie_salsa::{AvailabilityLevel, ClasspathInput, JarEntry};

enum ServedSnapshot {}

impl Request for ServedSnapshot {
    type Params = Value;
    type Result = Vec<(String, u64)>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/servedSnapshot");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

fn req(method: &str, params: Value) -> AnyRequest {
    let mut body = serde_json::Map::new();
    body.insert("id".into(), Value::from(1));
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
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

fn build_jar(dir: &Path) -> JarEntry {
    let path = dir.join("deps.jar");
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, method) in [("p/Alpha", "first"), ("p/Beta", "second")] {
        zip.start_file(format!("{name}.class"), options).unwrap();
        zip.write_all(&class_bytes(name, &[(method, "()I")]))
            .unwrap();
    }
    zip.finish().unwrap();
    let digest = vlie_runtime::hash_archive(&path).unwrap();
    JarEntry::new(path, *digest.as_bytes())
}

#[tokio::test]
async fn initialize_advertises_vlie_lib_scheme_only_when_client_declares_content() {
    let mut without = vlie_lsp::router(vlie_lsp_tests::state::closed_client());
    let plain = without
        .call(req(
            "initialize",
            json!({"processId": null, "capabilities": {}}),
        ))
        .await
        .unwrap();
    assert!(
        plain["capabilities"]["workspace"]
            .get("textDocumentContent")
            .is_none()
    );

    let mut with = vlie_lsp::router(vlie_lsp_tests::state::closed_client());
    let declared = with
        .call(req(
            "initialize",
            json!({
                "processId": null,
                "capabilities": {"workspace": {"textDocumentContent": {}}},
            }),
        ))
        .await
        .unwrap();
    assert_eq!(
        declared["capabilities"]["workspace"]["textDocumentContent"]["schemes"],
        json!(["vlie-lib"])
    );
}

#[tokio::test]
async fn text_document_content_serves_stubs_tracks_recency_and_rejects_bad_uris() {
    let dir = tempfile::tempdir().unwrap();
    let jar = build_jar(dir.path());
    let archive = document_archive(&jar);
    let alpha_path = format!("/{archive}/p/Alpha.java");
    let beta_path = format!("/{archive}/p/Beta.java");
    let alpha_uri = uri::library(&alpha_path);
    // Both `vlie-lib:///...` and `vlie-lib:/...` decode to the same rooted path.
    let beta_uri = format!("vlie-lib:{beta_path}");

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, _client) = vlie_lsp::transport::Session::new(move |client| {
        client
            .filter()
            .set_client(json!({"workspace": {"textDocumentContent": {}}}));
        let mut router = vlie_lsp::router(client);
        {
            let db = &mut router.state_mut().workspace.db;
            let classpath = ClasspathInput::new(db, vec![jar].into());
            db.set_classpath(classpath);
            db.set_availability(AvailabilityLevel::FullSemantic);
        }
        assert_eq!(router.state().library.len(), Served::default().len());
        router.request::<ServedSnapshot, _>(|state, _| {
            std::future::ready(Ok(state.library.snapshot()))
        });
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = vlie_lsp_tests::wire::Wire::over(client_io);

    // 1. Fetch Alpha and Beta; both stubs render and record in served order.
    wire.send_request(
        1,
        "workspace/textDocumentContent",
        json!({"uri": alpha_uri}),
    )
    .await;
    let alpha_resp = wire.response(1).await;
    let alpha_text = alpha_resp["result"]["text"].as_str().unwrap();
    assert!(alpha_text.contains("package p;") && alpha_text.contains("Alpha"));

    wire.send_request(2, "workspace/textDocumentContent", json!({"uri": beta_uri}))
        .await;
    let beta_resp = wire.response(2).await;
    let beta_text = beta_resp["result"]["text"].as_str().unwrap();
    assert!(beta_text.contains("Beta") && beta_text.contains("second"));

    wire.send_request(3, "test/servedSnapshot", Value::Null)
        .await;
    assert_eq!(
        wire.response(3).await["result"],
        json!([
            [alpha_path, text_hash(alpha_text)],
            [beta_path, text_hash(beta_text)],
        ])
    );

    // 2. Re-fetching Alpha moves it to the most-recent slot without duplicating it.
    wire.send_request(
        4,
        "workspace/textDocumentContent",
        json!({"uri": alpha_uri}),
    )
    .await;
    assert_eq!(wire.response(4).await["result"]["text"], alpha_text);
    wire.send_request(5, "test/servedSnapshot", Value::Null)
        .await;
    assert_eq!(
        wire.response(5).await["result"],
        json!([
            [beta_path, text_hash(beta_text)],
            [alpha_path, text_hash(alpha_text)],
        ])
    );

    // 3. Closing Beta removes only Beta from `state.library`.
    wire.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": beta_uri}}),
    )
    .await;
    wire.send_request(6, "test/servedSnapshot", Value::Null)
        .await;
    assert_eq!(
        wire.response(6).await["result"],
        json!([[alpha_path, text_hash(alpha_text)]])
    );

    // 4. Non-`vlie-lib:` URIs, non-empty authorities, missing archives, and missing classes
    // all fail with INVALID_PARAMS (-32602).
    for (id, bad_uri) in [
        (7, "file:///tmp/NotLibrary.java".to_owned()),
        (8, "https://example.com/p/Alpha.java".to_owned()),
        (9, format!("vlie-lib://host{alpha_path}")),
        (10, "vlie-lib:///deadbeef/p/Alpha.java".to_owned()),
        (11, format!("vlie-lib:///{archive}/p/Missing.java")),
    ] {
        wire.send_request(id, "workspace/textDocumentContent", json!({"uri": bad_uri}))
            .await;
        let err = wire.response(id).await;
        assert_eq!(
            err["error"]["code"],
            json!(ErrorCode::INVALID_PARAMS.0),
            "{bad_uri}: {err}"
        );
    }

    drop(wire);
    let _ = server_task.await;
}
