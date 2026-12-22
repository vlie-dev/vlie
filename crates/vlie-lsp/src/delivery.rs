// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pull diagnostics for clients that declare them and push for the rest (SPC-0262).
//!
//! Both modes use the analysis driver. Push debounces edits by 200 ms
//! (REQ-8803), computes on a snapshot off the main loop, and hands the
//! reports back as a loopback event, so the main loop alone checks each
//! report's document version (REQ-1302) and publishes only what changed
//! (REQ-8805). Pull answers each request from a snapshot, with a `resultId`
//! and `unchanged` when the client already has the result (REQ-9855,
//! REQ-9856).

mod push;

use std::collections::{BTreeMap, VecDeque};
use std::ops::{ControlFlow, Range};
use std::time::Duration;

use async_lsp::ResponseError;
use gen_lsp_types::{
    DocumentDiagnosticParams, DocumentDiagnosticReport, DocumentDiagnosticRequest,
    FullDocumentDiagnosticReport, ProgressNotification, ProgressParams,
    PublishDiagnosticsNotification, PublishDiagnosticsParams, RelatedFullDocumentDiagnosticReport,
    RelatedUnchangedDocumentDiagnosticReport, UnchangedDocumentDiagnosticReport, Uri,
    WorkspaceDiagnosticParams, WorkspaceDiagnosticReport, WorkspaceDiagnosticReportPartialResult,
    WorkspaceDiagnosticRequest, WorkspaceDocumentDiagnosticReport,
    WorkspaceFullDocumentDiagnosticReport, WorkspaceUnchangedDocumentDiagnosticReport,
};
use rustc_hash::{FxHashMap, FxHashSet};
use tokio::sync::oneshot;
use vlie_analysis::{Jobs, Schedule, UnitReport};
use vlie_common::FileId;
use vlie_salsa::{Db, DiagnosticsConfig, SourceFile, VlieDatabase};

use crate::bridge::Client;
use crate::capabilities::CapabilityFilter;
use crate::diagnostics::{
    FileReport, Rendering, compilation_reports, file_diagnostics, file_diagnostics_from_reports,
    resume_cancellation,
};
use crate::executor::on_snapshot;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

use self::push::{Publish, publish};

/// How long the server waits after the last edit before it pushes.
const DEBOUNCE: Duration = Duration::from_millis(200);

/// Files per partial result of a streamed workspace pull.
const PARTIAL_CHUNK: usize = 64;

/// How the client takes diagnostics.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The server publishes them.
    #[default]
    Push,
    /// The client pulls them, and never receives a publish (REQ-9858).
    Pull,
}

/// The delivery state the server keeps.
#[derive(Default)]
pub struct Delivery {
    mode: Mode,
    pub(crate) rendering: Rendering,
    pub(crate) config: Option<DiagnosticsConfig>,
    generation: u64,
    /// Configuration changes invalidate push jobs without cancelling an
    /// edit's outstanding usage collection debounce.
    debounce: u64,
    last_active: Option<FileId>,
    /// Retain the published URI across close so a deletion can clear it.
    prior_diagnostics: BTreeMap<FileId, Uri>,
    closed: VecDeque<FileId>,
    /// The result each file was last published with, in push mode.
    published: FxHashMap<FileId, String>,
    /// The result each build descriptor was last published with, in push
    /// mode (ADR-0545): no client opens one, so it has no file id or version.
    published_descriptors: FxHashMap<std::path::PathBuf, String>,
    /// The declaration hash of each open document the other open
    /// documents were last published against, in push mode: its hash when
    /// it opened, then at each full publication or save.
    saved_declarations: FxHashMap<FileId, vlie_service::DeclarationHash>,
}

/// The push debounce for `generation` elapsed.
struct DebounceElapsed(u64);

struct Target {
    file: FileId,
    views: Vec<FileId>,
    uri: Uri,
    version: Option<i32>,
}

/// Main-loop inputs captured for one snapshot job.
struct Batch {
    targets: Vec<Target>,
    active: Option<FileId>,
    jobs: Jobs,
    config: Option<DiagnosticsConfig>,
    rendering: Rendering,
}

