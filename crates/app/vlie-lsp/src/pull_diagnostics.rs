// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic pull request entry points and document result identity.

mod workspace;

use async_lsp::ResponseError;
use gen_lsp_types::{
    DocumentDiagnosticReport, DocumentDiagnosticRequest, FullDocumentDiagnosticReport,
    RelatedFullDocumentDiagnosticReport, RelatedUnchangedDocumentDiagnosticReport,
    UnchangedDocumentDiagnosticReport, Uri, WorkspaceDiagnosticRequest,
};
use vlie_salsa::VlieDatabase;

use crate::diagnostics::{FileReport, descriptor_reports_in, file_diagnostics};
use crate::executor::on_snapshot_prepared;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

use crate::delivery::{DIAGNOSTIC_IDENTIFIER, delivered_views, log_internal_errors, sources};
#[cfg(test)]
use workspace::workspace_item;

/// Whether `path` can match any entry produced by `descriptor_reports_in`,
/// avoiding compilation-descriptor aggregation on ordinary source pulls.
fn may_have_descriptor_report(
    db: &VlieDatabase,
    path: &std::path::Path,
    stale: &std::collections::BTreeSet<std::path::PathBuf>,
) -> bool {
    let descriptors = (db.availability() >= vlie_salsa::AvailabilityLevel::FullSemantic)
        .then(|| db.compiler_options())
        .flatten()
        .map(|options| options.descriptors(db));
    let has_descriptors = descriptors.is_some_and(|map| !map.is_empty());
    if stale.is_empty() && !has_descriptors {
        return false;
    }
    if stale.contains(path) {
        return true;
    }
    let canonical = vlie_vfs::Vfs::canonical_path(path);
    if stale.contains(&canonical)
        || stale
            .iter()
            .any(|entry| vlie_vfs::Vfs::canonical_path(entry) == canonical)
    {
        return true;
    }
    descriptors.is_some_and(|map| {
        map.values().any(|descriptor| {
            descriptor.as_path() == path
                || descriptor == &canonical
                || vlie_vfs::Vfs::canonical_path(descriptor) == canonical
        })
    })
}

/// The work of a pull of the document `uri` names, taken from `state` when
/// its run starts, so a pull that waited analyzes only what delivery still
/// admits.
fn document_pull(
    state: &ServerState,
    uri: &Uri,
) -> impl FnOnce(&VlieDatabase) -> Option<FileReport> + Send + 'static + use<> {
    let path = uri::to_path(uri);
    let views = path
        .as_ref()
        .and_then(|path| state.workspace.vfs.lookup(path))
        .map(|file| delivered_views(state, file))
        .unwrap_or_default();
    let rendering = state.delivery.rendering;
    let uris = state.uri_mapper();
    let stale = state.delivery.stale.clone();
    let working_sets = state.workspace.working_sets.module_selection();
    move |db| {
        let Some(sources) = sources(db, &views) else {
            // A build descriptor reports its module's compilation
            // (REQ-9997).
            let path = path.as_ref()?;
            if !may_have_descriptor_report(db, path, &stale) {
                return None;
            }
            return descriptor_reports_in(db, rendering, &stale, &working_sets).take(path);
        };
        let mut report = file_diagnostics(db, &sources, rendering, &uris);
        if let Some(path) = &path
            && may_have_descriptor_report(db, path, &stale)
        {
            descriptor_reports_in(db, rendering, &stale, &working_sets)
                .merge_into(path, &mut report);
        }
        Some(report)
    }
}

fn into_document_report(
    report: Option<FileReport>,
    previous: Option<&str>,
) -> DocumentDiagnosticReport {
    let report = report.unwrap_or_else(FileReport::empty);
    if previous == Some(report.result_id.as_str()) {
        return DocumentDiagnosticReport::RelatedUnchangedDocumentDiagnosticReport(
            RelatedUnchangedDocumentDiagnosticReport {
                related_documents: None,
                unchanged_document_diagnostic_report: UnchangedDocumentDiagnosticReport {
                    result_id: report.result_id,
                },
            },
        );
    }
    DocumentDiagnosticReport::RelatedFullDocumentDiagnosticReport(
        RelatedFullDocumentDiagnosticReport {
            related_documents: None,
            full_document_diagnostic_report: FullDocumentDiagnosticReport {
                result_id: Some(report.result_id),
                items: report.items,
            },
        },
    )
}

