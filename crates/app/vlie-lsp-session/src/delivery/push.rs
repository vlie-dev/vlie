// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Push delivery runs one open batch followed by finite closed-file ticks.
//! Each runs as a resuming job, which goes on across an internal change,
//! such as new usage counts, on the newer revision; an edit drops it,
//! because the edit's own debounced publish does its work again.

use std::collections::VecDeque;
use std::path::PathBuf;

use gen_lsp_types::{PublishDiagnosticsNotification, PublishDiagnosticsParams, Uri};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::DiagnosticScope;

use crate::diagnostics::{Descriptors, FileReport};
use crate::executor::{Snapshots, on_each_job, on_job, spawn_resuming_job};
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
use vlie_lsp_scheduling::revisions::Reruns;

use super::{Analyzed, Batch, Mode, Target, log_internal_errors};

/// Limit the work between turns of the main loop, even for large prior sets.
const CLOSED_BATCH: usize = 16;

#[derive(Clone)]
pub(super) enum Publish {
    All,
    Opened(FileId),
    WillSave(FileId),
    Selected(std::sync::Arc<rustc_hash::FxHashSet<FileId>>),
}

struct Computed {
    generation: u64,
    reports: Vec<ComputedReport>,
    /// Build-descriptor reports when the snapshot reached `FullSemantic`;
    /// `None` at earlier startup levels so live descriptor publications are
    /// not cleared on an incomplete index (`REQ-9907`).
    descriptors: Option<Vec<(PathBuf, FileReport)>>,
    /// The files whose lists are published as documents, not as build files.
    documents: Vec<PathBuf>,
    scope: Publish,
}

struct Closed {
    generation: u64,
    reports: Vec<ComputedReport>,
}

struct ComputedReport {
    file: FileId,
    uri: Uri,
    version: Option<i32>,
    report: FileReport,
}

pub(super) fn publish(state: &mut ServerState, scope: Publish) {
    let admitted = DiagnosticScope::new().with_open(state.open.values().map(|doc| doc.file));
    let mut targets: Vec<_> = state
        .open
        .iter()
        .filter(|(_, doc)| match &scope {
            Publish::All => true,
            Publish::Opened(file) | Publish::WillSave(file) => doc.file == *file,
            Publish::Selected(files) => files.contains(&doc.file),
        })
        .filter_map(|(path, doc)| {
            Some(Target {
                file: doc.file,
                views: state.workspace.vfs.ids_of(doc.file),
                uri: uri::from_path(path),
                version: Some(doc.version),
                demand: admitted.demand(doc.file)?,
            })
        })
        .collect();
    let active = state.delivery.last_active;
    targets.sort_unstable_by_key(|t| (Some(t.file) != active, t.file));
    let batch = Batch::new(state, targets);
    let generation = state.delivery.generation;
    // An open build file's list is its document's, which holds what goes on
    // it, and so is the list of a closed one that is still rechecked.
    let documents: Vec<PathBuf> = state
        .open
        .keys()
        .cloned()
        .chain(
            state
                .delivery
                .prior_diagnostics
                .values()
                .filter_map(uri::to_path),
        )
        .collect();
    spawn_resuming_job(state, "publish", Reruns::AFTER_INTERNAL, move |snapshots| {
        let (reports, mut descriptors) = compute(snapshots, &batch)?;
        if let Some(descriptors) = &mut descriptors {
            for path in &documents {
                descriptors.take(path);
            }
        }
        Some(Computed {
            generation,
            reports,
            descriptors: descriptors.map(|d| d.into_reports().collect()),
            documents: documents.clone(),
            scope: scope.clone(),
        })
    });
}

/// The reports of every target of `batch`, rendered on the snapshot of the
/// round that finished clean, with what goes on the build files that aren't
/// targets (only once `FullSemantic` is reached); `None` when the run's
/// snapshots gave out first.
fn compute(
    snapshots: &mut Snapshots,
    batch: &Batch,
) -> Option<(Vec<ComputedReport>, Option<Descriptors>)> {
    let Analyzed { db, plan, reports } = batch.diagnostics(snapshots, |_, _, _| {})?;
    let mut descriptors = (db.availability() >= vlie_salsa::AvailabilityLevel::FullSemantic)
        .then(|| batch.descriptors(&db));
    let computed = batch
        .targets
        .iter()
        .zip(plan.ranges)
        .filter_map(|(target, range)| {
            // A missing closed file clears the report the editor still holds.
            if range.is_empty() && target.version.is_some() {
                return None;
            }
            let mut report = batch.render(&db, &reports[range]);
            if let Some(descriptors) = &mut descriptors {
                descriptors.merge_into_file(&db, target.file, &target.uri, &mut report);
            }
            Some(ComputedReport {
                file: target.file,
                uri: target.uri.clone(),
                version: target.version,
                report,
            })
        })
        .collect();
    Some((computed, descriptors))
}