/// Each target owns one contiguous range of units, in physical-view order.
struct Plan {
    units: Vec<SourceFile>,
    ranges: Vec<Range<usize>>,
    schedule: Schedule,
}

fn analysis_jobs(state: &ServerState) -> Jobs {
    vlie_analysis::resolve_jobs(
        None,
        state.project_config.as_ref().and_then(|c| c.analysis.jobs),
    )
    .0
}

impl Batch {
    fn new(state: &ServerState, targets: Vec<Target>) -> Self {
        Self {
            targets,
            active: state.delivery.last_active,
            jobs: analysis_jobs(state),
            config: state.delivery.config,
            rendering: state.delivery.rendering,
        }
    }

    fn plan(&self, db: &VlieDatabase) -> Plan {
        let mut units = Vec::new();
        let mut ranges = Vec::with_capacity(self.targets.len());
        let mut priority = Vec::new();
        let mut active = Vec::new();
        for target in &self.targets {
            let start = units.len();
            units.extend(target.views.iter().filter_map(|&id| db.lookup_file(id)));
            let range = start..units.len();
            if target.version.is_some() {
                if Some(target.file) == self.active {
                    active.extend_from_slice(&units[range.clone()]);
                } else {
                    priority.extend_from_slice(&units[range.clone()]);
                }
            }
            ranges.push(range);
        }
        active.extend(priority);
        Plan {
            units,
            ranges,
            schedule: Schedule::PriorityFirst(active),
        }
    }

    fn render(&self, db: &VlieDatabase, reports: &[UnitReport]) -> FileReport {
        let views: Vec<_> = reports
            .iter()
            .map(|r| (r.unit, r.diagnostics.as_ref()))
            .collect();
        file_diagnostics_from_reports(db, &views, self.config, self.rendering)
    }
}

impl Delivery {
    /// The mode and rendering the client's capabilities ask for.
    pub fn configure(&mut self, filter: &CapabilityFilter, encoding: crate::position::Encoding) {
        let negotiated = filter.negotiated();
        let pull = negotiated.pull_diagnostics;
        self.mode = if pull { Mode::Pull } else { Mode::Push };
        self.rendering = Rendering {
            encoding,
            markup: if pull {
                negotiated.pull_markup
            } else {
                negotiated.publish_markup
            },
        };
    }

    /// Use `config` for every code's severity from now on.
    pub fn set_config(&mut self, config: Option<DiagnosticsConfig>) {
        self.config = config;
    }

    /// The mode in force.
    pub fn mode(&self) -> Mode {
        self.mode
    }
}

/// A document opened: compute its diagnostics at once, bypassing the edit
/// debounce (REQ-8797), and record its declarations for later refresh checks.
/// An open that `mutated` the database cancels every in-flight publish job
/// without a rerun, so push publishes every open document again, and requests
/// [`Cause::FilesChanged`](crate::refresh::Cause::FilesChanged) so pull
/// clients and cross-file features refresh dependent open documents
/// (REQ-9927). An open that leaves the database unchanged publishes the opened
/// document before rechecking closed files with prior diagnostics.
pub fn document_opened(state: &mut ServerState, file: FileId, mutated: bool) {
    state.delivery.last_active = Some(file);
    if state.delivery.mode == Mode::Push
        && let Some(hash) = declaration_hash(state, file)
    {
        state.delivery.saved_declarations.insert(file, hash);
    }
    match state.delivery.mode {
        Mode::Push if mutated => publish(state, Publish::All),
        Mode::Push => publish(state, Publish::Opened(file)),
        // Warming the memo is all a pull client can use before it asks
        // (REQ-9858).
        Mode::Pull => warm(state, file),
    }
    if mutated {
        crate::refresh::request(state, crate::refresh::Cause::FilesChanged);
    }
    crate::refresh::document_changed(state, file);
}

