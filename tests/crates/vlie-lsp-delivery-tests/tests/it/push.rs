// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a push computes on a snapshot, and which of its reports still
//! reach the client.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gen_lsp_types::Uri;
use serde_json::json;
use vlie_analysis::{Jobs, UnitReport};
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_ide_diagnostic_reports::Demand;
use vlie_lsp_delivery::push::{
    ComputedReport, compute, prune_excluded, publish_computed, publish_descriptors,
};
use vlie_lsp_delivery::{Batch, Delivery, Target};
use vlie_lsp_editor_state::working_set::ModuleWorkingSets;
use vlie_lsp_execution::{Lease, Snapshots};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::diagnostics::{FileReport, Rendering, file_diagnostics_from_reports};
use vlie_lsp_protocol::uri_mapper::UriMapper;
use vlie_lsp_scheduling::superseding::CancelHandle;
use vlie_salsa::{AvailabilityLevel, TestDb, VlieDatabase};
use vlie_test_mocks::lsp::Wire;

use crate::support::{PUBLISH, Workspace, gone, publishes, report, uri};

/// A wire to a client that takes the version of a publish.
fn versioned() -> (Client, Wire) {
    let (client, wire) = Wire::capture();
    client.filter().set_client(json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}}
    }));
    (client, wire)
}

/// Publish `report` for `file` computed at `version`.
fn publish(
    delivery: &mut Delivery,
    client: &Client,
    workspace: &Workspace,
    file: FileId,
    version: Option<i32>,
    report: FileReport,
) {
    let computed = ComputedReport {
        file,
        uri: vlie_lsp_protocol::uri::from_path(workspace.vfs.file_path(file)),
        version,
        report,
    };
    publish_computed(
        delivery,
        client,
        &workspace.open,
        &workspace.view(),
        vec![computed],
    );
}

/// REQ-1302: a report of a version the client left, or of a document it
/// opened or closed since, is dropped, and leaves what the client was last
/// sent in force.
#[tokio::test]
async fn a_report_of_another_version_is_dropped() {
    let (client, mut wire) = versioned();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let file = workspace.name("/User.java");
    let uri = uri("/User.java").0;
    workspace.open(file, 3);
    publish(&mut delivery, &client, &workspace, file, Some(3), report(1));
    for version in [Some(2), Some(4), None] {
        publish(
            &mut delivery,
            &client,
            &workspace,
            file,
            version,
            FileReport::empty(),
        );
        assert_eq!(
            delivery.retained_paths().collect::<Vec<_>>(),
            [PathBuf::from("/User.java")],
            "{version:?}"
        );
    }
    publish(
        &mut delivery,
        &client,
        &workspace,
        file,
        Some(3),
        FileReport::empty(),
    );
    assert_eq!(delivery.retained_paths().count(), 0);
    workspace.close(file);
    publish(&mut delivery, &client, &workspace, file, Some(3), report(2));
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri.clone(), Some(3), 1), (uri, Some(3), 0)]
    );
}

/// REQ-8805: a file is published again only when its result differs from
/// the last one sent, at whatever version it was computed.
#[tokio::test]
async fn an_unchanged_result_is_sent_once() {
    let (client, mut wire) = versioned();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let file = workspace.name("/w/A.java");
    let uri = uri("/w/A.java").0;
    for (version, count) in [(1, 0), (2, 0), (3, 2), (4, 2), (5, 1), (6, 2)] {
        workspace.open(file, version);
        publish(
            &mut delivery,
            &client,
            &workspace,
            file,
            Some(version),
            report(count),
        );
    }
    // The first result of an open document goes out even when it is empty.
    assert_eq!(
        publishes(&client, &mut wire).await,
        [
            (uri.clone(), Some(1), 0),
            (uri.clone(), Some(3), 2),
            (uri.clone(), Some(5), 1),
            (uri, Some(6), 2),
        ]
    );
}

/// A closed file without diagnostics is published only to clear what the
/// client holds, and a cleared one is forgotten, so the same diagnostics
/// are sent again when they return.
#[tokio::test]
async fn a_cleared_closed_report_is_forgotten() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let file = workspace.name("/w/User.java");
    let uri = uri("/w/User.java").0;
    for count in [0, 1, 0, 0] {
        publish(
            &mut delivery,
            &client,
            &workspace,
            file,
            None,
            report(count),
        );
    }
    assert_eq!(delivery.retained_paths().count(), 0);
    publish(&mut delivery, &client, &workspace, file, None, report(1));
    assert_eq!(
        publishes(&client, &mut wire).await,
        [
            (uri.clone(), None, 1),
            (uri.clone(), None, 0),
            (uri, None, 1)
        ]
    );
}