pub(super) fn register(router: &mut Router<ServerState>) {
    // willSave and didSave cover disjoint sets, so both results matter.
    on_each_job::<Computed>(router, |state, computed| {
        if computed.generation != state.delivery.generation || state.delivery.mode != Mode::Push {
            return;
        }
        publish_computed(state, computed.reports);
        if let Some(descriptors) = computed.descriptors {
            publish_descriptors(state, &computed.documents, descriptors);
        }
        if !matches!(computed.scope, Publish::WillSave(_)) {
            prune_excluded(state);
            let open: FxHashSet<_> = state.open.values().map(|doc| doc.file).collect();
            state.delivery.closed = state
                .delivery
                .prior_diagnostics
                .keys()
                .copied()
                .filter(|file| !open.contains(file))
                .collect();
            tick(state);
        }
    });
    on_job::<Closed>(router, |state, closed| {
        if closed.generation == state.delivery.generation && state.delivery.mode == Mode::Push {
            publish_computed(state, closed.reports);
            tick(state);
        }
    });
}

/// Stop rechecking the closed files outside the working set, which another
/// editor's reload can change, and clear what the client holds for them
/// (REQ-9907).
fn prune_excluded(state: &mut ServerState) {
    let open: FxHashSet<_> = state.open.values().map(|doc| doc.file).collect();
    let excluded: Vec<FileId> = state
        .delivery
        .prior_diagnostics
        .keys()
        .copied()
        .filter(|file| !open.contains(file) && !state.file_in_working_set(*file))
        .collect();
    let empty = FileReport::empty().result_id;
    for file in excluded {
        let published = state.delivery.published.remove(&file);
        if let Some(uri) = state.delivery.prior_diagnostics.remove(&file)
            && published.as_ref() != Some(&empty)
        {
            super::clear(&state.client, uri);
        }
    }
}

fn take_batch(queue: &mut VecDeque<FileId>) -> impl Iterator<Item = FileId> + '_ {
    queue.drain(..queue.len().min(CLOSED_BATCH))
}

pub fn tick(state: &mut ServerState) {
    // A closed file is rechecked only while it holds a report (REQ-8804).
    let admitted = DiagnosticScope::new()
        .with_open(state.open.values().map(|doc| doc.file))
        .with_reported(
            state
                .delivery
                .prior_diagnostics
                .keys()
                .copied()
                .filter(|&file| state.file_in_working_set(file)),
        );
    let targets: Vec<_> = take_batch(&mut state.delivery.closed)
        .filter_map(|file| {
            let uri = state.delivery.prior_diagnostics.get(&file)?.clone();
            Some(Target {
                file,
                views: state.workspace.vfs.ids_of(file),
                uri,
                version: None,
                demand: admitted.demand(file)?,
            })
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let generation = state.delivery.generation;
    let batch = Batch::new(state, targets);
    spawn_resuming_job(
        state,
        "publish-closed",
        Reruns::AFTER_INTERNAL,
        move |snapshots| {
            let (reports, _) = compute(snapshots, &batch)?;
            Some(Closed {
                generation,
                reports,
            })
        },
    );
}

fn publish_computed(state: &mut ServerState, reports: Vec<ComputedReport>) {
    let mut versions = FxHashMap::default();
    for doc in state.open.values() {
        versions.entry(doc.file).or_insert(doc.version);
    }
    for computed in reports {
        let current = versions.get(&computed.file).copied();
        if current != computed.version
            // A closed file's job can predate a change of the working set.
            || current.is_none() && !state.file_in_working_set(computed.file)
        {
            continue;
        }
        let empty = computed.report.items.is_empty();
        if empty {
            let had_prior = state
                .delivery
                .prior_diagnostics
                .remove(&computed.file)
                .is_some();
            if current.is_none() && !had_prior {
                state.delivery.published.remove(&computed.file);
                continue;
            }
        }
        if state.delivery.published.get(&computed.file) == Some(&computed.report.result_id) {
            if empty && current.is_none() {
                state.delivery.published.remove(&computed.file);
            }
            continue;
        }
        log_internal_errors(&state.client, &computed.uri, &computed.report);
        let sent =
            state
                .client
                .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                    uri: computed.uri.clone(),
                    version: computed.version,
                    diagnostics: computed.report.items,
                });
        if sent.is_ok() {
            if !empty {
                state
                    .delivery
                    .prior_diagnostics
                    .insert(computed.file, computed.uri);
            }
            if empty && current.is_none() {
                state.delivery.published.remove(&computed.file);
            } else {
                state
                    .delivery
                    .published
                    .insert(computed.file, computed.report.result_id);
            }
        }
    }
}