/// A document changed: the debounce starts again, for push to publish and
/// for a usage collection the change cancelled to run again once edits
/// pause (REQ-3988), and an edit that changes declarations, which can
/// change other files, asks a pull client to pull again through the
/// refresh dispatcher (REQ-9857).
pub fn document_changed(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    state.usages.edited();
    schedule(state);
    crate::refresh::document_changed(state, file);
}

/// `willSave` computes the saved document at once (REQ-9832).
pub fn will_save(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    match state.delivery.mode {
        Mode::Push => publish(state, Publish::WillSave(file)),
        // Warming the memo is all a pull client can use before it asks.
        Mode::Pull => warm(state, file),
    }
}

/// `didSave` recomputes the other open documents that depend on the saved
/// one, without the debounce (REQ-9830): in push mode, the open documents
/// whose compilation sees the saved file's, and only when the save changed
/// the saved file's declarations since the others were last published
/// against them, because an edit inside a body changes no other file's
/// diagnostics.
pub fn did_save(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    if state.delivery.mode == Mode::Push {
        let republished = republished_on_save(state, file);
        if !republished.is_empty() {
            publish(state, Publish::Selected(std::sync::Arc::new(republished)));
        }
    }
    crate::refresh::document_changed(state, file);
}

/// The other open documents a save of `file` republishes, as [`did_save`]
/// decides them, recording `file`'s declaration hash as the one they are
/// published against: none when the hash is the one recorded last.
fn republished_on_save(state: &mut ServerState, file: FileId) -> FxHashSet<FileId> {
    let Some(hash) = declaration_hash(state, file) else {
        return FxHashSet::default();
    };
    if state.delivery.saved_declarations.insert(file, hash) == Some(hash) {
        return FxHashSet::default();
    }
    let mut republished = dependents(state, file);
    republished.remove(&file);
    republished
}

/// The declaration hash of the open document `file`, or `None` when the
/// database doesn't hold it.
fn declaration_hash(state: &ServerState, file: FileId) -> Option<vlie_service::DeclarationHash> {
    let source = state.db.lookup_file(file)?;
    Some(vlie_service::file_declaration_hash(&state.db, source))
}

/// The open documents whose diagnostics can read `file`'s declarations: a
/// document any of whose compilation views is one of `file`'s views'
/// compilations, or depends on one, and every document when either side
/// has no compilation, because an unknown compilation sees the whole
/// workspace.
fn dependents(state: &ServerState, file: FileId) -> FxHashSet<FileId> {
    let saved = state.vfs.ids_of(file);
    state
        .open
        .values()
        .map(|doc| doc.file)
        .filter(|&other| {
            state.vfs.ids_of(other).iter().any(|&from| {
                saved
                    .iter()
                    .any(|&declaring| vlie_def::compilation_sees(&state.db, from, declaring))
            })
        })
        .collect()
}

/// The `.vlie.toml` configuration changed, which can change any file's
/// diagnostics: push republishes the open documents, and the dispatcher
/// asks a pull client to pull again, with the refreshes of a configuration
/// change (REQ-9857, REQ-9950).
pub fn configuration_changed(state: &mut ServerState) {
    if state.delivery.mode == Mode::Push {
        state.delivery.generation += 1;
        publish(state, Publish::All);
    }
    crate::refresh::request(state, crate::refresh::Cause::ConfigurationChanged);
}

/// A file the client doesn't show was created, deleted or changed on disk,
/// which can change any open document's diagnostics: push publishes the
/// open documents once the debounce collects the burst of changes, and the
/// dispatcher sends the refreshes of a file change.
pub fn files_changed(state: &mut ServerState) {
    if state.delivery.mode == Mode::Push {
        schedule(state);
    }
    crate::refresh::request(state, crate::refresh::Cause::FilesChanged);
}

