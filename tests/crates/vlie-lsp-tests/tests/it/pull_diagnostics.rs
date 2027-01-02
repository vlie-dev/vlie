// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::Arc;

use async_lsp::{AnyNotification, AnyRequest, LspService as _};
use gen_lsp_types::{
    Diagnostic, DocumentDiagnosticReport, ProgressToken, PublishDiagnosticsNotification,
    PublishDiagnosticsParams, Uri, WorkspaceDiagnosticReportPartialResult,
};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::diagnostics::{FileReport, Rendering};
use vlie_lsp::pull_diagnostics::into_document_report;
use vlie_lsp::pull_diagnostics::workspace::workspace_item;
use vlie_lsp::uri;
use vlie_lsp_tests::report;
use vlie_lsp_tests::wire::ServeWire as _;
use vlie_salsa::AvailabilityLevel;

use crate::handler_wire::Wire;

async fn wire_request(wire: &mut Wire, id: i64, method: &str, params: Value) -> Value {
    wire.send_request(id, method, params).await;
    wire.response(id).await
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
async fn partial_diagnostic_delivery_marks_each_item_and_changes_result_identity() {
    use vlie_analysis::UnitReport;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    let (db, file) = TestDb::single_java("class A {}");
    let mut view = UnitReport {
        unit: file,
        partial: false,
        capped: false,
        diagnostics: [vlie_diagnostics::Diagnostic::new(
            DiagnosticKind::JInternalError,
            rowan::TextRange::up_to(5.into()),
        )]
        .into(),
        elapsed: std::time::Duration::ZERO,
    };
    let render = |view| {
        vlie_lsp::diagnostics::file_diagnostics_from_reports(
            db.db(),
            &[view],
            Rendering::default(),
            &vlie_lsp::server::UriMapper::default(),
        )
    };
    let complete = render(view.clone());
    assert!(complete.items[0].data.is_none());
    view.partial = true;
    let partial = render(view);
    assert_ne!(complete.result_id, partial.result_id);

    let previous = complete.result_id;
    let document = into_document_report(Some(partial.clone()), Some(&previous));
    let workspace =
        workspace_item(Uri::from("file:///A.java"), None, partial, Some(&previous)).unwrap();
    for json_val in [
        serde_json::to_value(document).unwrap(),
        serde_json::to_value(&workspace).unwrap(),
    ] {
        assert_eq!(json_val["kind"], "full");
        assert_eq!(json_val["items"][0]["data"]["partial"], true);
        assert!(
            json_val["items"][0]["message"]
                .as_str()
                .unwrap()
                .ends_with("[partial analysis]")
        );
    }

    let (client, mut wire) = Wire::capture();
    let token = ProgressToken::Int(1);
    let _guard = client
        .partials()
        .register(token.clone(), "workspace/diagnostic")
        .unwrap();
    let stream = client.partial_sender(token).unwrap();
    stream
        .send(&WorkspaceDiagnosticReportPartialResult {
            items: vec![workspace],
        })
        .unwrap();
    let progress = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        wire.until(|message| message["method"] == "$/progress"),
    )
    .await
    .expect("workspace diagnostics are streamed");
    let item = &progress["params"]["value"]["items"][0]["items"][0];
    assert!(
        item["message"]
            .as_str()
            .unwrap()
            .ends_with("[partial analysis]")
    );
    assert!(item.get("data").is_none());
}

/// REQ-9855: a matching `previousResultId` gets `unchanged`.
#[test]
fn a_matching_previous_result_is_unchanged() {
    let id = report(1).result_id;
    assert!(matches!(
        into_document_report(Some(report(1)), Some(id.as_str())),
        DocumentDiagnosticReport::RelatedUnchangedDocumentDiagnosticReport(_)
    ));
    assert!(matches!(
        into_document_report(Some(report(1)), Some("other")),
        DocumentDiagnosticReport::RelatedFullDocumentDiagnosticReport(_)
    ));
}

