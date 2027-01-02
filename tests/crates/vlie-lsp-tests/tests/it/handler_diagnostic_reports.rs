// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::WorkspaceDiagnosticReportPartialResult;
use gen_lsp_types::{DocumentDiagnosticReport, Uri};
use vlie_lsp::diagnostics::Rendering;
use vlie_lsp::pull_diagnostics::into_document_report;
use vlie_lsp::pull_diagnostics::workspace::workspace_item;
use vlie_lsp_tests::report;

#[tokio::test]
async fn partial_diagnostic_delivery_marks_each_item_and_changes_result_identity() {
    use vlie_analysis::UnitReport;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_test_mocks::TestDb;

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

    let (client, mut wire) = crate::handler_wire::Wire::capture();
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
