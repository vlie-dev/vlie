// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::time::Duration;

use gen_lsp_types::Uri;
use serde_json::{Value, json};
use vlie_analysis::UnitReport;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_lsp_delivery::push::ComputedReport;
use vlie_lsp_session::delivery::push::{prune_excluded, publish_computed, tick};
use vlie_lsp_session::diagnostics::{FileReport, Rendering, file_diagnostics_from_reports};
use vlie_lsp_session::server::{OpenDocument, ServerState, UriMapper};
use vlie_lsp_session::uri;
use vlie_salsa::TestDb;
use vlie_vfs::FileLanguage;

use crate::support::wire::ServeWire as _;

#[tokio::test]
async fn partial_diagnostic_delivery_marks_published_items() {
    let (db, unit) = TestDb::single_java("class A {}");
    let uri = Uri::from("file:///A.java");
    let report = file_diagnostics_from_reports(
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
        Rendering::default(),
        &UriMapper::default(),
    );
    for supports_data in [false, true] {
        let (client, mut wire) = crate::support::wire::Wire::capture();
        client.filter().set_client(json!({
            "textDocument": {"publishDiagnostics": {"dataSupport": supports_data}}
        }));
        let mut state = ServerState::new(client);
        let file = state
            .workspace
            .vfs
            .intern_file(Path::new("/w/A.java"), FileLanguage::Java);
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

#[tokio::test]
async fn stale_open_and_reopened_closed_reports_cannot_clear_current_diagnostics() {
    let (client, mut wire) = crate::support::wire::Wire::capture();
    client.filter().set_client(json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}}
    }));
    let mut state = ServerState::new(client);
    let path = Path::new("/User.java");
    let file = state.workspace.vfs.intern_file(path, FileLanguage::Java);
    let uri = uri::from_path(path);
    state
        .open
        .insert(path.to_owned(), OpenDocument { file, version: 3 });
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: uri.clone(),
            version: Some(3),
            report: crate::support::report(1),
        }],
    );
    let first = wire
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(first["params"]["version"], 3);
    assert_ne!(first["params"]["diagnostics"], json!([]));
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
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["version"], 3);
    assert_eq!(cleared["params"]["diagnostics"], json!([]));
}

#[tokio::test]
async fn a_cleared_closed_report_is_forgotten() {
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let path = Path::new("/w/User.java");
    let file = state.workspace.vfs.intern_file(path, FileLanguage::Java);
    let uri = uri::from_path(path);
    let held = crate::support::report(1);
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
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_ne!(first["params"]["diagnostics"], json!([]));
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
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["diagnostics"], json!([]));
    assert_eq!(state.delivery.retained_paths().count(), 0);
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
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(
        restored["params"]["diagnostics"],
        first["params"]["diagnostics"]
    );
}

/// REQ-9907: a working set that changes under a connection drops the closed files it leaves out.
#[tokio::test]
async fn a_closed_file_outside_the_working_set_is_pruned() {
    let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [{"id": ":core", "source_roots": []}],
    }))
    .unwrap();
    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let path = Path::new("/w/User.java");
    let file = state.workspace.vfs.intern_file(path, FileLanguage::Java);
    let uri = uri::from_path(path);
    let held = crate::support::report(1);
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
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    state.workspace.working_sets.push(
        "/w".into(),
        vlie_workspace::WorkingSet::from_config(&config),
        vlie_workspace::RootModules::default(),
        vlie_workspace::SourceLayout::default(),
    );
    let mut stale = crate::support::report(2);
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
    wire.until(|m| m["params"]["message"] == "reports checked")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "textDocument/publishDiagnostics")
    );

    state.workspace.working_sets.push(
        "/w".into(),
        vlie_workspace::WorkingSet::from_config(&config),
        vlie_workspace::RootModules::default(),
        vlie_workspace::SourceLayout::default(),
    );
    prune_excluded(&mut state);
    let cleared = wire
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["diagnostics"], json!([]));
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
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(
        restored["params"]["diagnostics"],
        first["params"]["diagnostics"]
    );
}

#[tokio::test]
async fn closed_ticks_drain_a_bounded_prefix_without_repeating_files() {
    let mut state = crate::support::state::closed_state();
    let (client, _wire) = crate::support::wire::Wire::capture();
    state.client = client;
    let files: Vec<_> = (0..35)
        .map(|index| {
            let path = PathBuf::from(format!("/closed/A{index}.java"));
            let file = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
            (file, uri::from_path(&path))
        })
        .collect();
    let reports = files.iter().map(|(file, uri)| ComputedReport {
        file: *file,
        uri: uri.clone(),
        version: None,
        report: crate::support::report(1),
    });
    publish_computed(&mut state, reports.collect());
    state.delivery.queue_closed(&state.open);
    let mut seen = Vec::new();
    for size in [16, 16, 3, 0] {
        let view = vlie_lsp_delivery::WorkingSetView {
            sets: &state.workspace.working_sets,
            db: &state.workspace.db,
            vfs: &state.workspace.vfs,
        };
        let batch = state.delivery.closed_targets(&state.open, &view);
        assert_eq!(batch.len(), size);
        seen.extend(batch.into_iter().map(|target| target.file));
    }
    assert!(seen.into_iter().eq(files.into_iter().map(|(file, _)| file)));
}