/// The open documents got new file ids in a fresh file table, `renumbered`
/// pairing each old id with its new one: each keeps its last publish under
/// the new id, so a close still clears it, and every other file's is
/// dropped with the old table.
pub(crate) fn renumber(state: &mut ServerState, renumbered: &[(FileId, FileId)]) {
    let delivery = &mut state.delivery;
    delivery.generation += 1;
    delivery.closed.clear();
    let mut published = std::mem::take(&mut delivery.published);
    let mut prior = std::mem::take(&mut delivery.prior_diagnostics);
    let active = delivery.last_active.take();
    let mut saved = std::mem::take(&mut delivery.saved_declarations);
    for &(old, new) in renumbered {
        if let Some(hash) = saved.remove(&old) {
            delivery.saved_declarations.insert(new, hash);
        }
        if active == Some(old) {
            delivery.last_active = Some(new);
        }
        if let Some(result) = published.remove(&old) {
            delivery.published.insert(new, result);
        }
        if let Some(uri) = prior.remove(&old) {
            delivery.prior_diagnostics.insert(new, uri);
        }
    }
    let empty = FileReport::empty().result_id;
    for (file, uri) in prior {
        if published.get(&file) != Some(&empty) {
            clear(&state.client, uri);
        }
    }
}

/// A closed document's diagnostics are cleared (REQ-8799).
pub fn document_closed(state: &mut ServerState, file: FileId, uri: Uri) {
    crate::refresh::document_closed(state, file);
    let delivery = &mut state.delivery;
    delivery.saved_declarations.remove(&file);
    if delivery.last_active == Some(file) {
        delivery.last_active = None;
    }
    if delivery.mode == Mode::Push {
        clear(&state.client, uri);
        if delivery.prior_diagnostics.contains_key(&file) {
            delivery
                .published
                .insert(file, FileReport::empty().result_id);
        } else {
            delivery.published.remove(&file);
        }
    }
}

fn clear(client: &Client, uri: Uri) {
    let _ = client.notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
        uri,
        version: None,
        diagnostics: Vec::new(),
    });
}

fn schedule(state: &mut ServerState) {
    state.delivery.generation += 1;
    let generation = state.delivery.generation;
    state.delivery.debounce = generation;
    let client = state.client.clone();
    tokio::spawn(async move {
        tokio::time::sleep(DEBOUNCE).await;
        let _ = client.emit(DebounceElapsed(generation));
    });
}

/// Log the internal-error diagnostics of a report the client is about to
/// get, a failure the analysis recovered from (REQ-9822).
fn log_internal_errors(client: &Client, uri: &Uri, report: &FileReport) {
    for line in internal_error_lines(uri, report) {
        crate::window::log_error(client, line);
    }
}

/// Match the codes in the outgoing report even when it carries no source
/// diagnostics. Only a recovered failure warrants a window log message.
fn internal_error_lines(uri: &Uri, report: &FileReport) -> impl Iterator<Item = String> {
    use vlie_common::DiagnosticKind;

    let codes = [
        DiagnosticKind::JInternalError.code(),
        DiagnosticKind::KInternalError.code(),
    ];
    report.items.iter().filter_map(move |item| {
        let gen_lsp_types::Code::String(code) = item.code.as_ref()? else {
            return None;
        };
        if !codes.contains(&code.as_str()) {
            return None;
        }
        let message = match &item.message {
            gen_lsp_types::Message::String(text) => text,
            gen_lsp_types::Message::MarkupContent(markup) => &markup.value,
        };
        Some(format!("{}: {message}", uri.0))
    })
}

/// Compute `file`'s diagnostics off the main loop so the pull that follows
/// reads them from the database; the result itself is dropped.
fn warm(state: &mut ServerState, file: FileId) {
    let config = state.delivery.config;
    let rendering = state.delivery.rendering;
    let views = state.vfs.ids_of(file);
    // The pull that follows an edit computes the file itself.
    let reruns = crate::executor::Reruns::AFTER_INTERNAL;
    crate::executor::spawn_job(state, "warm", reruns, move |snapshot| {
        if let Some(sources) = sources(snapshot, &views) {
            file_diagnostics(snapshot, &sources, config, rendering);
        }
        Warmed
    });
}

/// A warmed file, whose diagnostics the database now holds.
struct Warmed;