/// The one registered provider accepts its identifier or an omitted one.
/// Both forms of delivery share result identity, version and field filtering.
#[tokio::test]
async fn review_protocol_diagnostic_provider_reports_and_fields() {
    for supported in [false, true] {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("p")).unwrap();
        for (path, text) in [
            ("p/Helper.java", "package p; public class Helper {}"),
            ("p/KHelper.kt", "package p\nclass KHelper"),
            ("A.java", "import p.Helper;\nclass A { Missing m; }"),
            (
                "K.kt",
                "import p.KHelper\nclass K { val m: Missing? = null }",
            ),
        ] {
            std::fs::write(root.path().join(path), text).unwrap();
        }
        let java = uri::from_path(&root.path().join("A.java"));
        let kotlin = uri::from_path(&root.path().join("K.kt"));
        let mut wire = Wire::serve(|_| {});
        let init = wire_request(
            &mut wire,
            0,
            "initialize",
            json!({
                "processId": null,
                "rootUri": uri::from_path(root.path()),
                "trace": "messages",
                "capabilities": {"textDocument": {"diagnostic": {
                    "dynamicRegistration": supported,
                    "relatedDocumentSupport": supported,
                    "relatedInformation": supported,
                    "tagSupport": {"valueSet": if supported {vec![1, 2]} else {vec![2]}},
                    "codeDescriptionSupport": supported,
                    "dataSupport": supported,
                    "markupMessageSupport": supported
                }}}
            }),
        )
        .await;
        let provider = &init["result"]["capabilities"]["diagnosticProvider"];
        wire.notify("initialized", json!({})).await;
        let options = if supported {
            assert!(provider.is_null());
            let registration = wire
                .until(|message| {
                    message["method"] == "client/registerCapability"
                        && message["params"]["registrations"]
                            .as_array()
                            .is_some_and(|items| {
                                items
                                    .iter()
                                    .any(|r| r["method"] == "textDocument/diagnostic")
                            })
                })
                .await;
            let entry = registration["params"]["registrations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["method"] == "textDocument/diagnostic")
                .unwrap();
            assert_eq!(entry["id"], "vlie:textDocument/diagnostic");
            assert_eq!(
                entry["registerOptions"]["documentSelector"],
                json!([
                    {"language":"java"},
                    {"language":"kotlin"},
                    {"scheme":"file","pattern":"**/*.{java,kt,kts}"}
                ])
            );
            let options = entry["registerOptions"].clone();
            wire.send(json!({"jsonrpc":"2.0", "id":registration["id"], "result":null}))
                .await;
            options
        } else {
            provider.clone()
        };
        assert_eq!(options["identifier"], "vlie");
        assert_eq!(options["interFileDependencies"], true);
        assert_eq!(options["workspaceDiagnostics"], true);
        assert!(options.get("workDoneProgress").is_none());
        wire.until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("indexed "))
        })
        .await;
        wire.wait_for_usage_collection().await;
        wire.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": java, "languageId":"java", "version":17,
                "text": "import p.Helper;\nclass A { Missing m; }"
            }}),
        )
        .await;
        wire.wait_for_usage_collection().await;

        for (id, file_uri, code) in [(1, &java, "J50001"), (4, &kotlin, "K50001")] {
            let full = wire_request(
                &mut wire,
                id,
                "textDocument/diagnostic",
                json!({
                    "textDocument": {"uri": file_uri},
                    "identifier": "vlie",
                    "partialResultToken": format!("doc-{id}")
                }),
            )
            .await;
            let pulled = &full["result"];
            assert_eq!(pulled["kind"], "full", "{full}");
            assert!(pulled.get("relatedDocuments").is_none());
            let result_id = pulled["resultId"].as_str().unwrap();
            let diagnostic = pulled["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["code"] == code)
                .unwrap_or_else(|| panic!("missing {code}: {full}"));
            assert_eq!(diagnostic["source"], "vlie");
            assert!(
                diagnostic["severity"]
                    .as_u64()
                    .is_some_and(|severity| (1..=4).contains(&severity))
            );
            let range = &diagnostic["range"];
            assert_eq!(range["start"]["line"], 0);
            assert_eq!(range["end"]["line"], 0);
            assert!(
                range["end"]["character"].as_u64().unwrap()
                    > range["start"]["character"].as_u64().unwrap()
            );
            if supported {
                assert_eq!(diagnostic["tags"], json!([1]));
                assert_eq!(
                    diagnostic["codeDescription"]["href"],
                    format!("https://vlie.dev/diagnostics/{code}")
                );
                assert_eq!(diagnostic["message"]["kind"], "markdown");
                assert!(!diagnostic["message"]["value"].as_str().unwrap().is_empty());
            } else {
                assert!(diagnostic.get("tags").is_none());
                assert!(diagnostic.get("codeDescription").is_none());
                assert!(!diagnostic["message"].as_str().unwrap().is_empty());
            }
            assert!(
                diagnostic.get("data").is_none(),
                "complete report has no partial marker"
            );
            let unchanged = wire_request(
                &mut wire,
                id + 1,
                "textDocument/diagnostic",
                json!({
                    "textDocument": {"uri": file_uri},
                    "previousResultId": result_id
                }),
            )
            .await;
            assert_eq!(
                unchanged["result"],
                json!({"kind":"unchanged", "resultId":result_id})
            );
            let wrong = wire_request(
                &mut wire,
                id + 2,
                "textDocument/diagnostic",
                json!({
                    "textDocument": {"uri": file_uri},
                    "identifier": "other"
                }),
            )
            .await;
            assert_eq!(wrong["error"]["code"], -32602, "{wrong}");
        }
        let full = wire_request(
            &mut wire,
            7,
            "workspace/diagnostic",
            json!({"identifier": "vlie", "previousResultIds": []}),
        )
        .await;
        let reports = full["result"]["items"]
            .as_array()
            .expect("full workspace reports");
        for (file_uri, version) in [(&java, json!(17)), (&kotlin, Value::Null)] {
            let found = reports
                .iter()
                .find(|r| r["uri"] == json!(file_uri))
                .unwrap();
            assert_eq!(found["kind"], "full");
            assert_eq!(found["version"], version);
            assert!(found.get("version").is_some());
            assert!(found["resultId"].is_string());
        }
        let previous: Vec<_> = reports
            .iter()
            .map(|r| json!({"uri": r["uri"], "value": r["resultId"]}))
            .collect();
        let streamed = wire_request(
            &mut wire,
            8,
            "workspace/diagnostic",
            json!({
                "previousResultIds": previous,
                "partialResultToken": "workspace-pull"
            }),
        )
        .await;
        assert_eq!(streamed["result"]["items"], json!([]));
        let progress = wire
            .until(|m| m["method"] == "$/progress" && m["params"]["token"] == "workspace-pull")
            .await;
        let items = progress["params"]["value"]["items"].as_array().unwrap();
        for (file_uri, version) in [(&java, json!(17)), (&kotlin, Value::Null)] {
            let found = items.iter().find(|r| r["uri"] == json!(file_uri)).unwrap();
            assert_eq!(found["kind"], "unchanged");
            assert_eq!(found["version"], version);
            assert!(found.get("items").is_none());
            assert_eq!(
                found["resultId"],
                reports
                    .iter()
                    .find(|r| r["uri"] == json!(file_uri))
                    .unwrap()["resultId"]
            );
        }
        let wrong = wire_request(
            &mut wire,
            9,
            "workspace/diagnostic",
            json!({"identifier": "other", "previousResultIds": []}),
        )
        .await;
        assert_eq!(wrong["error"]["code"], -32602, "{wrong}");
        assert!(
            wire.seen()
                .iter()
                .all(|m| m["method"] != "textDocument/publishDiagnostics")
        );
        assert!(wire.seen().iter().all(|m| {
            m["method"] != "$/progress"
                || !m["params"]["token"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("doc-"))
        }));
    }
}

