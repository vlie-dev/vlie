// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use gen_lsp_types::Uri;
use std::collections::VecDeque;
use vlie_core::FileId;
use vlie_lsp_delivery::push::{ComputedReport, take_batch};
use vlie_lsp_session::delivery::push::{prune_excluded, publish_computed};
use vlie_lsp_session::diagnostics::FileReport;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::uri;

#[tokio::test]
async fn partial_diagnostic_delivery_marks_published_items() {
    use std::time::Duration;
    use vlie_analysis::UnitReport;
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_test_mocks::TestDb;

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

/// A held report is installed by the same real delivery operation that
/// publishes it. Wire receipts are the observable result of subsequent
/// stale, empty or repeated computations.
#[tokio::test]
async fn stale_open_and_reopened_closed_reports_cannot_clear_current_diagnostics() {
    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
    client.filter().set_client(serde_json::json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}}
    }));
    let mut state = ServerState::new(client);
    let path = std::path::Path::new("/User.java");
    let file = state
        .workspace
        .vfs
        .intern_file(path, vlie_vfs::FileLanguage::Java);
    let uri = uri::from_path(path);
    state.open.insert(
        path.to_owned(),
        vlie_lsp_session::server::OpenDocument { file, version: 3 },
    );
    let held = vlie_lsp_tests::report(1);
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: Some(3),
            report: held,
        }],
    );
    let first = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(first["params"]["version"], 3);
    assert_ne!(first["params"]["diagnostics"], serde_json::json!([]));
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
            state
                .delivery
                .retained_paths()
                .any(|retained| retained == path),
            version != Some(3)
        );
    }
    let cleared = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["version"], 3);
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));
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
    let held = vlie_lsp_tests::report(1);
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: None,
            report: held.clone(),
        }],
    );
    let first = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_ne!(first["params"]["diagnostics"], serde_json::json!([]));
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: None,
            report: FileReport::empty(),
        }],
    );
    let cleared = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));
    assert_eq!(state.delivery.retained_paths().count(), 0);
    // A report identical to the one cleared must be published again. If its
    // old result ID were still retained, deduplication would suppress it.
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri,
            version: None,
            report: held,
        }],
    );
    let restored = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(
        restored["params"]["diagnostics"],
        first["params"]["diagnostics"]
    );
}

/// REQ-9907: a working set that changes under a connection, as another
/// editor's reload changes it, drops the closed files it leaves out,
/// with a report computed for one before the change.
#[tokio::test]
async fn a_closed_file_outside_the_working_set_is_pruned() {
    let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [{"id": ":core", "source_roots": []}],
    }))
    .unwrap();
    let (client, mut wire) = vlie_lsp_tests::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let path = std::path::Path::new("/w/User.java");
    let file = state
        .workspace
        .vfs
        .intern_file(path, vlie_vfs::FileLanguage::Java);
    let uri = uri::from_path(path);
    let held = vlie_lsp_tests::report(1);
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: None,
            report: held.clone(),
        }],
    );
    let first = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    state.workspace.working_sets.push(
        "/w".into(),
        vlie_workspace::WorkingSet::from_config(&config),
        vlie_workspace::RootModules::default(),
        vlie_workspace::SourceLayout::default(),
    );
    // The origin is now outside the live working set, so this precomputed
    // report can neither publish nor replace the prior result ID.
    let mut stale = vlie_lsp_tests::report(2);
    stale.result_id = "stale".into();
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: None,
            report: stale,
        }],
    );
    assert!(
        state
            .delivery
            .retained_paths()
            .any(|retained| retained == path)
    );
    state.workspace.working_sets.clear();
    // The old result still deduplicates after the rejected computation.
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: None,
            report: held.clone(),
        }],
    );
    vlie_lsp_protocol::window_log::log_info(&state.client, "reports checked");
    wire.until(|message| message["params"]["message"] == "reports checked")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|message| message["method"] == "textDocument/publishDiagnostics")
    );

    state.workspace.working_sets.push(
        "/w".into(),
        vlie_workspace::WorkingSet::from_config(&config),
        vlie_workspace::RootModules::default(),
        vlie_workspace::SourceLayout::default(),
    );
    prune_excluded(&mut state);
    let cleared = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["diagnostics"], serde_json::json!([]));
    assert_eq!(state.delivery.retained_paths().count(), 0);
    state.workspace.working_sets.clear();
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri,
            version: None,
            report: held,
        }],
    );
    let restored = wire
        .until(|message| message["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(
        restored["params"]["diagnostics"],
        first["params"]["diagnostics"]
    );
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
