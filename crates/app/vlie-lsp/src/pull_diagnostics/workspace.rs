// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Ordered workspace diagnostic reports and partial-result delivery.

use std::collections::BTreeMap;

use async_lsp::ResponseError;
use gen_lsp_types::{
    FullDocumentDiagnosticReport, UnchangedDocumentDiagnosticReport, Uri,
    WorkspaceDiagnosticParams, WorkspaceDiagnosticReport, WorkspaceDiagnosticReportPartialResult,
    WorkspaceDiagnosticRequest, WorkspaceDocumentDiagnosticReport,
    WorkspaceFullDocumentDiagnosticReport, WorkspaceUnchangedDocumentDiagnosticReport,
};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis::DriverEvent;
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::{CachedReport, Demand, DiagnosticCache, DiagnosticScope};
use vlie_salsa::{Db, VlieDatabase};

use crate::bridge::Client;
use crate::diagnostics::FileReport;
use crate::executor::on_snapshot_resuming;
use crate::partial::PartialSender;
use crate::server::ServerState;
use crate::uri;

use crate::delivery::batch;
use vlie_lsp_delivery::{Analyzed, PARTIAL_CHUNK, Target, log_internal_errors};

/// The workspace report for one file, or `None` when the file has no
/// diagnostics and the client holds no earlier result for it.
pub fn workspace_item(
    uri: Uri,
    version: Option<i32>,
    report: FileReport,
    previous: Option<&String>,
) -> Option<WorkspaceDocumentDiagnosticReport> {
    if previous == Some(&report.result_id) {
        return Some(
            WorkspaceDocumentDiagnosticReport::WorkspaceUnchangedDocumentDiagnosticReport(
                WorkspaceUnchangedDocumentDiagnosticReport {
                    uri,
                    version,
                    unchanged_document_diagnostic_report: UnchangedDocumentDiagnosticReport {
                        result_id: report.result_id,
                    },
                },
            ),
        );
    }
    if report.items.is_empty() && previous.is_none() {
        return None;
    }
    Some(
        WorkspaceDocumentDiagnosticReport::WorkspaceFullDocumentDiagnosticReport(
            WorkspaceFullDocumentDiagnosticReport {
                uri,
                version,
                full_document_diagnostic_report: FullDocumentDiagnosticReport {
                    result_id: Some(report.result_id),
                    items: report.items,
                },
            },
        ),
    )
}

