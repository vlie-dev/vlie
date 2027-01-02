// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::{Uri, WorkspaceDocumentDiagnosticReport};
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::diagnostics::FileReport;
use vlie_lsp::pull_diagnostics::workspace::{Pulled, workspace_item};
use vlie_lsp::uri;
use vlie_lsp_delivery::PARTIAL_CHUNK;
use vlie_lsp_tests::report;
use vlie_lsp_tests::wire::ServeWire as _;
use vlie_salsa::{AvailabilityLevel, Db as _};

#[tokio::test]
async fn review_sync_workspace_pull_advances_past_a_missing_source() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use salsa::Setter as _;
    use vlie_vfs::FileLanguage;

    enum MissingSource {}
    impl Request for MissingSource {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/missingSource");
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
        let file_uri = json!(uri::from_path(path));
        assert!(
            items.iter().any(|item| {
                item["uri"] == file_uri && item["items"].as_array().is_some_and(|d| !d.is_empty())
            }),
            "missing later diagnostics for {path:?}: {response}"
        );
    }
}

/// REQ-9856: a clean file with no earlier result is left out, a file the
/// client holds a result for is always reported.
#[test]
fn a_workspace_pull_reports_what_the_client_needs() {
    let file_uri = Uri::from("file:///A.java");
    assert!(workspace_item(file_uri.clone(), None, report(0), None).is_none());
    assert!(workspace_item(file_uri.clone(), None, report(0), Some(&"old".to_owned())).is_some());
    let held = report(2).result_id;
    assert!(matches!(
        workspace_item(file_uri, None, report(2), Some(&held)),
        Some(WorkspaceDocumentDiagnosticReport::WorkspaceUnchangedDocumentDiagnosticReport(_))
    ));
}

