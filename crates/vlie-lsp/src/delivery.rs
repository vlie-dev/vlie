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

mod batch;
mod push;
#[cfg(test)]
mod scope_tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_lsp::ResponseError;
use gen_lsp_types::{
    DocumentDiagnosticReport, DocumentDiagnosticRequest, FullDocumentDiagnosticReport,
    PublishDiagnosticsNotification, PublishDiagnosticsParams, RelatedFullDocumentDiagnosticReport,
    RelatedUnchangedDocumentDiagnosticReport, UnchangedDocumentDiagnosticReport, Uri,
    WorkspaceDiagnosticParams, WorkspaceDiagnosticReport, WorkspaceDiagnosticReportPartialResult,
    WorkspaceDiagnosticRequest, WorkspaceDocumentDiagnosticReport,
    WorkspaceFullDocumentDiagnosticReport, WorkspaceUnchangedDocumentDiagnosticReport,
};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis::DriverEvent;
use vlie_common::FileId;
use vlie_salsa::{Db, VlieDatabase};

use crate::bridge::Client;
use crate::capabilities::CapabilityFilter;
use crate::diagnostics::{FileReport, Rendering, descriptor_reports_in, file_diagnostics};
use crate::executor::{on_snapshot_prepared, on_snapshot_resuming};
use crate::partial::PartialSender;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

use vlie_service::diagnostics::{CachedReport, Demand, DiagnosticCache, DiagnosticScope};

pub(crate) use self::batch::analysis_jobs;
use self::batch::{Analyzed, Batch, Target};
use self::push::{Publish, publish};

/// The identifier used by both diagnostic capability registration and pulls.
pub(crate) const DIAGNOSTIC_IDENTIFIER: &str = "vlie";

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
    generation: u64,
    /// How often a close took a file out of what delivery analyzes, which
    /// ends the batches planned before (REQ-9907).
    withdrawals: Arc<AtomicU64>,
    /// Configuration changes invalidate push jobs without cancelling an
    /// edit's outstanding usage collection debounce.
    debounce: u64,
    /// A single timer task, reset by the latest edit generation.
    debounce_reset: Option<tokio::sync::watch::Sender<u64>>,
    last_active: Option<FileId>,
    /// Retain the published URI across close so a deletion can clear it.
    prior_diagnostics: BTreeMap<FileId, Uri>,
    closed: VecDeque<FileId>,
    /// The result each file was last published with, in push mode.
    published: FxHashMap<FileId, String>,
    /// The result each build descriptor was last published with, in push
    /// mode (ADR-0545): no client opens one, so it has no file id or version.
    published_descriptors: FxHashMap<std::path::PathBuf, String>,
    /// Active descriptorless configuration faults already shown to the user.
    configuration_notices: FxHashSet<String>,
    /// The build files of stale models (REQ-1132).
    stale: Arc<BTreeSet<std::path::PathBuf>>,
    /// The declaration hash of each open document the other open
    /// documents were last published against, in push mode: its hash when
    /// it opened, then at each full publication or save.
    saved_declarations: FxHashMap<FileId, vlie_service::DeclarationHash>,
}

#[cfg(test)]
impl Delivery {
    /// The build files the stale-model diagnostic goes on.
    pub(crate) fn stale(&self) -> &BTreeSet<std::path::PathBuf> {
        &self.stale
    }
}

/// The push debounce for `generation` elapsed.
struct DebounceElapsed(u64);

impl Delivery {
    /// The mode and rendering the client's capabilities ask for.
    pub fn configure(&mut self, filter: &CapabilityFilter, encoding: crate::position::Encoding) {
        let negotiated = filter.negotiated();
        let pull = negotiated.pull_diagnostics;
        self.mode = if pull { Mode::Pull } else { Mode::Push };
        self.rendering = Rendering {
            encoding,
            markup: pull && negotiated.pull_markup,
        };
    }

    /// The mode in force.
    pub fn mode(&self) -> Mode {
        self.mode
    }
}

/// The views delivery analyzes for the file `file`: all of them while a
/// document has it open or it is in the working set, and none otherwise, so
/// the bodies of a closed file outside the set are never analyzed
/// (REQ-9907).
pub(crate) fn delivered_views(state: &ServerState, file: FileId) -> Vec<FileId> {
    if state.open.values().any(|doc| doc.file == file) || state.file_in_working_set(file) {
        state.workspace.vfs.ids_of(file)
    } else {
        Vec::new()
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
        configuration_notices(state);
        crate::refresh::request(state, crate::refresh::Cause::FilesChanged);
    }
    crate::refresh::document_opened(state, file);
}