/// The single diagnostic provider accepts an omitted identifier for legacy
/// clients and its own announced identifier. A different provider is not
/// ours to report.
fn check_identifier(identifier: Option<&str>) -> Result<(), ResponseError> {
    if identifier.is_some_and(|identifier| identifier != DIAGNOSTIC_IDENTIFIER) {
        return Err(ResponseError::new(
            async_lsp::ErrorCode::INVALID_PARAMS,
            "unknown diagnostic provider identifier",
        ));
    }
    Ok(())
}

pub(super) fn register(router: &mut Router<ServerState>) {
    router
        .request::<DocumentDiagnosticRequest, _>(|state, params| {
            let uri = params.text_document.uri;
            let previous = params.previous_result_id;
            let client = state.client.clone();
            let document = uri.clone();
            let computed = check_identifier(params.identifier.as_deref()).map(|()| {
                on_snapshot_prepared::<DocumentDiagnosticRequest, _, _, _>(
                    state,
                    None,
                    move |state| document_pull(state, &document),
                )
            });
            async move {
                let report = computed?.await?;
                if let Some(report) = &report
                    && previous.as_deref() != Some(report.result_id.as_str())
                {
                    log_internal_errors(&client, &uri, report);
                }
                Ok(into_document_report(report, previous.as_deref()))
            }
        })
        .request::<WorkspaceDiagnosticRequest, _>(|state, params| {
            let computed = check_identifier(params.identifier.as_deref())
                .map(|()| workspace::workspace_pull(state, params));
            async move { computed?.await }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::report;
    use crate::diagnostics::Rendering;
    use gen_lsp_types::WorkspaceDiagnosticReportPartialResult;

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
            crate::diagnostics::file_diagnostics_from_reports(
                db.db(),
                &[view],
                Rendering::default(),
                &crate::server::UriMapper::default(),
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
        for json in [
            serde_json::to_value(document).unwrap(),
            serde_json::to_value(&workspace).unwrap(),
        ] {
            assert_eq!(json["kind"], "full");
            assert_eq!(json["items"][0]["data"]["partial"], true);
            assert!(
                json["items"][0]["message"]
                    .as_str()
                    .unwrap()
                    .ends_with("[partial analysis]")
            );
        }

        let (client, mut wire) = crate::wire_tests::Wire::capture();
        let token = gen_lsp_types::ProgressToken::Int(1);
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
            std::time::Duration::from_secs(5),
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
}

#[cfg(test)]
mod protocol_tests {
    //! Wire contracts shared by document and workspace diagnostic pulls.

    use serde_json::{Value, json};

    use crate::wire_tests::Wire;
    use crate::uri;

    async fn request(wire: &mut Wire, id: i64, method: &str, params: Value) -> Value {
        wire.send_request(id, method, params).await;
        wire.response(id).await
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
            let init = request(
                &mut wire,
                0,
                "initialize",
                json!({
                    "processId": null, "rootUri": uri::from_path(root.path()), "trace": "messages",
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
                        {"language":"java"}, {"language":"kotlin"}, {"scheme":"file","pattern":"**/*.{java,kt,kts}"}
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

            for (id, uri, code) in [(1, &java, "J50001"), (4, &kotlin, "K50001")] {
                let full = request(&mut wire, id, "textDocument/diagnostic", json!({
                    "textDocument":{"uri":uri}, "identifier":"vlie", "partialResultToken":format!("doc-{id}")
                })).await;
                let report = &full["result"];
                assert_eq!(report["kind"], "full", "{full}");
                assert!(report.get("relatedDocuments").is_none());
                let result_id = report["resultId"].as_str().unwrap();
                let diagnostic = report["items"]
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
                let unchanged = request(
                    &mut wire,
                    id + 1,
                    "textDocument/diagnostic",
                    json!({
                        "textDocument":{"uri":uri}, "previousResultId":result_id
                    }),
                )
                .await;
                assert_eq!(
                    unchanged["result"],
                    json!({"kind":"unchanged", "resultId":result_id})
                );
                let wrong = request(
                    &mut wire,
                    id + 2,
                    "textDocument/diagnostic",
                    json!({
                        "textDocument":{"uri":uri}, "identifier":"other"
                    }),
                )
                .await;
                assert_eq!(wrong["error"]["code"], -32602, "{wrong}");
            }
            let full = request(
                &mut wire,
                7,
                "workspace/diagnostic",
                json!({
                    "identifier":"vlie", "previousResultIds":[]
                }),
            )
            .await;
            let reports = full["result"]["items"]
                .as_array()
                .expect("full workspace reports");
            for (uri, version) in [(&java, json!(17)), (&kotlin, Value::Null)] {
                let report = reports.iter().find(|r| r["uri"] == json!(uri)).unwrap();
                assert_eq!(report["kind"], "full");
                assert_eq!(report["version"], version);
                assert!(report.get("version").is_some());
                assert!(report["resultId"].is_string());
            }
            let previous: Vec<_> = reports
                .iter()
                .map(|r| json!({"uri":r["uri"], "value":r["resultId"]}))
                .collect();
            let streamed = request(
                &mut wire,
                8,
                "workspace/diagnostic",
                json!({
                    "previousResultIds":previous, "partialResultToken":"workspace-pull"
                }),
            )
            .await;
            assert_eq!(streamed["result"]["items"], json!([]));
            let progress = wire
                .until(|m| m["method"] == "$/progress" && m["params"]["token"] == "workspace-pull")
                .await;
            let items = progress["params"]["value"]["items"].as_array().unwrap();
            for (uri, version) in [(&java, json!(17)), (&kotlin, Value::Null)] {
                let report = items.iter().find(|r| r["uri"] == json!(uri)).unwrap();
                assert_eq!(report["kind"], "unchanged");
                assert_eq!(report["version"], version);
                assert!(report.get("items").is_none());
                assert_eq!(
                    report["resultId"],
                    reports.iter().find(|r| r["uri"] == json!(uri)).unwrap()["resultId"]
                );
            }
            let wrong = request(
                &mut wire,
                9,
                "workspace/diagnostic",
                json!({
                    "identifier":"other", "previousResultIds":[]
                }),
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
        use super::{FileReport, workspace_item};
        use gen_lsp_types::{
            Diagnostic, ProgressToken, PublishDiagnosticsNotification, PublishDiagnosticsParams,
            Uri, WorkspaceDiagnosticReportPartialResult,
        };

        let uri = Uri::from("file:///A.java");
        let range = json!({"start":{"line":1,"character":2},"end":{"line":1,"character":4}});
        let detail = json!({"location":{"uri":"file:///Base.java", "range":range},"message":"declared here"});
        let data = json!({"partial":true});
        let item: Diagnostic = serde_json::from_value(json!({
            "range":range, "severity":2, "code":"J29002", "source":"vlie", "message":"cast",
            "codeDescription":{"href":"https://vlie.dev/diagnostics/J29002"},
            "tags":[1], "relatedInformation":[detail], "data":data
        }))
        .unwrap();
        // Deliberately give the push and pull capability sets opposite values.
        for push_supported in [false, true] {
            let flags = |supported| {
                json!({"relatedInformation":supported,"codeDescriptionSupport":supported,
                "tagSupport":{"valueSet":if supported {vec![1]} else {vec![2]}},"dataSupport":supported})
            };
            let (client, mut wire) = Wire::capture();
            let mut push = flags(push_supported);
            push["versionSupport"] = json!(push_supported);
            client.filter().set_client(json!({"textDocument":{
                "publishDiagnostics":push,"diagnostic":flags(!push_supported)
            }}));
            client
                .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                    uri: uri.clone(),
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
            let report = FileReport {
                items: vec![item.clone()],
                sources: Vec::new(),
                partial: true,
                result_id: "report".to_owned(),
            };
            let workspace = workspace_item(uri.clone(), Some(12), report, None).unwrap();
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
            assert_eq!(published["params"]["uri"], json!(uri));
            assert_eq!(workspace["uri"], json!(uri));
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
}