/// A report the client never took isn't recorded as published, so the next
/// computation of the same result is sent.
#[tokio::test]
async fn a_failed_publish_is_not_recorded() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let file = workspace.name("/w/A.java");
    let descriptor = PathBuf::from("/w/pom.xml");
    for client in [&gone(), &client] {
        publish(&mut delivery, client, &workspace, file, None, report(1));
        publish_descriptors(
            &mut delivery,
            client,
            &workspace.open,
            &[],
            vec![(descriptor.clone(), report(1))],
        );
    }
    assert_eq!(
        publishes(&client, &mut wire).await,
        [
            (uri("/w/A.java").0, None, 1),
            (uri("/w/pom.xml").0, None, 1)
        ]
    );
}

/// REQ-1228: an item of an analysis that recovered from a failure carries
/// the partial marker in its message, and in its data for a client that
/// takes data.
#[tokio::test]
async fn a_partial_report_marks_its_published_items() {
    let (db, unit) = TestDb::single_java("class A {}");
    let partial = file_diagnostics_from_reports(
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
        let (client, mut wire) = Wire::capture();
        client.filter().set_client(json!({
            "textDocument": {"publishDiagnostics": {"dataSupport": supports_data}}
        }));
        let mut workspace = Workspace::new();
        let file = workspace.name("/w/A.java");
        publish(
            &mut Delivery::default(),
            &client,
            &workspace,
            file,
            None,
            partial.clone(),
        );
        let published = wire.until(|message| message["method"] == PUBLISH).await;
        let item = &published["params"]["diagnostics"][0];
        let message = item["message"].as_str().unwrap();
        assert!(message.ends_with("[partial analysis]"), "{message}");
        let marked = supports_data.then_some(&json!(true));
        assert_eq!(item.pointer("/data/partial"), marked);
    }
}

/// REQ-9907: a working set that changes under a connection, as another
/// editor's reload changes it, refuses a report computed for a closed file
/// before the change, and a prune clears what the client holds for it.
#[tokio::test]
async fn a_closed_file_outside_the_working_set_is_pruned() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [inside, outside, cleared, open] = [
        "/w/In.java",
        "/w/Out.java",
        "/w/Cleared.java",
        "/w/Open.java",
    ]
    .map(|path| workspace.name(path));
    for file in [inside, outside, cleared] {
        publish(&mut delivery, &client, &workspace, file, None, report(1));
    }
    let path = workspace.vfs.file_path(cleared).to_owned();
    delivery.close_document(&client, cleared, uri("/w/Cleared.java"), true, false, &path);
    workspace.open(open, 1);
    publish(&mut delivery, &client, &workspace, open, Some(1), report(1));
    publishes(&client, &mut wire).await;

    workspace.restrict(&[inside]);
    publish(&mut delivery, &client, &workspace, outside, None, report(2));
    assert_eq!(publishes(&client, &mut wire).await, [], "a late report");
    prune_excluded(&mut delivery, &client, &workspace.open, &workspace.view());
    // The close already cleared one, and an open document keeps its own.
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri("/w/Out.java").0, None, 0)]
    );
    let mut retained: Vec<_> = delivery.retained_paths().collect();
    retained.sort();
    assert_eq!(
        retained,
        [PathBuf::from("/w/In.java"), PathBuf::from("/w/Open.java")]
    );

    // Nothing of the pruned file is left that could suppress its report.
    workspace.sets.clear();
    publish(&mut delivery, &client, &workspace, outside, None, report(1));
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri("/w/Out.java").0, None, 1)]
    );
}

/// REQ-8804: each tick rechecks at most 16 closed files, in file order,
/// until each has had one turn.
#[tokio::test]
async fn closed_files_are_rechecked_in_bounded_ticks() {
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let (client, _wire) = Wire::capture();
    let files: Vec<_> = (0..35)
        .map(|n| workspace.name(&format!("/w/A{n}.java")))
        .collect();
    for &file in files.iter().rev() {
        publish(&mut delivery, &client, &workspace, file, None, report(1));
    }
    delivery.queue_closed(&workspace.open);
    let mut seen = Vec::new();
    for size in [16, 16, 3, 0] {
        let targets = delivery.closed_targets(&workspace.open, &workspace.view());
        assert_eq!(targets.len(), size);
        seen.extend(targets.into_iter().map(|target| target.file));
    }
    assert_eq!(seen, files);
}