/// The source files of a file's views, the file first, or `None` when the
/// database doesn't hold the file.
fn sources(db: &vlie_salsa::VlieDatabase, views: &[FileId]) -> Option<Vec<vlie_salsa::SourceFile>> {
    let sources: Vec<_> = views.iter().filter_map(|&id| db.lookup_file(id)).collect();
    (!sources.is_empty()).then_some(sources)
}

fn document_report(state: &ServerState, params: DocumentDiagnosticParams) -> PullDocument {
    let file = uri::to_path(&params.text_document.uri).and_then(|path| state.vfs.lookup(&path));
    PullDocument {
        views: file.map(|file| state.vfs.ids_of(file)).unwrap_or_default(),
        uri: params.text_document.uri,
        previous: params.previous_result_id,
    }
}

struct PullDocument {
    /// The document's file and its views, empty when the server has none.
    views: Vec<FileId>,
    uri: Uri,
    previous: Option<String>,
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

/// The workspace report for one file, or `None` when the file has no
/// diagnostics and the client holds no earlier result for it.
fn workspace_item(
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

/// Register the delivery handlers and events.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<DocumentDiagnosticRequest, _>(|state, params| {
            let pull = document_report(state, params);
            let config = state.delivery.config;
            let rendering = state.delivery.rendering;
            let client = state.client.clone();
            let views = pull.views;
            let path = uri::to_path(&pull.uri);
            let computed = on_snapshot::<DocumentDiagnosticRequest, _, _>(state, None, move |db| {
                let Some(sources) = sources(db, &views) else {
                    // A build descriptor reports its module's compilation
                    // (REQ-9997).
                    let path = path.as_ref()?;
                    return compilation_reports(db, config, rendering)
                        .into_iter()
                        .find(|(descriptor, _)| descriptor == path)
                        .map(|(_, report)| report);
                };
                Some(file_diagnostics(db, &sources, config, rendering))
            });
            async move {
                let previous = pull.previous;
                let uri = pull.uri;
                let report = computed.await?;
                if let Some(report) = &report
                    && previous.as_deref() != Some(report.result_id.as_str())
                {
                    log_internal_errors(&client, &uri, report);
                }
                Ok(into_document_report(report, previous.as_deref()))
            }
        })
        .request::<WorkspaceDiagnosticRequest, _>(workspace_pull)
        .event::<PartialResultsSent>(|_, PartialResultsSent(sent)| {
            // The request that waits may have been cancelled.
            let _ = sent.send(());
            ControlFlow::Continue(())
        })
        .event::<DebounceElapsed>(|state, DebounceElapsed(generation)| {
            if generation == state.delivery.debounce {
                if generation == state.delivery.generation && state.delivery.mode == Mode::Push {
                    publish(state, Publish::All);
                }
                crate::usages::edits_paused(state);
            }
            ControlFlow::Continue(())
        });
    push::register(router);
}

fn workspace_pull(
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
    let targets = state
        .db
        .workspace()
        .into_iter()
        .flat_map(|workspace| workspace.files(&state.db).iter().copied())
        .filter(|&file| state.vfs.file_of(file) == file)
        .map(|file| Target {
            file,
            views: state.vfs.ids_of(file),
            uri: mapper.uri(file, state.vfs.file_path(file)),
            version: versions.get(&file).copied(),
        })
        .collect();
    let batch = Batch::new(state, targets);
    let token = params.partial_result_params.partial_result_token;
    let client = state.client.clone();
    let (waiting, streams) = (client.clone(), token.is_some());
    let answered = on_snapshot::<WorkspaceDiagnosticRequest, _, _>(
        state,
        WorkspaceDiagnosticReport { items: Vec::new() },
        move |db| {
            let mut items = Vec::new();
            let mut emit = |uri: Uri, version, report: FileReport| {
                let held = previous.get(&uri.0);
                if held != Some(&report.result_id) {
                    log_internal_errors(&client, &uri, &report);
                }
                if let Some(item) = workspace_item(uri, version, report, held) {
                    items.push(item);
                    if let Some(token) = &token
                        && items.len() == PARTIAL_CHUNK
                    {
                        stream(&client, token, std::mem::take(&mut items));
                    }
                }
            };
            let plan = batch.plan(db);
            // Priority lists whole files. The driver delivers in schedule order,
            // so only one physical file's views need buffering at a time.
            let mut views = Vec::new();
            vlie_analysis::diagnostics_for_streaming_at(
                db,
                &plan.units,
                &plan.schedule,
                batch.jobs,
                db.availability(),
                |index, report| {
                    views.push(report.clone());
                    let owner = plan.ranges.partition_point(|range| range.end <= index);
                    if index + 1 == plan.ranges[owner].end {
                        let target = &batch.targets[owner];
                        emit(target.uri.clone(), target.version, batch.render(db, &views));
                        views.clear();
                    }
                },
            )
            .unwrap_or_else(|_| resume_cancellation(db));
            for (path, report) in compilation_reports(db, batch.config, batch.rendering) {
                emit(uri::from_path(&path), None, report);
            }
            if let Some(token) = &token
                && !items.is_empty()
            {
                stream(&client, token, std::mem::take(&mut items));
            }
            WorkspaceDiagnosticReport { items }
        },
    );
    after_partial_results(waiting, streams, answered)
}