/// The same diagnostic flags survive in both push and streamed pull when the
/// client declares them, and are omitted under the opposite negotiation.
#[tokio::test]
async fn review_protocol_diagnostic_optional_fields_follow_delivery_scope() {
    let file_uri = Uri::from("file:///A.java");
    let range = json!({"start":{"line":1,"character":2},"end":{"line":1,"character":4}});
    let detail = json!({
        "location": {"uri": "file:///Base.java", "range": range},
        "message": "declared here"
    });
    let data = json!({"partial":true});
    let item: Diagnostic = serde_json::from_value(json!({
        "range": range, "severity": 2, "code": "J29002", "source": "vlie", "message": "cast",
        "codeDescription": {"href": "https://vlie.dev/diagnostics/J29002"},
        "tags": [1], "relatedInformation": [detail], "data": data
    }))
    .unwrap();
    for push_supported in [false, true] {
        let flags = |supported| {
            json!({
                "relatedInformation": supported,
                "codeDescriptionSupport": supported,
                "tagSupport": {"valueSet": if supported {vec![1]} else {vec![2]}},
                "dataSupport": supported
            })
        };
        let (client, mut wire) = Wire::capture();
        let mut push = flags(push_supported);
        push["versionSupport"] = json!(push_supported);
        client.filter().set_client(json!({"textDocument":{
            "publishDiagnostics": push,
            "diagnostic": flags(!push_supported)
        }}));
        client
            .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                uri: file_uri.clone(),
                version: Some(12),
                diagnostics: vec![item.clone()],
            })
            .unwrap();
        let published = wire
            .until(|m| m["method"] == "textDocument/publishDiagnostics")
            .await;
        let token = ProgressToken::Int(7);
        let _guard = client
            .partials()
            .register(token.clone(), "workspace/diagnostic")
            .unwrap();
        let file_report = FileReport {
            items: vec![item.clone()],
            sources: Vec::new(),
            partial: true,
            result_id: "report".to_owned(),
        };
        let workspace = workspace_item(file_uri.clone(), Some(12), file_report, None).unwrap();
        client
            .partial_sender(token)
            .unwrap()
            .send(&WorkspaceDiagnosticReportPartialResult {
                items: vec![workspace],
            })
            .unwrap();
        let streamed = wire.until(|m| m["method"] == "$/progress").await;
        let workspace = &streamed["params"]["value"]["items"][0];
        assert_eq!(streamed["params"]["token"], 7);
        assert_eq!(published["params"]["uri"], json!(file_uri));
        assert_eq!(workspace["uri"], json!(file_uri));
        assert_eq!(workspace["version"], 12);
        assert_eq!(
            published["params"].get("version"),
            push_supported.then_some(&json!(12))
        );
        for (supported, diagnostic) in [
            (push_supported, &published["params"]["diagnostics"][0]),
            (!push_supported, &workspace["items"][0]),
        ] {
            assert_eq!(diagnostic["range"], range);
            assert_eq!(diagnostic["severity"], 2);
            assert_eq!(diagnostic["code"], "J29002");
            assert_eq!(diagnostic["source"], "vlie");
            assert_eq!(diagnostic["message"], "cast");
            if supported {
                assert_eq!(diagnostic["tags"], json!([1]));
                assert_eq!(
                    diagnostic["codeDescription"]["href"],
                    "https://vlie.dev/diagnostics/J29002"
                );
                assert_eq!(diagnostic["relatedInformation"], json!([detail]));
                assert_eq!(diagnostic["data"], data);
            } else {
                for field in ["tags", "codeDescription", "relatedInformation", "data"] {
                    assert!(diagnostic.get(field).is_none(), "{field}: {diagnostic}");
                }
            }
        }
    }
}