#[tokio::test]
async fn versioned_and_unversioned_publish_follow_client_version_support() {
    for version_support in [false, true] {
        let (client, mut wire) = crate::support::wire::Wire::capture();
        client.filter().set_client(json!({
            "textDocument": {"publishDiagnostics": {"versionSupport": version_support}}
        }));
        let mut state = ServerState::new(client);
        let (open_path, closed_path) = (Path::new("/w/Open.java"), Path::new("/w/Closed.kt"));
        let open_file = state
            .workspace
            .vfs
            .intern_file(open_path, FileLanguage::Java);
        let closed_file = state
            .workspace
            .vfs
            .intern_file(closed_path, FileLanguage::Kotlin);
        state.open.insert(
            open_path.to_owned(),
            OpenDocument {
                file: open_file,
                version: 7,
            },
        );
        publish_computed(
            &mut state,
            vec![
                ComputedReport {
                    file: open_file,
                    uri: uri::from_path(open_path),
                    version: Some(7),
                    report: crate::support::report(1),
                },
                ComputedReport {
                    file: closed_file,
                    uri: uri::from_path(closed_path),
                    version: None,
                    report: crate::support::report(1),
                },
            ],
        );
        let first = wire
            .until(|m| m["method"] == "textDocument/publishDiagnostics")
            .await;
        let second = wire
            .until(|m| m["method"] == "textDocument/publishDiagnostics")
            .await;
        if version_support {
            assert_eq!(first["params"]["version"], 7);
        } else {
            assert!(first["params"].get("version").is_none());
        }
        assert!(second["params"].get("version").is_none());
    }
}

#[tokio::test]
async fn document_closed_mid_computation_rejects_late_versioned_report() {
    let (client, mut wire) = crate::support::wire::Wire::capture();
    client.filter().set_client(json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}}
    }));
    let mut state = ServerState::new(client);
    let path = Path::new("/w/MidClose.java");
    let file = state.workspace.vfs.intern_file(path, FileLanguage::Java);
    let doc_uri = uri::from_path(path);
    state
        .open
        .insert(path.to_owned(), OpenDocument { file, version: 2 });

    state.open.remove(path);
    vlie_lsp_session::delivery::document_closed(&mut state, file, doc_uri.clone());
    let cleared = wire
        .until(|m| m["method"] == "textDocument/publishDiagnostics")
        .await;
    assert_eq!(cleared["params"]["diagnostics"], json!([]));

    publish_computed(
        &mut state,
        vec![ComputedReport {
            file,
            uri: doc_uri,
            version: Some(2),
            report: crate::support::report(2),
        }],
    );
    assert_eq!(state.delivery.retained_paths().count(), 0);
    vlie_lsp_protocol::window_log::log_info(&state.client, "after-late-report");
    wire.until(|m| m["params"]["message"] == "after-late-report")
        .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "textDocument/publishDiagnostics")
    );
}