/// REQ-9827: a pull with a partial result token streams its reports in
/// full chunks and the remainder at the end, and answers with none; one
/// without a token answers with every report.
#[tokio::test]
async fn a_pull_streams_full_chunks_and_answers_the_rest() {
    let (client, mut wire) = vlie_test_mocks::lsp::Wire::capture();
    let previous = FxHashMap::default();
    let uri_at = |i: usize| Uri(format!("file:///F{i}.java"));

    let mut pulled = Pulled::new(&client, None, &previous);
    for i in 0..=PARTIAL_CHUNK {
        pulled.emit(uri_at(i), None, report(1));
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
        pulled.emit(uri_at(i), None, report(1));
    }
    let first = wire.next().await;
    assert_eq!(first["method"], "$/progress");
    assert_eq!(
        first["params"]["value"]["items"].as_array().unwrap().len(),
        PARTIAL_CHUNK
    );
    assert!(
        pulled.finish().unwrap().is_empty(),
        "the last chunk streamed"
    );
    let remainder = wire.next().await;
    assert_eq!(remainder["method"], "$/progress");
    let items = remainder["params"]["value"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["uri"], uri_at(PARTIAL_CHUNK).0);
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

#[tokio::test]
async fn workspace_pull_orders_active_open_then_other_open_then_working_set_closed() {
    let root = std::path::PathBuf::from("/virtual/pull-diag-workspace");
    let core_dir = root.join("core");
    let excluded_dir = root.join("excluded");
    let config: vlie_project_model::ProjectConfig = serde_json::from_value(json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [
            {
                "id": ":core",
                "source_roots": [{"path": "core", "kind": "source", "language": "java"}]
            },
            {
                "id": ":excluded",
                "source_roots": [{"path": "excluded", "kind": "source", "language": "java"}]
            }
        ]
    }))
    .unwrap();

    let closed_java = core_dir.join("ClosedJava.java");
    let open_other = core_dir.join("OpenOther.kt");
    let open_active = core_dir.join("OpenActive.java");
    let outside = excluded_dir.join("Outside.java");

    let client = vlie_lsp_tests::state::closed_client();
    client
        .filter()
        .set_client(json!({"textDocument": {"diagnostic": {}}}));
    let mut router = vlie_lsp::router(client);
    {
        let state = router.state_mut();
        let (_, files) = vlie_lsp_tests::state::seed_in_memory_workspace(
            state,
            &root,
            &[
                ("core/ClosedJava.java", "class ClosedJava { Missing a; }\n"),
                (
                    "core/OpenOther.kt",
                    "class OpenOther { val b: Missing? = null }\n",
                ),
                ("core/OpenActive.java", "class OpenActive { Missing c; }\n"),
                ("excluded/Outside.java", "class Outside { Missing d; }\n"),
            ],
            AvailabilityLevel::FullSemantic,
        );
        let assignments = std::collections::BTreeMap::from([
            (files[0], smol_str::SmolStr::new(":core")),
            (files[1], smol_str::SmolStr::new(":core")),
            (files[2], smol_str::SmolStr::new(":core")),
            (files[3], smol_str::SmolStr::new(":excluded")),
        ]);
        let module_assignments =
            vlie_salsa::ModuleAssignments::builder(assignments, Default::default())
                .workspace_roots([vlie_core::logical_path(&root)].into_iter().collect())
                .new(&state.workspace.db);
        state
            .workspace
            .db
            .set_module_assignments(module_assignments);
        state.workspace.working_sets.push(
            root.clone(),
            vlie_workspace::WorkingSet::from_config(&config),
            vlie_workspace::RootModules::default(),
            vlie_workspace::SourceLayout::default(),
        );
    }

    let closed_uri = uri::from_path(&closed_java);
    let other_uri = uri::from_path(&open_other);
    let active_uri = uri::from_path(&open_active);
    let outside_uri = uri::from_path(&outside);

    let _ = router.notify(note(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": other_uri,
                "languageId": "kotlin",
                "version": 3,
                "text": "class OpenOther { val b: Missing? = null }\n",
            }
        }),
    ));
    let _ = router.notify(note(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": active_uri,
                "languageId": "java",
                "version": 7,
                "text": "class OpenActive { Missing c; }\n",
            }
        }),
    ));
    // A body edit marks `OpenActive.java` as `delivery.last_active`.
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": active_uri, "version": 8},
            "contentChanges": [{"text": "class OpenActive { Missing c; int ok; }\n"}],
        }),
    ));
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);

    // 1. First pull: active open first, other open second, closed working-set third;
    // closed file outside working set (`Outside.java`) is excluded.
    let first = router
        .call(req(
            "workspace/diagnostic",
            json!({"previousResultIds": []}),
        ))
        .await
        .unwrap();
    let items = first["items"].as_array().unwrap();
    let ordered: Vec<(&str, &Value)> = items
        .iter()
        .map(|item| (item["uri"].as_str().unwrap(), &item["version"]))
        .collect();
    assert_eq!(
        ordered,
        [
            (active_uri.0.as_str(), &json!(8)),
            (other_uri.0.as_str(), &json!(3)),
            (closed_uri.0.as_str(), &Value::Null),
        ]
    );
    assert!(items.iter().all(|item| item["uri"] != json!(outside_uri)));

    // 2. Cached vs uncached mixing + `clear_unreported`:
    // Edit `OpenOther.kt`'s body so `OpenOther.kt` is uncached while `OpenActive.java`
    // and `ClosedJava.java` remain cached, and pass stale `previousResultIds` for a
    // vanished URI, the excluded non-working-set URI, and an already-empty URI.
    let closed_id = router.state().workspace.vfs.lookup(&closed_java).unwrap();
    assert!(
        router
            .state()
            .workspace
            .diagnostics
            .lock()
            .get(closed_id, AvailabilityLevel::FullSemantic)
            .is_some()
    );
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": other_uri, "version": 4},
            "contentChanges": [{"text": "class OpenOther {\n    fun f() { UnknownCall() }\n}\n"}],
        }),
    ));
    // Re-activate `OpenActive.java` without changing its text so it stays first and cached.
    router.state_mut().delivery.last_active = router.state().open_file(&active_uri);

    let vanished_uri = uri::from_path(&root.join("Vanished.java"));
    let already_empty_uri = uri::from_path(&root.join("AlreadyEmpty.java"));
    let extra_vanished: Vec<Uri> = ["Z_h", "Z_c", "Z_a", "Z_f", "Z_b", "Z_g", "Z_d", "Z_e"]
        .into_iter()
        .map(|stem| uri::from_path(&root.join(format!("{stem}.java"))))
        .collect();
    let empty_id = FileReport::empty().result_id;
    let mut prev: Vec<Value> = items
        .iter()
        .map(|item| json!({"uri": item["uri"], "value": item["resultId"]}))
        .collect();
    prev.push(json!({"uri": vanished_uri, "value": "stale-non-empty"}));
    prev.push(json!({"uri": outside_uri, "value": "stale-outside"}));
    for extra in &extra_vanished {
        prev.push(json!({"uri": extra, "value": "stale-extra"}));
    }
    prev.push(json!({"uri": already_empty_uri, "value": empty_id}));

    let second = router
        .call(req(
            "workspace/diagnostic",
            json!({"previousResultIds": prev}),
        ))
        .await
        .unwrap();
    let second_items = second["items"].as_array().unwrap();
    assert_eq!(second_items[0]["uri"], json!(active_uri));
    assert_eq!(second_items[0]["kind"], "unchanged");
    assert_eq!(second_items[1]["uri"], json!(other_uri));
    assert_eq!(second_items[1]["kind"], "full");
    assert_eq!(second_items[1]["version"], json!(4));
    assert_eq!(second_items[2]["uri"], json!(closed_uri));
    assert_eq!(second_items[2]["kind"], "unchanged");

    // `clear_unreported` clears unreported URIs in deterministic sorted order
    // and omits `already_empty_uri`.
    let cleared_tail: Vec<&str> = second_items[3..]
        .iter()
        .map(|item| item["uri"].as_str().unwrap())
        .collect();
    let mut expected_cleared: Vec<&str> = std::iter::once(vanished_uri.0.as_str())
        .chain(std::iter::once(outside_uri.0.as_str()))
        .chain(extra_vanished.iter().map(|u| u.0.as_str()))
        .collect();
    expected_cleared.sort_unstable();
    assert_eq!(cleared_tail, expected_cleared);
    for entry in &second_items[3..] {
        assert_eq!(entry["kind"], "full");
        assert_eq!(entry["items"], json!([]));
        assert_eq!(entry["resultId"], json!(empty_id));
    }
    assert!(
        second_items
            .iter()
            .all(|item| item["uri"] != json!(already_empty_uri))
    );
}

#[test]
fn partial_stream_send_failure_propagates_from_pulled_finish() {
    let client = vlie_lsp_tests::state::closed_client();
    let token = gen_lsp_types::ProgressToken::Int(42);
    let _guard = client
        .partials()
        .register(token.clone(), "workspace/diagnostic")
        .unwrap();
    let stream = client.partial_sender(token).unwrap();
    let previous = FxHashMap::default();
    let mut pulled = Pulled::new(&client, Some(&stream), &previous);
    for i in 0..=PARTIAL_CHUNK + 1 {
        pulled.emit(Uri(format!("file:///Broken{i}.java")), None, report(1));
    }
    let err = pulled.finish().unwrap_err();
    assert_eq!(err.code, ErrorCode::INTERNAL_ERROR);
}