/// A document changed: the debounce starts again, for push to publish and
/// for fresh usage counts once edits pause (REQ-3988). An edit that changes
/// declarations can change other files, so it asks a pull client to pull
/// again through the refresh dispatcher (REQ-9857).
pub fn document_changed(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    state.workspace.usages.edited();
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
    let source = state.workspace.db.lookup_file(file)?;
    Some(vlie_service::file_declaration_hash(
        &state.workspace.db,
        source,
    ))
}

/// The open documents whose diagnostics can read `file`'s declarations: a
/// document any of whose compilation views is one of `file`'s views'
/// compilations, or depends on one. A view of no compilation reads as its
/// module's `main`, or the whole workspace where the module has none, and
/// every document can read a `file` of no compilation.
fn dependents(state: &ServerState, file: FileId) -> FxHashSet<FileId> {
    let saved = state.workspace.vfs.ids_of(file);
    state
        .open
        .values()
        .map(|doc| doc.file)
        .filter(|&other| {
            state.workspace.vfs.ids_of(other).iter().any(|&from| {
                saved.iter().any(|&declaring| {
                    vlie_def::compilation_sees(&state.workspace.db, from, declaring)
                })
            })
        })
        .collect()
}

/// The `.vlie.toml` configuration changed, which can change any file's
/// diagnostics: push republishes the open documents, and the dispatcher
/// asks a pull client to pull again, with the refreshes of a configuration
/// change (REQ-9857, REQ-9950).
pub fn configuration_changed(state: &mut ServerState) {
    configuration_notices(state);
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
    configuration_notices(state);
    if state.delivery.mode == Mode::Push {
        schedule(state);
    }
    crate::refresh::request(state, crate::refresh::Cause::FilesChanged);
}

/// Workspace indexing finished with no open documents: in push mode, publish
/// current build-descriptor diagnostics and clear any retired descriptor
/// publications (`REQ-9907`).
pub(crate) fn indexed_descriptors(state: &mut ServerState) {
    if state.delivery.mode == Mode::Push {
        publish(state, Publish::All);
    }
}

/// Notify the client once per active configuration fault without a descriptor.
pub(crate) fn configuration_notices(state: &mut ServerState) {
    if state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    crate::executor::spawn_job(
        state,
        "configuration diagnostics",
        crate::executor::Reruns::ALWAYS,
        |db| ConfigurationNotices(descriptorless_configuration(db)),
    );
}

fn descriptorless_configuration(db: &VlieDatabase) -> Vec<vlie_common::Diagnostic> {
    let default_root = db
        .diagnostics_configs()
        .first()
        .map(|(root, _)| vlie_common::path_from_logical(root.as_str()));
    let mut by_fallback: BTreeMap<std::path::PathBuf, Vec<(usize, vlie_common::Diagnostic)>> =
        BTreeMap::new();
    let mut unattributed = Vec::new();
    for (position, found) in vlie_analysis::configuration_diagnostics(db)
        .into_iter()
        .enumerate()
    {
        let has_descriptor = found.module.as_ref().is_some_and(|module| {
            db.compiler_options()
                .is_some_and(|options| options.descriptors(db).contains_key(module))
        });
        if has_descriptor {
            continue;
        }
        let fallback_root = match found.diagnostic.kind {
            vlie_common::DiagnosticKind::IncompleteClasspath
            | vlie_common::DiagnosticKind::MissingPlatformLibrary => {
                found.diagnostic.args.first().map(std::path::PathBuf::from)
            }
            _ => None,
        }
        .or_else(|| default_root.clone());
        match fallback_root {
            Some(root) => {
                let fallback = root.join(".vlie/project.json");
                by_fallback
                    .entry(fallback)
                    .or_default()
                    .push((position, found.diagnostic));
            }
            None => unattributed.push((position, found.diagnostic)),
        }
    }
    let mut kept = unattributed;
    for (fallback, mut items) in by_fallback {
        if let Some(mut remaining) = vlie_salsa::diagnostics_config_for_path(db, &fallback)
            .and_then(|config| config.baseline(db))
            .and_then(|baseline| baseline.file_matcher(&fallback))
        {
            let mut order: Vec<usize> = (0..items.len()).collect();
            order.sort_by(|&a, &b| {
                let (da, db_diag) = (&items[a].1, &items[b].1);
                da.code()
                    .cmp(db_diag.code())
                    .then_with(|| da.message().cmp(&db_diag.message()))
            });
            let mut keep = vec![true; items.len()];
            for index in order {
                let diagnostic = &items[index].1;
                if remaining.suppress(diagnostic.code(), &diagnostic.message()) {
                    keep[index] = false;
                }
            }
            let mut keep = keep.into_iter();
            items.retain(|_| keep.next() == Some(true));
        }
        kept.extend(items);
    }
    kept.sort_unstable_by_key(|(position, _)| *position);
    kept.into_iter().map(|(_, diagnostic)| diagnostic).collect()
}