#[tokio::test]
async fn internal_error_diagnostics_log_to_window_on_publish() {
    let (java_db, java_unit) = TestDb::single_java("class A {}");
    let mut java_report = file_diagnostics_from_reports(
        java_db.db(),
        &[UnitReport {
            unit: java_unit,
            diagnostics: [Diagnostic::with_args(
                DiagnosticKind::JInternalError,
                rowan::TextRange::up_to(5.into()),
                ["typecheck".into(), "boom".into()],
            )]
            .into(),
            partial: false,
            capped: false,
            elapsed: Duration::ZERO,
        }],
        Rendering::default(),
        &UriMapper::default(),
    );
    java_report.items.push(gen_lsp_types::Diagnostic {
        code: Some(gen_lsp_types::Code::String("J01001".to_owned())),
        ..gen_lsp_types::Diagnostic::default()
    });
    java_report.items.push(gen_lsp_types::Diagnostic::default());

    let (kt_db, kt_unit) = TestDb::single_kotlin("class B");
    let kt_report = file_diagnostics_from_reports(
        kt_db.db(),
        &[UnitReport {
            unit: kt_unit,
            diagnostics: [Diagnostic::with_args(
                DiagnosticKind::KInternalError,
                rowan::TextRange::up_to(5.into()),
                ["fir".into(), "crash".into()],
            )]
            .into(),
            partial: false,
            capped: false,
            elapsed: Duration::ZERO,
        }],
        Rendering::default(),
        &UriMapper::default(),
    );

    let (client, mut wire) = crate::support::wire::Wire::capture();
    let mut state = ServerState::new(client);
    let j_file = state
        .workspace
        .vfs
        .intern_file(Path::new("/w/A.java"), FileLanguage::Java);
    let k_file = state
        .workspace
        .vfs
        .intern_file(Path::new("/w/B.kt"), FileLanguage::Kotlin);
    let j_uri = uri::from_path(Path::new("/w/A.java"));
    let k_uri = uri::from_path(Path::new("/w/B.kt"));
    publish_computed(
        &mut state,
        vec![
            ComputedReport {
                file: j_file,
                uri: j_uri.clone(),
                version: None,
                report: java_report.clone(),
            },
            ComputedReport {
                file: k_file,
                uri: k_uri.clone(),
                version: None,
                report: kt_report,
            },
        ],
    );
    for _ in 0..2 {
        let _ = wire
            .until(|m| m["method"] == "textDocument/publishDiagnostics")
            .await;
    }
    vlie_lsp_protocol::window_log::log_info(&state.client, "logged-barrier");
    wire.until(|m| m["params"]["message"] == "logged-barrier")
        .await;
    let errors: Vec<_> = wire
        .seen()
        .iter()
        .filter(|m| m["method"] == "window/logMessage" && m["params"]["type"] == 1)
        .map(|m| m["params"]["message"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].starts_with(&format!("{}: ", j_uri.0)));
    assert!(errors[1].starts_with(&format!("{}: ", k_uri.0)));

    wire.forget_seen();
    publish_computed(
        &mut state,
        vec![ComputedReport {
            file: j_file,
            uri: j_uri,
            version: None,
            report: java_report,
        }],
    );
    vlie_lsp_protocol::window_log::log_info(&state.client, "dedup-barrier");
    wire.until(|m| m["params"]["message"] == "dedup-barrier")
        .await;
    assert!(wire.seen().is_empty());
}

#[tokio::test]
async fn recheck_ticks_clear_fixed_closed_files_and_shutdown_skips_new_pushes() {
    use gen_lsp_types::{LspNotificationMethod, MessageDirection, Notification};

    enum SeedClosed {}
    impl Notification for SeedClosed {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/seedClosed");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (closed_path, open_path) = (root.join("ClosedClean.java"), root.join("OpenBroken.java"));
    std::fs::write(&closed_path, "class ClosedClean {}\n").unwrap();
    std::fs::write(&open_path, "class OpenBroken {\n").unwrap();
    let closed_for_hook = closed_path.clone();

    let mut wire = crate::support::wire::Wire::serve(move |router| {
        router.notification::<SeedClosed>(move |state, _| {
            let file = state.workspace.vfs.lookup(&closed_for_hook).unwrap();
            publish_computed(
                state,
                vec![ComputedReport {
                    file,
                    uri: uri::from_path(&closed_for_hook),
                    version: None,
                    report: crate::support::report(1),
                }],
            );
            state.delivery.queue_closed(&state.open);
            tick(state);
            std::ops::ControlFlow::Continue(())
        });
    });

    wire.initialize_ready(json!({
        "rootUri": uri::from_path(&root).0,
        "capabilities": {"textDocument": {"publishDiagnostics": {"versionSupport": true}}},
        "initializationOptions": {"trusted": false},
        "trace": "messages"
    }))
    .await;

    let closed_uri = uri::from_path(&closed_path).0;
    wire.notify("test/seedClosed", Value::Null).await;
    let _ = wire
        .until(|m| {
            m["method"] == "textDocument/publishDiagnostics"
                && m["params"]["uri"] == closed_uri
                && !m["params"]["diagnostics"].as_array().unwrap().is_empty()
        })
        .await;
    let cleared = wire
        .until(|m| {
            m["method"] == "textDocument/publishDiagnostics"
                && m["params"]["uri"] == closed_uri
                && m["params"]["diagnostics"] == json!([])
        })
        .await;
    assert_eq!(cleared["params"]["diagnostics"], json!([]));

    wire.send_request(10, "shutdown", Value::Null).await;
    assert_eq!(wire.response(10).await["result"], Value::Null);
    wire.forget_seen();

    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri::from_path(&open_path).0,
                "languageId": "java",
                "version": 1,
                "text": "class OpenBroken {"
            }
        }),
    )
    .await;
    wire.send_request(11, "textDocument/hover", json!({})).await;
    assert_eq!(wire.response(11).await["error"]["code"], -32600);
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "textDocument/publishDiagnostics")
    );
    wire.notify("exit", Value::Null).await;
}