/// The main loop reached every message queued before this event.
struct PartialResultsSent(oneshot::Sender<()>);

/// Answer a request that `streams` partial results to `client` once the
/// notifications that carry them are on their way (REQ-9827).
///
/// The main loop writes a response that is ready before the notifications
/// already queued, and a client drops what arrives for a token after its
/// request was answered. The event takes the notifications' queue, so the main
/// loop reaches it after them.
pub(crate) async fn after_partial_results<T>(
    client: Client,
    streams: bool,
    answered: impl Future<Output = T>,
) -> T {
    let answer = answered.await;
    if streams {
        let (sent, all_sent) = oneshot::channel();
        if client.emit(PartialResultsSent(sent)).is_ok() {
            // An error means the main loop has stopped, and nothing more is
            // written.
            let _ = all_sent.await;
        }
    }
    answer
}

/// Report `items` through `$/progress` under `token`, in chunks, as a
/// request that carries a partial result token takes its results
/// (REQ-9827); the request then returns an empty final result.
pub(crate) fn stream_partial<T: serde::Serialize>(
    client: &Client,
    token: &gen_lsp_types::ProgressToken,
    items: &[T],
) {
    for chunk in items.chunks(PARTIAL_CHUNK) {
        let value = serde_json::to_value(chunk).unwrap_or_default();
        let _ = client.notify::<ProgressNotification>(ProgressParams {
            token: token.clone(),
            value,
        });
    }
}