struct ConfigurationNotices(Vec<vlie_common::Diagnostic>);

fn newly_active_configuration(
    active_notices: &mut FxHashSet<String>,
    notices: ConfigurationNotices,
) -> Vec<vlie_common::Diagnostic> {
    let mut active = FxHashSet::default();
    let new = notices
        .0
        .into_iter()
        .filter(|diagnostic| {
            let detail = if diagnostic.kind == vlie_common::DiagnosticKind::MissingPlatformLibrary {
                diagnostic.args[1].as_str()
            } else {
                ""
            };
            let key = format!("{}:{}:{detail}", diagnostic.code(), diagnostic.args[0]);
            active.insert(key.clone()) && !active_notices.contains(&key)
        })
        .collect();
    *active_notices = active;
    new
}

fn show_configuration_notices(state: &mut ServerState, notices: ConfigurationNotices) {
    if state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    for diagnostic in newly_active_configuration(&mut state.delivery.configuration_notices, notices)
    {
        crate::window::show_warning(
            &state.client,
            format!("{}: {}", diagnostic.code(), diagnostic.message()),
        );
    }
}

/// The files `stale` are now the ones stale models show on (REQ-1132):
/// publish or pull them again when that changed.
pub(crate) fn staleness_changed(state: &mut ServerState, stale: BTreeSet<std::path::PathBuf>) {
    if stale != *state.delivery.stale {
        state.delivery.stale = Arc::new(stale);
        files_changed(state);
    }
}

