// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot report computation and delivery to the client.

use crate::descriptors::Descriptors;
use crate::{Analyzed, Batch, Delivery, WorkingSetView, log_internal_errors};
use gen_lsp_types::{PublishDiagnosticsNotification, PublishDiagnosticsParams, Uri};
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::PathBuf;
use vlie_core::FileId;
use vlie_lsp_execution::Snapshots;
use vlie_lsp_protocol::{bridge::Client, diagnostics::FileReport, uri, uri_mapper::OpenDocument};

/// How many closed files one tick rechecks.
const CLOSED_BATCH: usize = 16;

/// A report produced on a snapshot, tagged with the originating document.
pub struct ComputedReport {
    /// The physical file.
    pub file: FileId,
    /// The client's URI for the file.
    pub uri: Uri,
    /// The version the report is for, or `None` for a closed file.
    pub version: Option<i32>,
    /// The file's diagnostics.
    pub report: FileReport,
}

/// The reports of every target of `batch`, rendered on the snapshot of the
/// round that finished clean, with what goes on the build files that aren't
/// targets (only once `FullSemantic` is reached); `None` when the run's
/// snapshots gave out first.
pub fn compute(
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

/// Stop rechecking the closed files outside the working set, which another
/// editor's reload can change, and clear what the client holds for them
/// (REQ-9907).
pub fn prune_excluded(
    delivery: &mut Delivery,
    client: &Client,
    open_documents: &FxHashMap<PathBuf, OpenDocument>,
    working_set: &WorkingSetView<'_>,
) {
    let open: FxHashSet<_> = open_documents.values().map(|doc| doc.file).collect();
    let excluded: Vec<FileId> = delivery
        .prior_diagnostics
        .keys()
        .copied()
        .filter(|file| !open.contains(file) && !working_set.contains(*file))
        .collect();
    let empty = FileReport::empty().result_id;
    for file in excluded {
        let published = delivery.published.remove(&file);
        if let Some(uri) = delivery.prior_diagnostics.remove(&file)
            && published.as_ref() != Some(&empty)
        {
            super::clear(client, uri);
        }
    }
}

/// Deliver reports still current for the live editor state.
pub fn publish_computed(
    delivery: &mut Delivery,
    client: &Client,
    open: &FxHashMap<PathBuf, OpenDocument>,
    working_set: &WorkingSetView<'_>,
    reports: Vec<ComputedReport>,
) {
    let mut versions = FxHashMap::default();
    for doc in open.values() {
        versions.entry(doc.file).or_insert(doc.version);
    }
    for computed in reports {
        let current = versions.get(&computed.file).copied();
        if current != computed.version
            // A closed file's job can predate a change of the working set.
            || current.is_none() && !working_set.contains(computed.file)
        {
            continue;
        }
        let empty = computed.report.items.is_empty();
        if empty {
            let had_prior = delivery.prior_diagnostics.remove(&computed.file).is_some();
            if current.is_none() && !had_prior {
                delivery.published.remove(&computed.file);
                continue;
            }
        }
        if delivery.published.get(&computed.file) == Some(&computed.report.result_id) {
            if empty && current.is_none() {
                delivery.published.remove(&computed.file);
            }
            continue;
        }
        log_internal_errors(client, &computed.uri, &computed.report);
        let sent = client.notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
            uri: computed.uri.clone(),
            version: computed.version,
            diagnostics: computed.report.items,
        });
        if sent.is_ok() {
            if !empty {
                delivery
                    .prior_diagnostics
                    .insert(computed.file, computed.uri);
            }
            if empty && current.is_none() {
                delivery.published.remove(&computed.file);
            } else {
                delivery
                    .published
                    .insert(computed.file, computed.report.result_id);
            }
        }
    }
}

/// Publish what goes on each build file, unless one of `documents`, the
/// files the batch reported on, or an open document is that file and holds
/// it in its own list, and clear a build file that no longer has any.
pub fn publish_descriptors(
    delivery: &mut Delivery,
    client: &Client,
    open: &FxHashMap<PathBuf, OpenDocument>,
    documents: &[PathBuf],
    descriptors: Vec<(PathBuf, FileReport)>,
) {
    // What a document's list replaced is published again once it has none.
    for path in documents.iter().chain(open.keys()) {
        delivery.published_descriptors.remove(path);
    }
    // A file that no longer is a build file with something on it is cleared.
    let paths: FxHashSet<_> = descriptors.iter().map(|(path, _)| path).collect();
    let gone: Vec<PathBuf> = delivery
        .published_descriptors
        .keys()
        .filter(|held| !paths.contains(*held))
        .cloned()
        .collect();
    for path in gone {
        delivery.published_descriptors.remove(&path);
        super::clear(client, uri::from_path(&path));
    }
    for (path, report) in descriptors {
        let last = delivery.published_descriptors.get(&path);
        // An empty report goes out only to clear one the client holds.
        if last == Some(&report.result_id) || (last.is_none() && report.items.is_empty()) {
            continue;
        }
        let sent = client.notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
            uri: uri::from_path(&path),
            version: None,
            diagnostics: report.items,
        });
        if sent.is_ok() {
            delivery
                .published_descriptors
                .insert(path, report.result_id);
        }
    }
}

impl Delivery {
    /// Replace the recheck queue after an open batch publishes.
    pub fn queue_closed(&mut self, open: &FxHashMap<PathBuf, OpenDocument>) {
        let open: FxHashSet<_> = open.values().map(|doc| doc.file).collect();
        self.closed = self
            .prior_diagnostics
            .keys()
            .copied()
            .filter(|file| !open.contains(file))
            .collect();
    }

    /// Admit the next bounded closed-file targets against current membership.
    pub fn closed_targets(
        &mut self,
        open: &FxHashMap<PathBuf, OpenDocument>,
        working_set: &WorkingSetView<'_>,
    ) -> Vec<crate::Target> {
        let open: FxHashSet<_> = open.values().map(|doc| doc.file).collect();
        let admitted = vlie_ide_diagnostic_reports::DiagnosticScope::new().with_reported(
            self.prior_diagnostics
                .keys()
                .copied()
                .filter(|file| !open.contains(file) && working_set.contains(*file)),
        );
        self.closed
            .drain(..self.closed.len().min(CLOSED_BATCH))
            .filter_map(|file| {
                Some(crate::Target {
                    file,
                    views: working_set.vfs.ids_of(file),
                    uri: self.prior_diagnostics.get(&file)?.clone(),
                    version: None,
                    demand: admitted.demand(file)?,
                })
            })
            .collect()
    }
}