/// SPC-0262: a recheck names each closed file as the client does, at no
/// version, with every view it has by then. A file opened since it was
/// queued, cleared, or left out of the working set isn't rechecked.
#[tokio::test]
async fn a_recheck_targets_only_files_still_closed_and_reported() {
    let (client, _wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [kept, opened, clean, outside, unheld] = [
        "/w/A.java",
        "/w/B.java",
        "/w/C.java",
        "/w/D.java",
        "/w/E.java",
    ]
    .map(|path| workspace.name(path));
    let spelled = Uri("file:///w/%41.java".to_owned());
    let computed = ComputedReport {
        file: kept,
        uri: spelled.clone(),
        version: None,
        report: report(1),
    };
    publish_computed(
        &mut delivery,
        &client,
        &workspace.open,
        &workspace.view(),
        vec![computed],
    );
    for file in [opened, clean, outside] {
        publish(&mut delivery, &client, &workspace, file, None, report(1));
    }
    publish(&mut delivery, &client, &workspace, unheld, None, report(0));
    delivery.queue_closed(&workspace.open);

    let view = workspace.vfs.add_view(kept);
    workspace.open(opened, 1);
    publish(&mut delivery, &client, &workspace, clean, None, report(0));
    workspace.restrict(&[kept, opened, clean, unheld]);
    let targets = delivery.closed_targets(&workspace.open, &workspace.view());
    assert_eq!(targets.len(), 1);
    let target = &targets[0];
    assert_eq!(target.file, kept);
    assert_eq!(target.views, [kept, view]);
    assert_eq!(target.uri, spelled);
    assert_eq!(target.version, None);
    assert_eq!(target.demand, Demand::PriorReport);

    // The next open batch replaces what is left in the queue.
    workspace.sets.clear();
    workspace.open(kept, 1);
    workspace.close(opened);
    delivery.queue_closed(&workspace.open);
    let files: Vec<_> = delivery
        .closed_targets(&workspace.open, &workspace.view())
        .into_iter()
        .map(|target| target.file)
        .collect();
    assert_eq!(files, [opened, outside]);
}

/// REQ-9997: a build file's diagnostics go out without a version, once
/// while they don't change, and are cleared when it has none left or no
/// longer is a build file. A build file that never had any is silent.
#[tokio::test]
async fn a_build_file_is_published_when_its_report_changes() {
    let (client, mut wire) = versioned();
    let workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [pom, gradle] = ["/w/pom.xml", "/w/build.gradle"].map(PathBuf::from);
    let (pom_uri, gradle_uri) = (uri("/w/pom.xml").0, uri("/w/build.gradle").0);
    let mut publish = |counts: &[(&PathBuf, usize)]| {
        let reports = counts
            .iter()
            .map(|&(path, count)| (path.clone(), report(count)))
            .collect();
        publish_descriptors(&mut delivery, &client, &workspace.open, &[], reports);
    };
    publish(&[(&pom, 0), (&gradle, 1)]);
    publish(&[(&pom, 1), (&gradle, 1)]);
    publish(&[(&pom, 0)]);
    publish(&[(&pom, 0)]);
    assert_eq!(
        publishes(&client, &mut wire).await,
        [
            (gradle_uri.clone(), None, 1),
            (pom_uri.clone(), None, 1),
            (gradle_uri, None, 0),
            (pom_uri, None, 0),
        ]
    );
}

/// SPC-0262: the client holds one list per file, so while a build file is
/// open or reported on as a source, its own list holds what goes on it. It
/// is published apart again afterwards, though that didn't change.
#[tokio::test]
async fn a_build_file_with_a_source_report_is_published_apart_afterwards() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [opened, reported] = ["/w/a/build.gradle.kts", "/w/b/build.gradle.kts"].map(PathBuf::from);
    let both = || {
        [&opened, &reported]
            .map(|path| (path.clone(), report(1)))
            .into()
    };
    let uris = [&opened, &reported].map(|path| vlie_lsp_protocol::uri::from_path(path).0);
    publish_descriptors(&mut delivery, &client, &workspace.open, &[], both());
    assert_eq!(publishes(&client, &mut wire).await.len(), 2);

    let file = workspace.name("/w/a/build.gradle.kts");
    workspace.open(file, 1);
    let documents = std::slice::from_ref(&reported);
    publish_descriptors(&mut delivery, &client, &workspace.open, documents, vec![]);
    // The source lists replaced both, so nothing is cleared behind them.
    assert_eq!(publishes(&client, &mut wire).await, []);

    workspace.close(file);
    publish_descriptors(&mut delivery, &client, &workspace.open, &[], both());
    assert_eq!(
        publishes(&client, &mut wire).await,
        uris.map(|uri| (uri, None, 1))
    );
}

/// A batch over `targets`, run on the calling thread.
fn batch(delivery: &Delivery, targets: Vec<Target>) -> Batch {
    Batch::new(
        delivery,
        targets,
        Jobs::Serial,
        None,
        UriMapper::default(),
        ModuleWorkingSets::default(),
    )
}

/// The target of `file` at `version`.
fn target(workspace: &Workspace, file: FileId, version: Option<i32>) -> Target {
    Target {
        file,
        views: workspace.vfs.ids_of(file),
        uri: vlie_lsp_protocol::uri::from_path(workspace.vfs.file_path(file)),
        version,
        demand: if version.is_some() {
            Demand::Open
        } else {
            Demand::PriorReport
        },
    }
}

