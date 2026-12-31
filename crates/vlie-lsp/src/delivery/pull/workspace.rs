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
use vlie_common::FileId;
use vlie_salsa::{Db, VlieDatabase};
use vlie_service::diagnostics::{CachedReport, Demand, DiagnosticCache, DiagnosticScope};

use crate::bridge::Client;
use crate::diagnostics::FileReport;
use crate::executor::on_snapshot_resuming;
use crate::partial::PartialSender;
use crate::server::ServerState;
use crate::uri;

use crate::delivery::{Analyzed, Batch, PARTIAL_CHUNK, Target, log_internal_errors};

/// The workspace report for one file, or `None` when the file has no
/// diagnostics and the client holds no earlier result for it.
pub(super) fn workspace_item(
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
    let batch = Batch::new(state, ordered);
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
            let drain_ordered = |db: &VlieDatabase,
                                 next_emit: &mut usize,
                                 cached_slots: &mut [Option<Vec<CachedReport>>],
                                 ready_uncached: &mut BTreeMap<usize, FileReport>,
                                 descriptors: &mut Option<crate::diagnostics::Descriptors>,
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
struct Pulled<'a> {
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
    fn new(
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
    fn emit(&mut self, uri: Uri, version: Option<i32>, report: FileReport) {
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
    fn finish(mut self) -> Result<Vec<WorkspaceDocumentDiagnosticReport>, ResponseError> {
        self.flush();
        self.failed.map_or(Ok(self.items), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::CapabilityFilter;
    use crate::delivery::report;
    use crate::router::Router;

    #[tokio::test]
    async fn review_sync_workspace_pull_advances_past_a_missing_source() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
        use salsa::Setter as _;
        use serde_json::{Value, json};
        use vlie_vfs::FileLanguage;

        enum MissingSource {}
        impl Request for MissingSource {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/missingSource");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        let root = tempfile::tempdir().unwrap();
        let java = root.path().join("Broken.java");
        let kotlin = root.path().join("Broken.kt");
        std::fs::write(&java, "class Broken { int f() { return 1 } }").unwrap();
        std::fs::write(&kotlin, "class Broken { fun f( }").unwrap();
        let missing = root.path().join("Missing.java");
        let missing_uri = uri::from_path(&missing);
        let mut wire = crate::guard::tests::Wire::serve(move |router| {
            router.request::<MissingSource, _>(move |state, _| {
                let file = state
                    .workspace
                    .vfs
                    .intern_file(&missing, FileLanguage::Java);
                state.internal_change();
                state.before_db_mutation(crate::guard::Update::Disk);
                let workspace = state.workspace.db.workspace().unwrap();
                let mut files = workspace.files(&state.workspace.db).to_vec();
                files.insert(0, file);
                workspace
                    .set_files(&mut state.workspace.db)
                    .to(files.into());
                std::future::ready(Ok(Value::Null))
            });
        });
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": uri::from_path(root.path()),
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "trace": "messages"
        }))
        .await;
        wire.wait_for_usage_collection().await;
        wire.send_request(1, "test/missingSource", Value::Null)
            .await;
        assert!(wire.response(1).await.get("result").is_some());
        wire.send_request(
            2,
            "workspace/diagnostic",
            json!({
                "previousResultIds": [{"uri": missing_uri, "value": "previous"}]
            }),
        )
        .await;
        let response = wire.response(2).await;
        let items = response["result"]["items"]
            .as_array()
            .expect("full workspace result");
        assert_eq!(items[0]["uri"], json!(missing_uri));
        assert_eq!(items[0]["items"], json!([]));
        for path in [&java, &kotlin] {
            let uri = json!(uri::from_path(path));
            assert!(
                items.iter().any(|item| {
                    item["uri"] == uri && item["items"].as_array().is_some_and(|d| !d.is_empty())
                }),
                "missing later diagnostics for {path:?}: {response}"
            );
        }
    }

    /// REQ-9856: a clean file with no earlier result is left out, a file the
    /// client holds a result for is always reported.
    #[test]
    fn a_workspace_pull_reports_what_the_client_needs() {
        let uri = Uri::from("file:///A.java");
        assert!(workspace_item(uri.clone(), None, report(0), None).is_none());
        assert!(workspace_item(uri.clone(), None, report(0), Some(&"old".to_owned())).is_some());
        let held = report(2).result_id;
        assert!(matches!(
            workspace_item(uri, None, report(2), Some(&held)),
            Some(WorkspaceDocumentDiagnosticReport::WorkspaceUnchangedDocumentDiagnosticReport(_))
        ));
    }

    /// REQ-9827: a pull with a partial result token streams its reports in
    /// full chunks and the remainder at the end, and answers with none; one
    /// without a token answers with every report.
    #[test]
    fn a_pull_streams_full_chunks_and_answers_the_rest() {
        use std::sync::Arc;

        let filter = Arc::new(CapabilityFilter::new());
        let (_server, socket) =
            async_lsp::MainLoop::new_server(|_| Router::new((), filter.clone()));
        let client = Client::new(socket, filter);
        let previous = FxHashMap::default();
        let uri = |i: usize| Uri(format!("file:///F{i}.java"));

        let mut pulled = Pulled::new(&client, None, &previous);
        for i in 0..=PARTIAL_CHUNK {
            pulled.emit(uri(i), None, report(1));
        }
        assert_eq!(pulled.finish().unwrap().len(), PARTIAL_CHUNK + 1);

        let token = gen_lsp_types::ProgressToken::Int(1);
        let _guard = client
            .partials()
            .register(
                token.clone(),
                "workspace/diagnostic",
                async_lsp::RequestId::Number(1),
            )
            .unwrap();
        let stream = client.partial_sender(token).unwrap();
        let mut pulled = Pulled::new(&client, Some(&stream), &previous);
        for i in 0..=PARTIAL_CHUNK {
            pulled.emit(uri(i), None, report(1));
        }
        // The first chunk went out, and the last file waits for the next.
        assert_eq!(pulled.items.len(), 1);
        assert!(
            pulled.finish().unwrap().is_empty(),
            "the last chunk streamed"
        );
    }
}
