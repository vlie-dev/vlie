// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use gen_lsp_types::Uri;
use vlie_core::FileId;
use vlie_lsp_session::uri;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::diagnostics::FileReport;
use vlie_lsp_delivery::push::{ComputedReport, take_batch};
use vlie_lsp_session::delivery::push::{prune_excluded, publish_computed};

#[tokio::test]
async fn partial_diagnostic_delivery_marks_published_items() {
    use std::time::Duration;
    use vlie_analysis::UnitReport;
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_salsa::TestDb;

    let (db, unit) = TestDb::single_java("class A {}");
    let uri = Uri::from("file:///A.java");
    let report = vlie_lsp_session::diagnostics::file_diagnostics_from_reports(
        db.db(),
        &[UnitReport {
            unit,
            diagnostics: [Diagnostic::with_args(
                DiagnosticKind::JInternalError,
                rowan::TextRange::up_to(5.into()),
                ["analysis".into(), "failure".into()],
            )]
            .into(),
            partial: true,
            capped: false,
            elapsed: Duration::ZERO,
        }],
        vlie_lsp_session::diagnostics::Rendering::default(),
        &vlie_lsp_session::server::UriMapper::default(),
    );
    for supports_data in [false, true] {
        let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
        client.filter().set_client(serde_json::json!({
            "textDocument": {"publishDiagnostics": {"dataSupport": supports_data}}
        }));
        let mut state = ServerState::new(client);
        let file = state.workspace.vfs.intern_file(
            std::path::Path::new("/w/A.java"),
            vlie_vfs::FileLanguage::Java,
        );
        publish_computed(
            &mut state,
            vec![ComputedReport {
                file,
                uri: uri.clone(),
                version: None,
                report: report.clone(),
            }],
        );
        let published = tokio::time::timeout(
            Duration::from_secs(5),
            wire.until(|message| message["method"] == "textDocument/publishDiagnostics"),
        )
        .await
        .expect("partial diagnostics are published");
        let item = &published["params"]["diagnostics"][0];
        assert!(
            item["message"]
                .as_str()
                .unwrap()
                .ends_with("[partial analysis]")
        );
        if supports_data {
            assert_eq!(item["data"]["partial"], true);
        } else {
            assert!(item.get("data").is_none());
        }
    }
}

#[test]
fn stale_open_and_reopened_closed_reports_cannot_clear_current_diagnostics() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let file = FileId::new(1);
    let uri = Uri::from("file:///User.java");
    state.open.insert(
        "/User.java".into(),
        vlie_lsp_session::server::OpenDocument { file, version: 3 },
    );
    state.delivery.probe().prior_diagnostics.insert(file, uri.clone());
    for version in [Some(2), None, Some(3)] {
        publish_computed(
            &mut state,
            vec![ComputedReport {
                file,
                uri: uri.clone(),
                version,
                report: FileReport::empty(),
            }],
        );
        assert_eq!(
            state.delivery.probe().prior_diagnostics.contains_key(&file),
            version != Some(3)
        );
    }
}

#[tokio::test]
async fn a_cleared_closed_report_is_forgotten() {
    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let path = std::path::Path::new("/w/User.java");
    let file = state
        .workspace
        .vfs
        .intern_file(path, vlie_vfs::FileLanguage::Java);
    let uri = uri::from_path(path);
    state.delivery.probe().prior_diagnostics.insert(file, uri.clone());
    state.delivery.probe().published.insert(file, "held".into());
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri,
            version: None,
            report: FileReport::empty(),
        }],
    );
    let cleared = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        wire.until(|message| message["method"] == "textDocument/publishDiagnostics"),
    )
    .await
    .expect("closed file's prior diagnostics are cleared");
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));
    assert!(state.delivery.probe().prior_diagnostics.is_empty());
    assert!(state.delivery.probe().published.is_empty());
}

/// REQ-9907: a working set that changes under a connection, as another
/// editor's reload changes it, drops the closed files it leaves out,
/// with a report computed for one before the change.
#[test]
fn a_closed_file_outside_the_working_set_is_pruned() {
    let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [{"id": ":core", "source_roots": []}],
    }))
    .unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    let file = state.workspace.vfs.intern_file(
        std::path::Path::new("/w/User.java"),
        vlie_vfs::FileLanguage::Java,
    );
    state.workspace.working_sets.push(
        "/w".into(),
        vlie_workspace::WorkingSet::from_config(&config),
        vlie_workspace::RootModules::default(),
        vlie_workspace::SourceLayout::default(),
    );
    let uri = Uri::from("file:///w/User.java");
    state.delivery.probe().prior_diagnostics.insert(file, uri.clone());
    state.delivery.probe().published.insert(file, "held".to_owned());

    let mut report = FileReport::empty();
    report.items.push(gen_lsp_types::Diagnostic::default());
    report.result_id = "stale".to_owned();
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri,
            version: None,
            report,
        }],
    );
    assert_eq!(state.delivery.probe().published[&file], "held");
    prune_excluded(&mut state);
    assert!(state.delivery.probe().prior_diagnostics.is_empty());
    assert!(state.delivery.probe().published.is_empty());
}

#[test]
fn closed_ticks_drain_a_bounded_prefix_without_repeating_files() {
    let mut queue: VecDeque<_> = (0..35).map(FileId::new).collect();
    let mut seen = Vec::new();
    for size in [16, 16, 3, 0] {
        let batch: Vec<_> = take_batch(&mut queue).collect();
        assert_eq!(batch.len(), size);
        seen.extend(batch);
    }
    assert!(seen.into_iter().eq((0..35).map(FileId::new)));
}