fn stream(
    client: &Client,
    token: &gen_lsp_types::ProgressToken,
    items: Vec<WorkspaceDocumentDiagnosticReport>,
) {
    let value =
        serde_json::to_value(WorkspaceDiagnosticReportPartialResult { items }).unwrap_or_default();
    let _ = client.notify::<ProgressNotification>(ProgressParams {
        token: token.clone(),
        value,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(n: usize) -> FileReport {
        let items = vec![gen_lsp_types::Diagnostic::default(); n];
        let result_id = crate::diagnostics::result_id(&items);
        FileReport {
            items,
            sources: Vec::new(),
            result_id,
        }
    }

    #[tokio::test]
    async fn internal_errors_for_both_languages_reach_the_client_log() {
        use std::sync::Arc;
        use tokio::io::{AsyncBufReadExt, BufReader};
        use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

        let filter = Arc::new(CapabilityFilter::new());
        let (server, socket) = async_lsp::MainLoop::new_server(|_| Router::new((), filter.clone()));
        let client = Client::new(socket, filter);
        let mut errors = report(2);
        for (item, code) in errors.items.iter_mut().zip(["J90001", "K90001"]) {
            item.code = Some(gen_lsp_types::Code::String(code.into()));
            item.message = gen_lsp_types::Message::String(format!("failure {code}"));
        }
        log_internal_errors(&client, &Uri::from("file:///input"), &errors);
        // A final notification marks the end even when no error was logged.
        crate::window::log_error(&client, "done");
        let (pipe, peer) = tokio::io::duplex(4096);
        let (read, write) = tokio::io::split(pipe);
        let mut reader = BufReader::new(peer);
        let read_messages = async {
            for code in ["J90001", "K90001"] {
                let mut header = String::new();
                reader.read_line(&mut header).await.unwrap();
                let size = header
                    .trim()
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                header.clear();
                reader.read_line(&mut header).await.unwrap();
                let mut body = vec![0; size];
                tokio::io::AsyncReadExt::read_exact(&mut reader, &mut body)
                    .await
                    .unwrap();
                let message: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(message["method"], "window/logMessage");
                assert_eq!(
                    message["params"]["message"],
                    format!("file:///input: failure {code}")
                );
            }
        };
        tokio::select! {
            result = server.run_buffered(read.compat(), write.compat_write()) => panic!("{result:?}"),
            () = read_messages => {}
        }
    }

    fn open(state: &mut ServerState, path: &str, text: &str) -> FileId {
        state.did_open(gen_lsp_types::DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: uri::from_path(std::path::Path::new(path)),
                language_id: gen_lsp_types::LanguageKind::Java,
                version: 1,
                text: text.to_owned(),
            },
        });
        state
            .open_document(std::path::Path::new(path))
            .unwrap()
            .file
    }

    fn edit(state: &mut ServerState, path: &str, text: &str) {
        state.did_change(gen_lsp_types::DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: gen_lsp_types::TextDocumentIdentifier {
                    uri: uri::from_path(std::path::Path::new(path)),
                },
                version: 2,
            },
            content_changes: vec![gen_lsp_types::TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                gen_lsp_types::TextDocumentContentChangeWholeDocument {
                    text: text.to_owned(),
                },
            )],
        });
    }

    /// REQ-9830: a save that changes only a body republishes no other open
    /// document, and one that changes a declaration republishes every
    /// document that can read it.
    #[tokio::test]
    async fn a_save_republishes_others_only_when_declarations_change() {
        let mut state = ServerState::for_test();
        let a = open(
            &mut state,
            "/w/A.java",
            "class A { int f() { return 1; } }\n",
        );
        let b = open(
            &mut state,
            "/w/B.java",
            "class B { int g() { return new A().f(); } }\n",
        );
        edit(
            &mut state,
            "/w/A.java",
            "class A { int f() { return 2; } }\n",
        );
        assert!(republished_on_save(&mut state, a).is_empty());
        edit(
            &mut state,
            "/w/A.java",
            "class A { long f() { return 2; } }\n",
        );
        assert_eq!(
            republished_on_save(&mut state, a),
            FxHashSet::from_iter([b])
        );
        // The others were published against that save's declarations.
        assert!(republished_on_save(&mut state, a).is_empty());

        edit(&mut state, "/w/A.java", "class A {}");
        let current = declaration_hash(&state, a).unwrap();
        state.delivery.saved_declarations.insert(a, current);
        edit(
            &mut state,
            "/w/A.java",
            "class A { long f() { return 2; } }\n",
        );
        assert_eq!(
            republished_on_save(&mut state, a),
            FxHashSet::from_iter([b])
        );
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

    /// A reload's new file ids keep the open documents' last publishes, so a
    /// close still clears them, and drop every other file's.
    #[test]
    fn a_renumbered_document_keeps_its_last_publish() {
        let mut state = ServerState::for_test();
        let (open, other, new) = (FileId::new(3), FileId::new(4), FileId::new(0));
        state.delivery.published.insert(open, "open".to_owned());
        state.delivery.published.insert(other, "other".to_owned());
        state.delivery.last_active = Some(open);
        state
            .delivery
            .prior_diagnostics
            .insert(open, Uri::from("file:///A.java"));
        state.delivery.closed.push_back(other);
        renumber(&mut state, &[(open, new)]);
        assert_eq!(state.delivery.last_active, Some(new));
        assert!(state.delivery.prior_diagnostics.contains_key(&new));
        assert!(state.delivery.closed.is_empty());
        assert_eq!(
            state.delivery.published,
            FxHashMap::from_iter([(new, "open".to_owned())])
        );
    }

    /// REQ-9822: an internal error, `J90001` or `K90001`, is logged, and no
    /// other diagnostic is.
    #[test]
    fn internal_errors_are_logged() {
        let mut report = report(4);
        for (item, code) in report.items.iter_mut().zip(["J90001", "J90002", "K90001"]) {
            item.code = Some(gen_lsp_types::Code::String(code.into()));
            item.message = gen_lsp_types::Message::String(format!("failure {code}"));
        }
        let uri = Uri::from("file:///A.kt");
        let lines: Vec<_> = internal_error_lines(&uri, &report).collect();
        assert_eq!(
            lines,
            [
                "file:///A.kt: failure J90001",
                "file:///A.kt: failure K90001"
            ]
        );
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

    async fn wait_for_snapshots(state: &ServerState) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.db.outstanding_snapshots() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("background job snapshots settled");
    }

    /// REQ-8797, REQ-9858: `didOpen` computes diagnostics immediately without
    /// arming the 200 ms edit debounce in both push and pull modes, whereas
    /// `didChange` schedules the debounce.
    #[tokio::test]
    async fn did_open_bypasses_debounce_in_push_and_pull_modes() {
        use parking_lot::Mutex;
        use std::path::Path;
        use std::sync::Arc;

        use gen_lsp_types::{
            DidChangeTextDocumentParams, DidOpenTextDocumentParams, LanguageKind,
            TextDocumentContentChangeEvent, TextDocumentContentChangeWholeDocument,
            TextDocumentIdentifier, TextDocumentItem, VersionedTextDocumentIdentifier,
        };

        for (mode, path, lang, text) in [
            (Mode::Push, "/w/A.java", "java", "class A {}\n"),
            (Mode::Pull, "/w/A.kt", "kotlin", "class A\n"),
        ] {
            let mut state = ServerState::for_test();
            let logs = Arc::new(Mutex::new(Some(Vec::new())));
            state.db = vlie_salsa::VlieDatabase::with_logs(logs.clone());
            state.delivery.mode = mode;

            let doc_uri = uri::from_path(Path::new(path));
            let language_id: LanguageKind =
                serde_json::from_value(serde_json::json!(lang)).unwrap();
            assert_eq!(state.jobs.started("publish"), 0);
            assert_eq!(state.jobs.started("warm"), 0);
            state.did_open(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: doc_uri.clone(),
                    language_id,
                    version: 1,
                    text: text.to_owned(),
                },
            });
            assert_eq!(
                state.delivery.generation, 0,
                "didOpen must not schedule the edit debounce ({mode:?})"
            );
            let (expected_publish, expected_warm) = match mode {
                Mode::Push => (1, 0),
                Mode::Pull => (0, 1),
            };
            assert_eq!(
                state.jobs.started("publish"),
                expected_publish,
                "didOpen must start the expected publish job ({mode:?})"
            );
            assert_eq!(
                state.jobs.started("warm"),
                expected_warm,
                "didOpen must start the expected warm job ({mode:?})"
            );
            assert!(state.refresh.tracks_declarations());

            wait_for_snapshots(&state).await;
            let ran = logs.lock().take().unwrap();
            assert!(
                ran.iter()
                    .any(|event| event.contains("syntax_diagnostics(")),
                "didOpen must execute diagnostics queries before any pull ({mode:?}): {ran:?}"
            );
            assert!(state.delivery.published.is_empty());

            state.did_change(DidChangeTextDocumentParams {
                text_document: VersionedTextDocumentIdentifier {
                    text_document_identifier: TextDocumentIdentifier { uri: doc_uri },
                    version: 2,
                },
                content_changes: vec![
                    TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                        TextDocumentContentChangeWholeDocument {
                            text: format!("{text}\n"),
                        },
                    ),
                ],
            });
            assert_eq!(
                state.delivery.generation, 1,
                "didChange must arm the edit debounce ({mode:?})"
            );
        }
    }
}