pub(super) fn workspace_pull(
    state: &mut ServerState,
    params: WorkspaceDiagnosticParams,
) -> impl Future<Output = Result<WorkspaceDiagnosticReport, ResponseError>> + Send + 'static + use<>
{
    let previous: FxHashMap<String, String> = params
        .previous_result_ids
        .into_iter()
        .map(|id| (id.uri.0, id.value))
        .collect();
    let versions: FxHashMap<FileId, i32> = state
        .open
        .values()
        .map(|doc| (doc.file, doc.version))
        .collect();
    // A view reports with its file, so only the files themselves are listed.
    let mapper = state.uri_mapper();
    let listed: Vec<FileId> = state
        .workspace
        .db
        .workspace()
        .into_iter()
        .flat_map(|workspace| workspace.files(&state.workspace.db).iter().copied())
        .filter(|&file| state.workspace.vfs.file_of(file) == file)
        .collect();
    // The request names every workspace file of the working set.
    let scope = DiagnosticScope::new()
        .with_open(versions.keys().copied())
        .with_requested(
            listed
                .iter()
                .copied()
                .filter(|&file| state.file_in_working_set(file)),
        );
    let mut ordered: Vec<Target> = listed
        .into_iter()
        .filter_map(|file| {
            let demand = scope.demand(file)?;
            Some(Target {
                file,
                views: state.workspace.vfs.ids_of(file),
                uri: mapper.uri(file, state.workspace.vfs.file_path(file)),
                version: versions.get(&file).copied(),
                demand,
            })
        })
        .collect();
    let active = state.delivery.last_active;
    // Deliver open files first (active document first, then other open files
    // in workspace order) and closed files in workspace order (SPC-0262).
    ordered.sort_by_key(|target| match target.demand {
        Demand::Open if Some(target.file) == active => 0u8,
        Demand::Open => 1u8,
        _ => 2u8,
    });
    let batch = batch(state, ordered);
    let cache = state.workspace.diagnostics.clone();
    let generation = cache.lock().generation();
    let stream = params
        .partial_result_params
        .partial_result_token
        .and_then(|token| state.client.partial_sender(token));
    let client = state.client.clone();
    let answered = on_snapshot_resuming::<WorkspaceDiagnosticRequest, _, _>(
        state,
        Ok(WorkspaceDiagnosticReport { items: Vec::new() }),
        move |snapshots| {
            use salsa::Database as _;

            let first = batch.admitted(snapshots)?;
            let level = first.availability();
            let mut pulled = Pulled::new(&client, stream.as_ref(), &previous);
            let mut descriptors = None;
            let ordered = &batch.targets;

            // Partition ordered targets into cached slots and uncached targets
            // without holding the cache mutex across any Salsa query.
            let available: Vec<bool> = ordered
                .iter()
                .map(|target| {
                    target
                        .views
                        .iter()
                        .any(|&id| first.lookup_file(id).is_some())
                })
                .collect();
            let mut cached_slots: Vec<Option<Vec<CachedReport>>> = vec![None; ordered.len()];
            let mut uncached: Vec<Target> = Vec::new();
            let mut uncached_order: Vec<usize> = Vec::new();
            {
                let guard = cache.lock();
                let usable =
                    guard.generation() == generation && guard.availability() == Some(level);
                for (idx, target) in ordered.iter().enumerate() {
                    if !available[idx] {
                        // A target without a source input has no driver event.
                        // Complete its slot so later reports can still be emitted.
                        cached_slots[idx] = Some(Vec::new());
                    } else if usable
                        && let Some(entries) = target
                            .views
                            .iter()
                            .map(|&id| guard.get(id, level).cloned())
                            .collect::<Option<Vec<_>>>()
                    {
                        cached_slots[idx] = Some(entries);
                    } else {
                        uncached_order.push(idx);
                        uncached.push(target.clone());
                    }
                }
            }

            let render_batch = batch.with_targets(Vec::new());
            let mut next_emit = 0usize;
            let mut ready_uncached: BTreeMap<usize, FileReport> = BTreeMap::new();
            let drain_ordered =
                |db: &VlieDatabase,
                 next_emit: &mut usize,
                 cached_slots: &mut [Option<Vec<CachedReport>>],
                 ready_uncached: &mut BTreeMap<usize, FileReport>,
                 descriptors: &mut Option<vlie_lsp_delivery::descriptors::Descriptors>,
                 pulled: &mut Pulled<'_>| {
                    while *next_emit < ordered.len() {
                        let idx = *next_emit;
                        if let Some(entries) = cached_slots[idx].take() {
                            db.unwind_if_revision_cancelled();
                            let target = &ordered[idx];
                            let unit_reports: Vec<vlie_analysis::UnitReport> = target
                                .views
                                .iter()
                                .zip(entries)
                                .filter_map(|(&id, entry)| {
                                    Some(entry.to_unit_report(db.lookup_file(id)?))
                                })
                                .collect();
                            let mut report = render_batch.render(db, &unit_reports);
                            descriptors
                                .get_or_insert_with(|| render_batch.descriptors(db))
                                .merge_into_file(db, target.file, &target.uri, &mut report);
                            pulled.emit(target.uri.clone(), target.version, report);
                            *next_emit += 1;
                        } else if let Some(report) = ready_uncached.remove(&idx) {
                            let target = &ordered[idx];
                            pulled.emit(target.uri.clone(), target.version, report);
                            *next_emit += 1;
                        } else {
                            break;
                        }
                    }
                };

            drain_ordered(
                &first,
                &mut next_emit,
                &mut cached_slots,
                &mut ready_uncached,
                &mut descriptors,
                &mut pulled,
            );

            let db = if uncached.is_empty() {
                first.unwind_if_revision_cancelled();
                first
            } else {
                let uncached_batch = render_batch.with_targets(uncached);
                // Priority lists whole files. The driver delivers in schedule
                // order, so only one physical file's views need buffering at a
                // time.
                let mut views = Vec::new();
                let mut complete = true;
                let Analyzed { db, .. } =
                    uncached_batch.diagnostics_from(first, snapshots, |db, plan, event| {
                        let index = match event {
                            DriverEvent::Finished(index, report) => {
                                let (file_id, prepared) =
                                    DiagnosticCache::prepare_report(db, report);
                                cache.lock().insert_prepared_if_generation(
                                    generation, file_id, prepared, level,
                                );
                                views.push(report.clone());
                                index
                            }
                            // A file one of whose views the change cancelled gets
                            // no report: the pull ends with `-32802`.
                            DriverEvent::Cancelled(index) => {
                                complete = false;
                                index
                            }
                            // The pull is server-cancellable, so the executor
                            // grants it no second round (`Reruns::NEVER`) and the
                            // batch never requeues.
                            DriverEvent::Requeued { .. } => return,
                        };
                        let owner = plan.owner(index);
                        if index + 1 == plan.ranges[owner].end {
                            if complete {
                                let target = &uncached_batch.targets[owner];
                                let mut report = uncached_batch.render(db, &views);
                                descriptors
                                    .get_or_insert_with(|| uncached_batch.descriptors(db))
                                    .merge_into_file(db, target.file, &target.uri, &mut report);
                                ready_uncached.insert(uncached_order[owner], report);
                                drain_ordered(
                                    db,
                                    &mut next_emit,
                                    &mut cached_slots,
                                    &mut ready_uncached,
                                    &mut descriptors,
                                    &mut pulled,
                                );
                            }
                            views.clear();
                            complete = true;
                        }
                    })?;
                db
            };

            drain_ordered(
                &db,
                &mut next_emit,
                &mut cached_slots,
                &mut ready_uncached,
                &mut descriptors,
                &mut pulled,
            );

            let descriptors = descriptors.unwrap_or_else(|| render_batch.descriptors(&db));
            for (path, report) in descriptors.into_reports() {
                pulled.emit(uri::from_path(&path), None, report);
            }
            pulled.clear_unreported();
            Some(
                pulled
                    .finish()
                    .map(|items| WorkspaceDiagnosticReport { items }),
            )
        },
    );
    async move { answered.await? }
}

