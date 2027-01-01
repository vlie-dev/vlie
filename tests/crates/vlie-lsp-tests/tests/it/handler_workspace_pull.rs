// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Db as _;

use gen_lsp_types::{Uri, WorkspaceDocumentDiagnosticReport};
use rustc_hash::FxHashMap;
use vlie_lsp_delivery::PARTIAL_CHUNK;
use vlie_lsp::pull_diagnostics::workspace::{Pulled, workspace_item};
use vlie_lsp::uri;
use vlie_lsp_tests::report;
use vlie_lsp::router::Router;

#[tokio::test]
async fn review_sync_workspace_pull_advances_past_a_missing_source() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use salsa::Setter as _;
    use serde_json::{Value, json};
    use vlie_vfs::FileLanguage;

    enum MissingSource {}
    impl Request for MissingSource {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/missingSource");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let root = tempfile::tempdir().unwrap();
    let java = root.path().join("Broken.java");
    let kotlin = root.path().join("Broken.kt");
    std::fs::write(&java, "class Broken { int f() { return 1 } }").unwrap();
    std::fs::write(&kotlin, "class Broken { fun f( }").unwrap();
    let missing = root.path().join("Missing.java");
    let missing_uri = uri::from_path(&missing);
    let mut wire = crate::handler_wire::Wire::serve(move |router| {
        router.request::<MissingSource, _>(move |state, _| {
            let file = state
                .workspace
                .vfs
                .intern_file(&missing, FileLanguage::Java);
            state.internal_change();
            state.before_db_mutation(vlie_lsp_session::guard::Update::Disk);
            let workspace = state.workspace.db.workspace().unwrap();
            let mut files = workspace.files(&state.workspace.db).to_vec();
            files.insert(0, file);
            workspace
                .set_files(&mut state.workspace.db)
                .to(files.into());
            std::future::ready(Ok(Value::Null))
        });
    });
    wire.initialize_ready(json!({
        "processId": null,
        "rootUri": uri::from_path(root.path()),
        "capabilities": {"textDocument": {"diagnostic": {}}},
        "trace": "messages"
    }))
    .await;
    wire.wait_for_usage_collection().await;
    wire.send_request(1, "test/missingSource", Value::Null)
        .await;
    assert!(wire.response(1).await.get("result").is_some());
    wire.send_request(
        2,
        "workspace/diagnostic",
        json!({
            "previousResultIds": [{"uri": missing_uri, "value": "previous"}]
        }),
    )
    .await;
    let response = wire.response(2).await;
    let items = response["result"]["items"]
        .as_array()
        .expect("full workspace result");
    assert_eq!(items[0]["uri"], json!(missing_uri));
    assert_eq!(items[0]["items"], json!([]));
    for path in [&java, &kotlin] {
        let uri = json!(uri::from_path(path));
        assert!(
            items.iter().any(|item| {
                item["uri"] == uri && item["items"].as_array().is_some_and(|d| !d.is_empty())
            }),
            "missing later diagnostics for {path:?}: {response}"
        );
    }
}

/// REQ-9856: a clean file with no earlier result is left out, a file the
/// client holds a result for is always reported.
#[test]
fn a_workspace_pull_reports_what_the_client_needs() {
    let uri = Uri::from("file:///A.java");
    assert!(workspace_item(uri.clone(), None, report(0), None).is_none());
    assert!(workspace_item(uri.clone(), None, report(0), Some(&"old".to_owned())).is_some());
    let held = report(2).result_id;
    assert!(matches!(
        workspace_item(uri, None, report(2), Some(&held)),
        Some(WorkspaceDocumentDiagnosticReport::WorkspaceUnchangedDocumentDiagnosticReport(_))
    ));
}

/// REQ-9827: a pull with a partial result token streams its reports in
/// full chunks and the remainder at the end, and answers with none; one
/// without a token answers with every report.
#[test]
fn a_pull_streams_full_chunks_and_answers_the_rest() {
    let (_server, client) =
        vlie_lsp::transport::Session::new(|client| Router::new((), client.filter().clone()));
    let previous = FxHashMap::default();
    let uri = |i: usize| Uri(format!("file:///F{i}.java"));

    let mut pulled = Pulled::new(&client, None, &previous);
    for i in 0..=PARTIAL_CHUNK {
        pulled.emit(uri(i), None, report(1));
    }
    assert_eq!(pulled.finish().unwrap().len(), PARTIAL_CHUNK + 1);

    let token = gen_lsp_types::ProgressToken::Int(1);
    let _guard = client
        .partials()
        .register(token.clone(), "workspace/diagnostic")
        .unwrap();
    let stream = client.partial_sender(token).unwrap();
    let mut pulled = Pulled::new(&client, Some(&stream), &previous);
    for i in 0..=PARTIAL_CHUNK {
        pulled.emit(uri(i), None, report(1));
    }
    // The first chunk went out, and the last file waits for the next.
    assert_eq!(pulled.pending_len(), 1);
    assert!(
        pulled.finish().unwrap().is_empty(),
        "the last chunk streamed"
    );
}