#[tokio::test]
async fn document_diagnostic_returns_unchanged_until_an_edit_modifies_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let client = vlie_lsp_tests::state::closed_client();
    client
        .filter()
        .set_client(json!({"textDocument": {"diagnostic": {}}}));
    let mut router = vlie_lsp::router(client);
    let java_uri = uri::from_path(&dir.path().join("Edit.java"));
    let kt_uri = uri::from_path(&dir.path().join("Edit.kt"));
    for (doc_uri, lang, text) in [
        (&java_uri, "java", "class Edit { UnknownType f; }\n"),
        (
            &kt_uri,
            "kotlin",
            "class EditKt { val f: UnknownType? = null }\n",
        ),
    ] {
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {"uri": doc_uri, "languageId": lang, "version": 1, "text": text}
            }),
        ));
    }
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);

    for (doc_uri, fixed) in [
        (&java_uri, "class Edit { int f; }\n"),
        (&kt_uri, "class EditKt { val f: Int = 1 }\n"),
    ] {
        let first = router
            .call(req(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": doc_uri}}),
            ))
            .await
            .unwrap();
        assert_eq!(first["kind"], "full");
        assert!(!first["items"].as_array().unwrap().is_empty());
        let first_id = first["resultId"].as_str().unwrap().to_owned();

        let same = router
            .call(req(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": doc_uri}, "previousResultId": first_id}),
            ))
            .await
            .unwrap();
        assert_eq!(same, json!({"kind": "unchanged", "resultId": first_id}));

        let _ = router.notify(note(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": doc_uri, "version": 2},
                "contentChanges": [{"text": fixed}],
            }),
        ));
        let after_edit = router
            .call(req(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": doc_uri}, "previousResultId": first_id}),
            ))
            .await
            .unwrap();
        assert_eq!(after_edit["kind"], "full");
        assert_eq!(after_edit["items"], json!([]));
        let second_id = after_edit["resultId"].as_str().unwrap();
        assert_ne!(second_id, first_id);

        let unchanged_empty = router
            .call(req(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": doc_uri}, "previousResultId": second_id}),
            ))
            .await
            .unwrap();
        assert_eq!(
            unchanged_empty,
            json!({"kind": "unchanged", "resultId": second_id})
        );
    }
}