/// The file, version and diagnostic codes of each report `compute` gives
/// for `targets`, with whether it read the build files.
type ComputedReports = Vec<(FileId, Option<i32>, Vec<&'static str>)>;

fn computed(workspace: &Workspace, targets: Vec<Target>) -> (ComputedReports, bool) {
    let batch = batch(&Delivery::default(), targets);
    let mut snapshots = Snapshots::new(workspace.db.clone(), &Lease::default());
    let (reports, descriptors) = compute(&mut snapshots, &batch).unwrap();
    let reports = reports
        .into_iter()
        .map(|computed| {
            let codes = computed.report.sources.iter().map(|d| d.code()).collect();
            (computed.file, computed.version, codes)
        })
        .collect();
    (reports, descriptors.is_some())
}

/// Each target's report carries the version it was planned at. A closed
/// file the database lost gets an empty report, which clears what the
/// editor shows, and a document the database doesn't hold yet gets none.
#[test]
fn a_computation_reports_each_target_it_can() {
    let mut workspace = Workspace::new();
    let java = workspace.add("/w/A.java", "class A { int n = true; }");
    let kotlin = workspace.add("/w/b.kt", "val n: Int = true");
    let clean = workspace.add("/w/C.java", "class C {}");
    let [deleted, unread] = ["/w/Deleted.java", "/w/Unread.java"].map(|path| workspace.name(path));
    let targets = [
        (java, Some(7)),
        (unread, Some(1)),
        (kotlin, Some(2)),
        (deleted, None),
        (clean, None),
    ]
    .map(|(file, version)| target(&workspace, file, version));
    let (reports, build_files) = computed(&workspace, targets.into());
    let [java_codes, kotlin_codes] = [0, 1].map(|index| reports[index].2.clone());
    assert_eq!(java_codes.len(), 1, "{java_codes:?}");
    assert_eq!(kotlin_codes.len(), 1, "{kotlin_codes:?}");
    assert_eq!(
        reports,
        [
            (java, Some(7), java_codes),
            (kotlin, Some(2), kotlin_codes),
            (deleted, None, vec![]),
            (clean, None, vec![]),
        ]
    );
    assert!(build_files);
}

/// SPC-0262: below `FullSemantic` a push reports syntax alone, and leaves
/// the build files as the client holds them, because an index that isn't
/// complete would clear them.
#[test]
fn a_computation_at_an_early_level_leaves_build_files_alone() {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::OpenFilesParsed);
    let mut workspace = Workspace::over(db);
    let typed = workspace.add("/w/A.java", "class A { int n = true; }");
    let broken = workspace.add("/w/B.java", "class B { int n = ; }");
    let targets = [typed, broken].map(|file| target(&workspace, file, Some(1)));
    let (reports, build_files) = computed(&workspace, targets.into());
    assert_eq!(reports[0].2, [""; 0], "a type error before the index");
    assert_eq!(reports[1].2.len(), 1);
    assert!(!build_files);
}

/// SPC-0262: what goes on a build file that is a target itself is part of
/// that target's report, and isn't left to be published apart.
#[test]
fn a_targeted_build_file_holds_its_descriptor_report() {
    let mut workspace = Workspace::new();
    let path = "/w/build.gradle.kts";
    let file = workspace.add(path, "val n = 1\n");
    let mut delivery = Delivery::default();
    delivery.stale = Arc::new(["/w/pom.xml", path].map(PathBuf::from).into());
    let batch = batch(&delivery, vec![target(&workspace, file, Some(1))]);
    let mut snapshots = Snapshots::new(workspace.db.clone(), &Lease::default());
    let (reports, descriptors) = compute(&mut snapshots, &batch).unwrap();
    let kinds: Vec<_> = reports[0].report.sources.iter().map(|d| d.kind).collect();
    assert!(
        kinds.contains(&DiagnosticKind::ProjectModelStale),
        "{kinds:?}"
    );
    let left: Vec<_> = descriptors
        .unwrap()
        .into_reports()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(left, [PathBuf::from("/w/pom.xml")]);
}

/// A computation whose snapshots gave out reports nothing, not an empty
/// set that would clear the editor.
#[test]
fn a_superseded_computation_reports_nothing() {
    let mut workspace = Workspace::new();
    let file = workspace.add("/w/A.java", "class A {}");
    let cancel = CancelHandle::untracked();
    cancel.cancel_work();
    let lease = Lease::new(Some(cancel), None);
    let mut snapshots = Snapshots::new(workspace.db.clone(), &lease);
    let batch = batch(
        &Delivery::default(),
        vec![target(&workspace, file, Some(1))],
    );
    assert!(compute(&mut snapshots, &batch).is_none());
}