/// The items of a workspace pull as its batch delivers them: streamed in
/// chunks of [`PARTIAL_CHUNK`] when the request carries a partial result
/// token, and answered at the end otherwise (REQ-9827).
pub struct Pulled<'a> {
    client: &'a Client,
    stream: Option<&'a PartialSender>,
    failed: Option<ResponseError>,
    /// The result each file had when the client sent the pull.
    previous: &'a FxHashMap<String, String>,
    /// The files of `previous` reported so far.
    reported: FxHashSet<String>,
    items: Vec<WorkspaceDocumentDiagnosticReport>,
}

impl<'a> Pulled<'a> {
    /// Number of items still waiting in the actual partial chunk buffer.
    #[cfg(feature = "test-utils")]
    pub fn pending_len(&self) -> usize {
        self.items.len()
    }

    /// Begin a workspace pull with the client's previous result IDs.
    pub fn new(
        client: &'a Client,
        stream: Option<&'a PartialSender>,
        previous: &'a FxHashMap<String, String>,
    ) -> Self {
        Self {
            client,
            stream,
            failed: None,
            previous,
            reported: FxHashSet::default(),
            items: Vec::new(),
        }
    }

    /// Take `uri`'s `report`, at `version` when the client has it open.
    pub fn emit(&mut self, uri: Uri, version: Option<i32>, report: FileReport) {
        if self.failed.is_some() {
            return;
        }
        if self.previous.contains_key(&uri.0) {
            self.reported.insert(uri.0.clone());
        }
        let held = self.previous.get(&uri.0);
        if held != Some(&report.result_id) {
            log_internal_errors(self.client, &uri, &report);
        }
        if let Some(item) = workspace_item(uri, version, report, held) {
            self.items.push(item);
            if self.items.len() == PARTIAL_CHUNK {
                self.flush();
            }
        }
    }

    /// Report as empty each file the client holds diagnostics for that has
    /// none to report anymore, such as a build file whose model was synced.
    fn clear_unreported(&mut self) {
        let empty = FileReport::empty().result_id;
        let gone: Vec<String> = self
            .previous
            .iter()
            .filter(|(uri, held)| **held != empty && !self.reported.contains(*uri))
            .map(|(uri, _)| uri.clone())
            .collect();
        for uri in gone {
            self.emit(Uri::from(uri.as_str()), None, FileReport::empty());
        }
    }

    /// Stream the items held, when the request carries a token.
    fn flush(&mut self) {
        if let Some(stream) = self.stream
            && !self.items.is_empty()
        {
            let items = std::mem::take(&mut self.items);
            if let Err(error) = stream.send(&WorkspaceDiagnosticReportPartialResult { items }) {
                self.failed = Some(error);
            }
        }
    }

    /// The items the pull answers with: none past the last chunk when it
    /// streams, and every item otherwise.
    pub fn finish(mut self) -> Result<Vec<WorkspaceDocumentDiagnosticReport>, ResponseError> {
        self.flush();
        self.failed.map_or(Ok(self.items), Err)
    }
}