/// The open documents got new file ids in a fresh file table, `renumbered`
/// pairing each old id with its new one: each keeps its last publish under
/// the new id, so a close still clears it, and every other file's is
/// dropped with the old table.
pub(crate) fn renumber(state: &mut ServerState, renumbered: &[(FileId, FileId)]) {
    state.refresh.forget_declarations();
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

/// A closed document's diagnostics are cleared (REQ-8799). Outside the
/// working set nothing rechecks the file, and a pull client is asked to
/// pull again, so it drops the results it holds (REQ-9907).
pub fn document_closed(state: &mut ServerState, file: FileId, uri: Uri) {
    crate::refresh::document_closed(state, file);
    let in_working_set = state.file_in_working_set(file);
    if !in_working_set {
        state.delivery.withdrawals.fetch_add(1, Ordering::Release);
        if state.delivery.mode == Mode::Pull {
            crate::refresh::request(state, crate::refresh::Cause::LeftWorkingSet);
        }
    }
    let delivery = &mut state.delivery;
    delivery.saved_declarations.remove(&file);
    if delivery.last_active == Some(file) {
        delivery.last_active = None;
    }
    if delivery.mode == Mode::Push {
        // Closing a build file clears what goes on it as one, so it is
        // published again. Opening it may already have forgotten that it was.
        let republish = uri::to_path(&uri).is_some_and(|path| {
            delivery.published_descriptors.remove(&path).is_some()
                || crate::disk_sync::is_build_file(&path)
                || delivery.stale.contains(state.workspace.vfs.file_path(file))
        });
        clear(&state.client, uri);
        if !in_working_set {
            delivery.prior_diagnostics.remove(&file);
            delivery.published.remove(&file);
            delivery.closed.retain(|&queued| queued != file);
        } else if delivery.prior_diagnostics.contains_key(&file) {
            delivery
                .published
                .insert(file, FileReport::empty().result_id);
        } else {
            delivery.published.remove(&file);
        }
        if republish {
            schedule(state);
        }
        if !in_working_set {
            // The batches the close ended held the other documents too.
            publish(state, Publish::All);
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
    if state
        .delivery
        .debounce_reset
        .as_ref()
        .is_some_and(|sender| sender.send(generation).is_ok())
    {
        return;
    }
    let (sender, mut resets) = tokio::sync::watch::channel(generation);
    state.delivery.debounce_reset = Some(sender);
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        loop {
            let generation = *resets.borrow_and_update();
            tokio::select! {
                biased;
                changed = resets.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                () = tokio::time::sleep(DEBOUNCE) => {
                    if client.emit(DebounceElapsed(generation)).is_err()
                        || resets.changed().await.is_err()
                    {
                        return;
                    }
                }
            }
        }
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
    // The pull that follows an edit computes the file itself.
    let reruns = crate::executor::Reruns::AFTER_INTERNAL;
    // Each run takes the views delivery admits when it starts, which a
    // close before then can leave empty.
    crate::executor::spawn_prepared(state, "warm", reruns, move |state| {
        let views = delivered_views(state, file);
        let rendering = state.delivery.rendering;
        let uris = state.uri_mapper();
        move |snapshot: &VlieDatabase| {
            if let Some(sources) = sources(snapshot, &views) {
                file_diagnostics(snapshot, &sources, rendering, &uris);
            }
            Warmed
        }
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

/// The work of a pull of the document `uri` names, taken from `state` when
/// its run starts, so a pull that waited analyzes only what delivery still
/// admits.
fn document_pull(
    state: &ServerState,
    uri: &Uri,
) -> impl FnOnce(&VlieDatabase) -> Option<FileReport> + Send + 'static + use<> {
    let path = uri::to_path(uri);
    let views = path
        .as_ref()
        .and_then(|path| state.workspace.vfs.lookup(path))
        .map(|file| delivered_views(state, file))
        .unwrap_or_default();
    let rendering = state.delivery.rendering;
    let uris = state.uri_mapper();
    let stale = state.delivery.stale.clone();
    let working_sets = state.workspace.working_sets.module_selection();
    move |db| {
        let mut descriptors = descriptor_reports_in(db, rendering, &stale, &working_sets);
        let Some(sources) = sources(db, &views) else {
            // A build descriptor reports its module's compilation
            // (REQ-9997).
            return descriptors.take(path.as_ref()?);
        };
        let mut report = file_diagnostics(db, &sources, rendering, &uris);
        if let Some(path) = &path {
            descriptors.merge_into(path, &mut report);
        }
        Some(report)
    }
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

/// The single diagnostic provider accepts an omitted identifier for legacy
/// clients and its own announced identifier. A different provider is not
/// ours to report.
fn check_identifier(identifier: Option<&str>) -> Result<(), ResponseError> {
    if identifier.is_some_and(|identifier| identifier != DIAGNOSTIC_IDENTIFIER) {
        return Err(ResponseError::new(
            async_lsp::ErrorCode::INVALID_PARAMS,
            "unknown diagnostic provider identifier",
        ));
    }
    Ok(())
}

/// Register the delivery handlers and events.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<ConfigurationNotices>(router, show_configuration_notices);
    router
        .request::<DocumentDiagnosticRequest, _>(|state, params| {
            let uri = params.text_document.uri;
            let previous = params.previous_result_id;
            let client = state.client.clone();
            let document = uri.clone();
            let computed = check_identifier(params.identifier.as_deref()).map(|()| {
                on_snapshot_prepared::<DocumentDiagnosticRequest, _, _, _>(
                    state,
                    None,
                    move |state| document_pull(state, &document),
                )
            });
            async move {
                let report = computed?.await?;
                if let Some(report) = &report
                    && previous.as_deref() != Some(report.result_id.as_str())
                {
                    log_internal_errors(&client, &uri, report);
                }
                Ok(into_document_report(report, previous.as_deref()))
            }
        })
        .request::<WorkspaceDiagnosticRequest, _>(|state, params| {
            let computed = check_identifier(params.identifier.as_deref())
                .map(|()| workspace_pull(state, params));
            async move { computed?.await }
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

/// Report `items` through the request's `$/progress` stream, in chunks
/// (REQ-9827). A canceled stream consumes no more items.
pub(crate) fn stream_partial<T: serde::Serialize>(
    stream: &PartialSender,
    items: &[T],
) -> Result<(), ResponseError> {
    for chunk in items.chunks(PARTIAL_CHUNK) {
        if !stream.send(chunk)? {
            break;
        }
    }
    Ok(())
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
            partial: false,
            result_id,
        }
    }

    #[tokio::test]
    async fn review_sync_debounce_owns_one_resettable_timer() {
        let mut state = ServerState::for_test();
        schedule(&mut state);
        let sender = state.delivery.debounce_reset.as_ref().unwrap().clone();
        for _ in 0..100 {
            schedule(&mut state);
        }
        assert!(sender.same_channel(state.delivery.debounce_reset.as_ref().unwrap()));
        assert_eq!(*sender.borrow(), state.delivery.generation);
    }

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

    #[tokio::test]
    async fn partial_diagnostic_delivery_marks_each_item_and_changes_result_identity() {
        use vlie_analysis::UnitReport;
        use vlie_common::DiagnosticKind;
        use vlie_salsa::TestDb;

        let (db, file) = TestDb::single_java("class A {}");
        let mut view = UnitReport {
            unit: file,
            partial: false,
            capped: false,
            diagnostics: [vlie_common::Diagnostic::new(
                DiagnosticKind::JInternalError,
                rowan::TextRange::up_to(5.into()),
            )]
            .into(),
            elapsed: std::time::Duration::ZERO,
        };
        let render = |view| {
            crate::diagnostics::file_diagnostics_from_reports(
                db.db(),
                &[view],
                Rendering::default(),
                &crate::server::UriMapper::default(),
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

        let (client, mut wire) = crate::guard::tests::Wire::capture();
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
        stream
            .send(&WorkspaceDiagnosticReportPartialResult {
                items: vec![workspace],
            })
            .unwrap();
        let progress = tokio::time::timeout(
            std::time::Duration::from_secs(5),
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

    #[test]
    fn missing_platform_notice_is_delivered_once_until_the_fault_clears() {
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("A.java"), "class A {}").unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, workspace.path());
        let cp = vlie_salsa::ClasspathInput::new(&db, Vec::new().into());
        db.set_classpath(cp);
        db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let mut active = FxHashSet::default();
        let notices = |db: &VlieDatabase| ConfigurationNotices(descriptorless_configuration(db));
        let first = newly_active_configuration(&mut active, notices(&db));
        assert!(first.iter().any(|d| d.code() == "J33062"));
        assert!(newly_active_configuration(&mut active, notices(&db)).is_empty());
        let installed = vlie_salsa::ClasspathInput::new(
            &db,
            vec![vlie_salsa::JarEntry::jdk_companion(
                "rt.jar".into(),
                [1; 16],
            )]
            .into(),
        );
        db.set_classpath(installed);
        assert!(newly_active_configuration(&mut active, notices(&db)).is_empty());
        db.set_classpath(cp);
        let returned = newly_active_configuration(&mut active, notices(&db));
        assert_eq!(returned.len(), 1);
        assert_eq!(returned[0].code(), "J33062");
        std::fs::write(workspace.path().join("pom.xml"), "<project/>").unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, workspace.path());
        let cp = vlie_salsa::ClasspathInput::new(&db, Vec::new().into());
        db.set_classpath(cp);
        db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        assert!(descriptorless_configuration(&db).is_empty());
        let reports = crate::diagnostics::compilation_reports(&db, Rendering::default());
        assert!(
            reports
                .iter()
                .any(|(path, report)| path.ends_with("pom.xml")
                    && report.sources.iter().any(|d| d.code() == "J33062"))
        );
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
        let path = std::path::Path::new(path);
        let version = state.open_document(path).unwrap().version + 1;
        state.did_change(gen_lsp_types::DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: gen_lsp_types::TextDocumentIdentifier {
                    uri: uri::from_path(path),
                },
                version,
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
            while state.workspace.db.outstanding_snapshots() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("background job snapshots settled");
    }

    #[tokio::test]
    async fn pull_after_slow_warm_keeps_syntax_cap() {
        for (path, language_id, text) in [
            (
                "/w/A.java",
                gen_lsp_types::LanguageKind::Java,
                "class A { int n = true; }",
            ),
            (
                "/w/A.kt",
                gen_lsp_types::LanguageKind::from("kotlin"),
                "val n: Int = true",
            ),
        ] {
            let mut state = ServerState::for_test();
            state.delivery.mode = Mode::Pull;
            state
                .workspace
                .db
                .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
            state.workspace.db.set_parse_observations(
                vlie_salsa::FullParseObservations::with_elapsed(|_| Duration::from_secs(6)),
            );
            let doc_uri = uri::from_path(std::path::Path::new(path));
            state.did_open(gen_lsp_types::DidOpenTextDocumentParams {
                text_document: gen_lsp_types::TextDocumentItem {
                    uri: doc_uri,
                    language_id,
                    version: 1,
                    text: text.to_owned(),
                },
            });
            wait_for_snapshots(&state).await;
            let id = state
                .workspace
                .vfs
                .lookup(std::path::Path::new(path))
                .unwrap();
            let views = sources(&state.workspace.db, &state.workspace.vfs.ids_of(id)).unwrap();
            assert!(
                state
                    .workspace
                    .db
                    .full_parse_observations()
                    .is_slow(id, views[0].content_hash(&state.workspace.db))
            );
            assert!(
                file_diagnostics(
                    &state.workspace.db,
                    &views,
                    state.delivery.rendering,
                    &state.uri_mapper(),
                )
                .items
                .is_empty(),
                "{path}"
            );
        }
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
            state.client.filter().set_client(serde_json::json!({
                "workspace": {"semanticTokens": {"refreshSupport": true}}
            }));
            let logs = Arc::new(Mutex::new(Some(Vec::new())));
            state.workspace.db = vlie_salsa::VlieDatabase::with_logs(logs.clone());
            state.delivery.mode = mode;

            let doc_uri = uri::from_path(Path::new(path));
            let language_id: LanguageKind =
                serde_json::from_value(serde_json::json!(lang)).unwrap();
            assert_eq!(state.workspace.jobs.started("publish"), 0);
            assert_eq!(state.workspace.jobs.started("warm"), 0);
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
                state.workspace.jobs.started("publish"),
                expected_publish,
                "didOpen must start the expected publish job ({mode:?})"
            );
            assert_eq!(
                state.workspace.jobs.started("warm"),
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

#[cfg(test)]
mod protocol_tests {
    //! Wire contracts shared by document and workspace diagnostic pulls.

    use serde_json::{Value, json};

    use crate::guard::tests::Wire;
    use crate::uri;

    async fn request(wire: &mut Wire, id: i64, method: &str, params: Value) -> Value {
        wire.send_request(id, method, params).await;
        wire.response(id).await
    }

    /// The one registered provider accepts its identifier or an omitted one.
    /// Both forms of delivery share result identity, version and field filtering.
    #[tokio::test]
    async fn review_protocol_diagnostic_provider_reports_and_fields() {
        for supported in [false, true] {
            let root = tempfile::tempdir().unwrap();
            std::fs::create_dir(root.path().join("p")).unwrap();
            for (path, text) in [
                ("p/Helper.java", "package p; public class Helper {}"),
                ("p/KHelper.kt", "package p\nclass KHelper"),
                ("A.java", "import p.Helper;\nclass A { Missing m; }"),
                (
                    "K.kt",
                    "import p.KHelper\nclass K { val m: Missing? = null }",
                ),
            ] {
                std::fs::write(root.path().join(path), text).unwrap();
            }
            let java = uri::from_path(&root.path().join("A.java"));
            let kotlin = uri::from_path(&root.path().join("K.kt"));
            let mut wire = Wire::serve(|_| {});
            let init = request(
                &mut wire,
                0,
                "initialize",
                json!({
                    "processId": null, "rootUri": uri::from_path(root.path()), "trace": "messages",
                    "capabilities": {"textDocument": {"diagnostic": {
                        "dynamicRegistration": supported,
                        "relatedDocumentSupport": supported,
                        "relatedInformation": supported,
                        "tagSupport": {"valueSet": if supported {vec![1, 2]} else {vec![2]}},
                        "codeDescriptionSupport": supported,
                        "dataSupport": supported,
                        "markupMessageSupport": supported
                    }}}
                }),
            )
            .await;
            let provider = &init["result"]["capabilities"]["diagnosticProvider"];
            wire.notify("initialized", json!({})).await;
            let options = if supported {
                assert!(provider.is_null());
                let registration = wire
                    .until(|message| {
                        message["method"] == "client/registerCapability"
                            && message["params"]["registrations"]
                                .as_array()
                                .is_some_and(|items| {
                                    items
                                        .iter()
                                        .any(|r| r["method"] == "textDocument/diagnostic")
                                })
                    })
                    .await;
                let entry = registration["params"]["registrations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["method"] == "textDocument/diagnostic")
                    .unwrap();
                assert_eq!(entry["id"], "vlie:textDocument/diagnostic");
                assert_eq!(
                    entry["registerOptions"]["documentSelector"],
                    json!([
                        {"language":"java"}, {"language":"kotlin"}, {"scheme":"file","pattern":"**/*.{java,kt,kts}"}
                    ])
                );
                let options = entry["registerOptions"].clone();
                wire.send(json!({"jsonrpc":"2.0", "id":registration["id"], "result":null}))
                    .await;
                options
            } else {
                provider.clone()
            };
            assert_eq!(options["identifier"], "vlie");
            assert_eq!(options["interFileDependencies"], true);
            assert_eq!(options["workspaceDiagnostics"], true);
            assert!(options.get("workDoneProgress").is_none());
            wire.until(|message| {
                message["method"] == "$/logTrace"
                    && message["params"]["message"]
                        .as_str()
                        .is_some_and(|text| text.starts_with("indexed "))
            })
            .await;
            wire.wait_for_usage_collection().await;
            wire.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": java, "languageId":"java", "version":17,
                    "text": "import p.Helper;\nclass A { Missing m; }"
                }}),
            )
            .await;
            wire.wait_for_usage_collection().await;

            for (id, uri, code) in [(1, &java, "J50001"), (4, &kotlin, "K50001")] {
                let full = request(&mut wire, id, "textDocument/diagnostic", json!({
                    "textDocument":{"uri":uri}, "identifier":"vlie", "partialResultToken":format!("doc-{id}")
                })).await;
                let report = &full["result"];
                assert_eq!(report["kind"], "full", "{full}");
                assert!(report.get("relatedDocuments").is_none());
                let result_id = report["resultId"].as_str().unwrap();
                let diagnostic = report["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|item| item["code"] == code)
                    .unwrap_or_else(|| panic!("missing {code}: {full}"));
                assert_eq!(diagnostic["source"], "vlie");
                assert!(
                    diagnostic["severity"]
                        .as_u64()
                        .is_some_and(|severity| (1..=4).contains(&severity))
                );
                let range = &diagnostic["range"];
                assert_eq!(range["start"]["line"], 0);
                assert_eq!(range["end"]["line"], 0);
                assert!(
                    range["end"]["character"].as_u64().unwrap()
                        > range["start"]["character"].as_u64().unwrap()
                );
                if supported {
                    assert_eq!(diagnostic["tags"], json!([1]));
                    assert_eq!(
                        diagnostic["codeDescription"]["href"],
                        format!("https://vlie.dev/diagnostics/{code}")
                    );
                    assert_eq!(diagnostic["message"]["kind"], "markdown");
                    assert!(!diagnostic["message"]["value"].as_str().unwrap().is_empty());
                } else {
                    assert!(diagnostic.get("tags").is_none());
                    assert!(diagnostic.get("codeDescription").is_none());
                    assert!(!diagnostic["message"].as_str().unwrap().is_empty());
                }
                assert!(
                    diagnostic.get("data").is_none(),
                    "complete report has no partial marker"
                );
                let unchanged = request(
                    &mut wire,
                    id + 1,
                    "textDocument/diagnostic",
                    json!({
                        "textDocument":{"uri":uri}, "previousResultId":result_id
                    }),
                )
                .await;
                assert_eq!(
                    unchanged["result"],
                    json!({"kind":"unchanged", "resultId":result_id})
                );
                let wrong = request(
                    &mut wire,
                    id + 2,
                    "textDocument/diagnostic",
                    json!({
                        "textDocument":{"uri":uri}, "identifier":"other"
                    }),
                )
                .await;
                assert_eq!(wrong["error"]["code"], -32602, "{wrong}");
            }
            let full = request(
                &mut wire,
                7,
                "workspace/diagnostic",
                json!({
                    "identifier":"vlie", "previousResultIds":[]
                }),
            )
            .await;
            let reports = full["result"]["items"]
                .as_array()
                .expect("full workspace reports");
            for (uri, version) in [(&java, json!(17)), (&kotlin, Value::Null)] {
                let report = reports.iter().find(|r| r["uri"] == json!(uri)).unwrap();
                assert_eq!(report["kind"], "full");
                assert_eq!(report["version"], version);
                assert!(report.get("version").is_some());
                assert!(report["resultId"].is_string());
            }
            let previous: Vec<_> = reports
                .iter()
                .map(|r| json!({"uri":r["uri"], "value":r["resultId"]}))
                .collect();
            let streamed = request(
                &mut wire,
                8,
                "workspace/diagnostic",
                json!({
                    "previousResultIds":previous, "partialResultToken":"workspace-pull"
                }),
            )
            .await;
            assert_eq!(streamed["result"]["items"], json!([]));
            let progress = wire
                .until(|m| m["method"] == "$/progress" && m["params"]["token"] == "workspace-pull")
                .await;
            let items = progress["params"]["value"]["items"].as_array().unwrap();
            for (uri, version) in [(&java, json!(17)), (&kotlin, Value::Null)] {
                let report = items.iter().find(|r| r["uri"] == json!(uri)).unwrap();
                assert_eq!(report["kind"], "unchanged");
                assert_eq!(report["version"], version);
                assert!(report.get("items").is_none());
                assert_eq!(
                    report["resultId"],
                    reports.iter().find(|r| r["uri"] == json!(uri)).unwrap()["resultId"]
                );
            }
            let wrong = request(
                &mut wire,
                9,
                "workspace/diagnostic",
                json!({
                    "identifier":"other", "previousResultIds":[]
                }),
            )
            .await;
            assert_eq!(wrong["error"]["code"], -32602, "{wrong}");
            assert!(
                wire.seen()
                    .iter()
                    .all(|m| m["method"] != "textDocument/publishDiagnostics")
            );
            assert!(wire.seen().iter().all(|m| {
                m["method"] != "$/progress"
                    || !m["params"]["token"]
                        .as_str()
                        .is_some_and(|t| t.starts_with("doc-"))
            }));
        }
    }

    /// The same diagnostic flags survive in both push and streamed pull when the
    /// client declares them, and are omitted under the opposite negotiation.
    #[tokio::test]
    async fn review_protocol_diagnostic_optional_fields_follow_delivery_scope() {
        use super::{FileReport, workspace_item};
        use gen_lsp_types::{
            Diagnostic, ProgressToken, PublishDiagnosticsNotification, PublishDiagnosticsParams,
            Uri, WorkspaceDiagnosticReportPartialResult,
        };

        let uri = Uri::from("file:///A.java");
        let range = json!({"start":{"line":1,"character":2},"end":{"line":1,"character":4}});
        let detail = json!({"location":{"uri":"file:///Base.java", "range":range},"message":"declared here"});
        let data = json!({"partial":true});
        let item: Diagnostic = serde_json::from_value(json!({
            "range":range, "severity":2, "code":"J29002", "source":"vlie", "message":"cast",
            "codeDescription":{"href":"https://vlie.dev/diagnostics/J29002"},
            "tags":[1], "relatedInformation":[detail], "data":data
        }))
        .unwrap();
        // Deliberately give the push and pull capability sets opposite values.
        for push_supported in [false, true] {
            let flags = |supported| {
                json!({"relatedInformation":supported,"codeDescriptionSupport":supported,
                "tagSupport":{"valueSet":if supported {vec![1]} else {vec![2]}},"dataSupport":supported})
            };
            let (client, mut wire) = Wire::capture();
            let mut push = flags(push_supported);
            push["versionSupport"] = json!(push_supported);
            client.filter().set_client(json!({"textDocument":{
                "publishDiagnostics":push,"diagnostic":flags(!push_supported)
            }}));
            client
                .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                    uri: uri.clone(),
                    version: Some(12),
                    diagnostics: vec![item.clone()],
                })
                .unwrap();
            let published = wire
                .until(|m| m["method"] == "textDocument/publishDiagnostics")
                .await;
            let token = ProgressToken::Int(7);
            let _guard = client
                .partials()
                .register(
                    token.clone(),
                    "workspace/diagnostic",
                    async_lsp::RequestId::Number(1),
                )
                .unwrap();
            let report = FileReport {
                items: vec![item.clone()],
                sources: Vec::new(),
                partial: true,
                result_id: "report".to_owned(),
            };
            let workspace = workspace_item(uri.clone(), Some(12), report, None).unwrap();
            client
                .partial_sender(token)
                .unwrap()
                .send(&WorkspaceDiagnosticReportPartialResult {
                    items: vec![workspace],
                })
                .unwrap();
            let streamed = wire.until(|m| m["method"] == "$/progress").await;
            let workspace = &streamed["params"]["value"]["items"][0];
            assert_eq!(streamed["params"]["token"], 7);
            assert_eq!(published["params"]["uri"], json!(uri));
            assert_eq!(workspace["uri"], json!(uri));
            assert_eq!(workspace["version"], 12);
            assert_eq!(
                published["params"].get("version"),
                push_supported.then_some(&json!(12))
            );
            for (supported, diagnostic) in [
                (push_supported, &published["params"]["diagnostics"][0]),
                (!push_supported, &workspace["items"][0]),
            ] {
                assert_eq!(diagnostic["range"], range);
                assert_eq!(diagnostic["severity"], 2);
                assert_eq!(diagnostic["code"], "J29002");
                assert_eq!(diagnostic["source"], "vlie");
                assert_eq!(diagnostic["message"], "cast");
                if supported {
                    assert_eq!(diagnostic["tags"], json!([1]));
                    assert_eq!(
                        diagnostic["codeDescription"]["href"],
                        "https://vlie.dev/diagnostics/J29002"
                    );
                    assert_eq!(diagnostic["relatedInformation"], json!([detail]));
                    assert_eq!(diagnostic["data"], data);
                } else {
                    for field in ["tags", "codeDescription", "relatedInformation", "data"] {
                        assert!(diagnostic.get(field).is_none(), "{field}: {diagnostic}");
                    }
                }
            }
        }
    }
}