fn publish_descriptors(
    state: &mut ServerState,
    documents: &[PathBuf],
    descriptors: Vec<(PathBuf, FileReport)>,
) {
    // What a document's list replaced is published again once it has none.
    for path in documents.iter().chain(state.open.keys()) {
        state.delivery.published_descriptors.remove(path);
    }
    // A file that no longer is a build file with something on it is cleared.
    let paths: FxHashSet<_> = descriptors.iter().map(|(path, _)| path).collect();
    let gone: Vec<PathBuf> = state
        .delivery
        .published_descriptors
        .keys()
        .filter(|held| !paths.contains(*held))
        .cloned()
        .collect();
    for path in gone {
        state.delivery.published_descriptors.remove(&path);
        super::clear(&state.client, uri::from_path(&path));
    }
    for (path, report) in descriptors {
        let last = state.delivery.published_descriptors.get(&path);
        // An empty report goes out only to clear one the client holds.
        if last == Some(&report.result_id) || (last.is_none() && report.items.is_empty()) {
            continue;
        }
        let sent =
            state
                .client
                .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                    uri: uri::from_path(&path),
                    version: None,
                    diagnostics: report.items,
                });
        if sent.is_ok() {
            state
                .delivery
                .published_descriptors
                .insert(path, report.result_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn partial_diagnostic_delivery_marks_published_items() {
        use std::time::Duration;
        use vlie_analysis::UnitReport;
        use vlie_diagnostics::{Diagnostic, DiagnosticKind};
        use vlie_salsa::TestDb;

        let (db, unit) = TestDb::single_java("class A {}");
        let uri = Uri::from("file:///A.java");
        let report = crate::diagnostics::file_diagnostics_from_reports(
            db.db(),
            &[UnitReport {
                unit,
                diagnostics: [Diagnostic::new(
                    DiagnosticKind::JInternalError,
                    rowan::TextRange::up_to(5.into()),
                )]
                .into(),
                partial: true,
                capped: false,
                elapsed: Duration::ZERO,
            }],
            crate::diagnostics::Rendering::default(),
            &crate::server::UriMapper::default(),
        );
        for supports_data in [false, true] {
            let (client, mut wire) = crate::guard::test_wire::Wire::capture();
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
        let mut state = ServerState::for_test();
        let file = FileId::new(1);
        let uri = Uri::from("file:///User.java");
        state.open.insert(
            "/User.java".into(),
            crate::server::OpenDocument { file, version: 3 },
        );
        state.delivery.prior_diagnostics.insert(file, uri.clone());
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
                state.delivery.prior_diagnostics.contains_key(&file),
                version != Some(3)
            );
        }
    }

    #[tokio::test]
    async fn a_cleared_closed_report_is_forgotten() {
        let (client, mut wire) = crate::guard::test_wire::Wire::capture();
        let mut state = ServerState::new(client);
        let path = std::path::Path::new("/w/User.java");
        let file = state
            .workspace
            .vfs
            .intern_file(path, vlie_vfs::FileLanguage::Java);
        let uri = uri::from_path(path);
        state.delivery.prior_diagnostics.insert(file, uri.clone());
        state.delivery.published.insert(file, "held".into());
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
        assert!(state.delivery.prior_diagnostics.is_empty());
        assert!(state.delivery.published.is_empty());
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
        let mut state = ServerState::for_test();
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
        state.delivery.prior_diagnostics.insert(file, uri.clone());
        state.delivery.published.insert(file, "held".to_owned());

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
        assert_eq!(state.delivery.published[&file], "held");
        prune_excluded(&mut state);
        assert!(state.delivery.prior_diagnostics.is_empty());
        assert!(state.delivery.published.is_empty());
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
}