#[tokio::test]
async fn descriptor_diagnostics_merge_into_build_scripts_and_skip_unknown_files() {
    let root = std::path::PathBuf::from("/virtual/pull-diag-descriptors");
    let pom = root.join("pom.xml");
    let gradle_kts = root.join("build.gradle.kts");
    let model_json = root.join(".vlie").join("project.json");
    let skipped = root.join("skip").join("Skipped.java");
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
                "id": ":skip",
                "source_roots": [{"path": "skip", "kind": "source", "language": "java"}]
            }
        ]
    }))
    .unwrap();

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
                ("build.gradle.kts", "val broken: MissingType = 1\n"),
                ("skip/Skipped.java", "class Skipped { Missing m; }\n"),
            ],
            AvailabilityLevel::FullSemantic,
        );
        let assignments =
            std::collections::BTreeMap::from([(files[1], smol_str::SmolStr::new(":skip"))]);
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
        state.delivery.stale = Arc::new(BTreeSet::from([
            pom.clone(),
            gradle_kts.clone(),
            model_json.clone(),
        ]));
    }
    // Open `build.gradle.kts` so it has both KotlinScript source errors and stale-model status.
    let gradle_uri = uri::from_path(&gradle_kts);
    let _ = router.notify(note(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": gradle_uri,
                "languageId": "kotlin",
                "version": 1,
                "text": "val broken: MissingType = 1\n",
            }
        }),
    ));
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);

    // 1. Standalone descriptors `pom.xml` and `.vlie/project.json` report stale project model.
    for descriptor_path in [&pom, &model_json] {
        let pulled = router
            .call(req(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri::from_path(descriptor_path)}}),
            ))
            .await
            .unwrap();
        assert_eq!(pulled["kind"], "full");
        assert_eq!(pulled["items"].as_array().unwrap().len(), 1, "{pulled}");
    }

    // 2. Open `build.gradle.kts` merges its KotlinScript error with the descriptor diagnostic.
    let merged = router
        .call(req(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": gradle_uri}}),
        ))
        .await
        .unwrap();
    let merged_items = merged["items"].as_array().unwrap();
    assert!(
        merged_items.len() >= 2
            && merged_items.iter().any(|d| d["code"] == "K06001")
            && merged_items.iter().any(|d| d["code"] == "J33063"),
        "{merged}"
    );

    // 3. Unknown files and closed files outside the working set return an empty full report.
    let empty_id = FileReport::empty().result_id;
    for closed_uri in [
        uri::from_path(&root.join("Unknown.java")),
        uri::from_path(&skipped),
    ] {
        let empty = router
            .call(req(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": closed_uri}}),
            ))
            .await
            .unwrap();
        assert_eq!(
            empty,
            json!({"kind": "full", "resultId": empty_id, "items": []})
        );
    }
}
