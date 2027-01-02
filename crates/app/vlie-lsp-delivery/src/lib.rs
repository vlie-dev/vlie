// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP diagnostic batches, publication history, unsolicited feature refreshes, and window
//! channels.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An old diagnostic report cannot survive an edit that races with publication. | incremental recomputation | REQ-1304 | `tests/crates/vlie-lsp-delivery-tests/tests/it/document_edit.rs::an_edit_of_an_empty_cache_drops_a_report_that_raced_it` |
//! | An edit drops the retained reports it can change and no others. | incremental recomputation | REQ-1304 | `tests/crates/vlie-lsp-delivery-tests/tests/it/document_edit.rs::an_edit_drops_the_reports_it_can_change` |
//! | A report computed before an edit cannot enter the cache after it. | concurrency or cancellation | REQ-1304 | `tests/crates/vlie-lsp-delivery-tests/tests/it/document_edit.rs::a_report_that_outlives_its_edit_is_refused` |
//! | A batch an internal change interrupts starts again on the new revision. | concurrency or cancellation | — | `tests/crates/vlie-lsp-delivery-tests/tests/it/batch.rs::an_interrupted_batch_resumes_on_the_new_revision` |
//! | An edit or a reload ends the batch it cancels. | concurrency or cancellation | — | `tests/crates/vlie-lsp-delivery-tests/tests/it/batch.rs::an_edit_or_a_reload_ends_the_batch_it_cancels` |
//! | A batch planned before a close withdrew one of its files never starts. | concurrency or cancellation | REQ-9907 | `tests/crates/vlie-lsp-delivery-tests/tests/it/batch.rs::a_batch_planned_before_a_close_never_starts` |
//! | A batch holds the permits of its workers, and gives them back when it unwinds. | concurrency or cancellation | — | `tests/crates/vlie-lsp-delivery-tests/tests/it/batch.rs::an_unwinding_batch_returns_its_permits` |
//! | A burst of edits debounces once, after the last of them. | concurrency or cancellation | REQ-8803 | `tests/crates/vlie-lsp-delivery-tests/tests/it/delivery.rs::a_burst_of_edits_debounces_once_after_the_last` |
//! | A report of a document version the client left is not published. | concurrency or cancellation | REQ-1302 | `tests/crates/vlie-lsp-delivery-tests/tests/it/push.rs::a_report_of_another_version_is_dropped` |
//! | An unchanged result is published once. | a pure data structure or algorithm | REQ-8805 | `tests/crates/vlie-lsp-delivery-tests/tests/it/push.rs::an_unchanged_result_is_sent_once` |
//! | A publish that fails is not recorded as the client's state. | an error path that no source file can reach | REQ-8805 | `tests/crates/vlie-lsp-delivery-tests/tests/it/push.rs::a_failed_publish_is_not_recorded` |
//! | Partial push diagnostic reports carry the marker on their items. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-lsp-delivery-tests/tests/it/push.rs::a_partial_report_marks_its_published_items` |
//! | Closed files are rechecked in bounded ticks, each of them once. | a pure data structure or algorithm | REQ-8804 | `tests/crates/vlie-lsp-delivery-tests/tests/it/push.rs::closed_files_are_rechecked_in_bounded_ticks` |
//! | A new file table keeps the last publish of the documents still open. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-delivery-tests/tests/it/delivery.rs::a_renumbered_document_keeps_its_last_publish` |
//! | Partial results reach the client in bounded chunks, and none after the request ends. | concurrency or cancellation | REQ-9827 | `tests/crates/vlie-lsp-delivery-tests/tests/it/delivery.rs::partial_results_arrive_in_bounded_chunks` |
//! | A save republishes the other documents only when it changes a declaration. | incremental recomputation | REQ-9830 | `tests/crates/vlie-lsp-delivery-tests/tests/it/declarations.rs::a_save_republishes_others_only_when_declarations_change` |
//! | Module diagnostics go on the build file of their module. | configuration, project-model or command-line parsing | REQ-9997 | `tests/crates/vlie-lsp-delivery-tests/tests/it/descriptors.rs::a_module_diagnostic_is_shown_on_its_build_file` |
//! | Spellings of one build file share one report. | a pure data structure or algorithm | REQ-9997 | `tests/crates/vlie-lsp-delivery-tests/tests/it/descriptors.rs::aliases_of_a_build_file_share_one_report` |
//! | A descriptorless platform fault is announced once until it clears. | configuration, project-model or command-line parsing | REQ-7514 | `tests/crates/vlie-lsp-delivery-tests/tests/it/configuration.rs::a_missing_platform_warns_once_until_the_fault_clears` |
//! | A folder's baseline hides the descriptorless faults it records. | configuration, project-model or command-line parsing | REQ-1269 | `tests/crates/vlie-lsp-delivery-tests/tests/it/configuration.rs::a_baseline_hides_the_faults_of_its_folder` |
//! | Zero- and single-argument configuration notices deduplicate without out-of-bounds indexing. | an error path that no source file can reach | REQ-7514 | `tests/crates/vlie-lsp-delivery-tests/tests/it/configuration.rs::zero_and_single_argument_configuration_notices_deduplicate_without_panicking` |
//! | A client gets the refreshes it declares and no other. | configuration, project-model or command-line parsing | REQ-9927 | `tests/crates/vlie-lsp-delivery-tests/tests/it/refresh.rs::each_refresh_needs_its_own_capability` |
//! | Settling a refresh window sends only the requests the client declared over the wire. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9927 | `tests/crates/vlie-lsp-delivery-tests/tests/it/refresh.rs::settle_sends_only_supported_refresh_requests_over_the_wire` |
//! | Causes within one window refresh each feature once. | concurrency or cancellation | REQ-9927 | `tests/crates/vlie-lsp-delivery-tests/tests/it/refresh.rs::causes_in_one_window_are_settled_together` |
//! | Refresh capabilities determine which clients track declaration hashes. | configuration, project-model or command-line parsing | REQ-9927 | `tests/crates/vlie-lsp-delivery-tests/tests/it/refresh.rs::declarations_are_tracked_for_clients_that_refresh_them` |
//! | A refresh-capable client's edit waits for the collection window to compare declaration hashes. | incremental recomputation | REQ-9883, REQ-9927 | `tests/crates/vlie-lsp-delivery-tests/tests/it/refresh.rs::declarations_are_compared_once_at_the_end_of_the_window` |
//! | Saving and closing an edited declaration before its refresh window ends preserves the dependent refresh. | incremental recomputation | REQ-9927 | `tests/crates/vlie-lsp-delivery-tests/tests/it/refresh.rs::closing_a_document_settles_its_declarations` |
//! | Library documents are asked for in turn, also after a refusal. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9875 | `tests/crates/vlie-lsp-delivery-tests/tests/it/library.rs::each_changed_document_is_asked_for_in_turn` |
//! | Work runs unreported when the client refuses its progress token. | an error path that no source file can reach | REQ-9826 | `tests/crates/vlie-lsp-delivery-tests/tests/it/progress.rs::work_without_a_token_runs_unreported` |
//! | Progress completion and abandonment release cancellation flags. | a pure data structure or algorithm | REQ-9826 | `tests/crates/vlie-lsp-delivery-tests/tests/it/progress.rs::a_finished_progress_gives_up_its_token` |
//! | Nothing is reported on a token after its end. | concurrency or cancellation | REQ-9826 | `tests/crates/vlie-lsp-delivery-tests/tests/it/progress.rs::nothing_follows_the_end_of_a_progress` |
//! | Only the accepting action of a prompt starts a sync. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9953 | `tests/crates/vlie-lsp-delivery-tests/tests/it/window.rs::only_the_sync_action_accepts_a_sync` |
//! | Telemetry is sent only while the user has it on. | configuration, project-model or command-line parsing | REQ-9828, REQ-9829 | `tests/crates/vlie-lsp-delivery-tests/tests/it/window.rs::telemetry_is_sent_only_while_it_is_on` |
//! | A condition is shown once until it clears. | a pure data structure or algorithm | REQ-9823 | `tests/crates/vlie-lsp-delivery-tests/tests/it/window.rs::a_condition_is_shown_once_until_it_clears` |

mod batch;
pub mod configuration;
pub mod declarations;
pub mod descriptors;
pub mod document_edit;
pub mod push;
pub mod refresh;
pub mod window;

use async_lsp::ResponseError;
use gen_lsp_types::{PublishDiagnosticsNotification, PublishDiagnosticsParams, Uri};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use vlie_core::FileId;
use vlie_lsp_editor_state::working_set::WorkingSets;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::diagnostics::{FileReport, Rendering};
use vlie_lsp_protocol::partial::PartialSender;
use vlie_lsp_protocol::uri;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

pub use batch::{Analyzed, Batch, Plan, Target};

/// How long the server waits after the last edit before it pushes.
pub const DEBOUNCE: Duration = Duration::from_millis(200);

/// Files per partial result of a streamed workspace pull.
pub const PARTIAL_CHUNK: usize = 64;

/// Port spawning the single edit-debounce timer task.
pub trait DebounceTimer: Send + Sync {
    /// Spawn a timer loop that waits `delay` after each generation sent on
    /// `resets` and invokes `on_elapsed(generation)` once the window expires.
    /// Returning `false` from `on_elapsed` ends the loop.
    fn spawn_debounce(
        &self,
        delay: Duration,
        resets: tokio::sync::watch::Receiver<u64>,
        on_elapsed: Box<dyn Fn(u64) -> bool + Send + Sync>,
    );
}

/// Production [`DebounceTimer`] running on the session's Tokio task context.
#[derive(Copy, Clone, Debug, Default)]
pub struct TokioDebounceTimer;

impl DebounceTimer for TokioDebounceTimer {
    fn spawn_debounce(
        &self,
        delay: Duration,
        mut resets: tokio::sync::watch::Receiver<u64>,
        on_elapsed: Box<dyn Fn(u64) -> bool + Send + Sync>,
    ) {
        vlie_runtime::context::spawn(async move {
            loop {
                let generation = *resets.borrow_and_update();
                tokio::select! {
                    biased;
                    changed = resets.changed() => {
                        if changed.is_err() {
                            return;
                        }
                    }
                    () = tokio::time::sleep(delay) => {
                        if !on_elapsed(generation) || resets.changed().await.is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }
}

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
pub struct Delivery {
    mode: Mode,
    /// How the client takes each diagnostic.
    pub rendering: Rendering,
    generation: u64,
    /// How often a close took a file out of what delivery analyzes, which
    /// ends the batches planned before (REQ-9907).
    withdrawals: Arc<AtomicU64>,
    /// Configuration changes invalidate push jobs without cancelling an
    /// edit's outstanding usage collection debounce.
    debounce: u64,
    /// Port spawning the single edit-debounce timer task.
    timer: Arc<dyn DebounceTimer>,
    /// A single timer task, reset by the latest edit generation.
    debounce_reset: Option<tokio::sync::watch::Sender<u64>>,
    /// The document the user last opened, edited or saved, analyzed first.
    pub last_active: Option<FileId>,
    /// Retain the published URI across close so a deletion can clear it.
    prior_diagnostics: BTreeMap<FileId, Uri>,
    closed: VecDeque<FileId>,
    /// The result each file was last published with, in push mode.
    published: FxHashMap<FileId, String>,
    /// The result of each build descriptor the client holds diagnostics
    /// for, in push mode (ADR-0545): no client opens one, so it has no file
    /// id or version.
    published_descriptors: FxHashMap<std::path::PathBuf, String>,
    /// Active descriptorless configuration faults already shown to the user.
    configuration_notices: FxHashSet<String>,
    /// The build files of stale models (REQ-1132).
    pub stale: Arc<BTreeSet<std::path::PathBuf>>,
    /// The declaration hash of each open document the other open
    /// documents were last published against, in push mode: its hash when
    /// it opened, then at each save.
    saved_declarations: FxHashMap<FileId, vlie_ide_invalidation::DeclarationHash>,
}

impl Default for Delivery {
    fn default() -> Self {
        Self::with_timer(Arc::new(TokioDebounceTimer))
    }
}

/// The push debounce for `generation` elapsed.
pub struct DebounceElapsed(pub u64);

impl Delivery {
    /// Create a delivery state using `timer` to spawn its single edit-debounce
    /// task.
    pub fn with_timer(timer: Arc<dyn DebounceTimer>) -> Self {
        Self {
            mode: Mode::default(),
            rendering: Rendering::default(),
            generation: 0,
            withdrawals: Arc::default(),
            debounce: 0,
            timer,
            debounce_reset: None,
            last_active: None,
            prior_diagnostics: BTreeMap::new(),
            closed: VecDeque::new(),
            published: FxHashMap::default(),
            published_descriptors: FxHashMap::default(),
            configuration_notices: FxHashSet::default(),
            stale: Arc::default(),
            saved_declarations: FxHashMap::default(),
        }
    }

    /// The mode and rendering the client's capabilities ask for.
    pub fn configure(
        &mut self,
        filter: &CapabilityFilter,
        encoding: vlie_lsp_protocol::position::Encoding,
    ) {
        let negotiated = filter.negotiated();
        self.mode = if negotiated.pull_diagnostics {
            Mode::Pull
        } else {
            Mode::Push
        };
        self.rendering = Rendering {
            encoding,
            markup: negotiated.pull_markup,
        };
    }

    /// The mode in force.
    pub fn mode(&self) -> Mode {
        self.mode
    }
}

/// The concrete read inputs for checking working-set admission.
pub struct WorkingSetView<'a> {
    /// The selection of each workspace folder.
    pub sets: &'a WorkingSets,
    /// The modules of the files no folder's scan recorded.
    pub db: &'a VlieDatabase,
    /// The path and language of each file.
    pub vfs: &'a Vfs,
}

impl WorkingSetView<'_> {
    /// Whether `file`'s module is in the working set.
    pub fn contains(&self, file: FileId) -> bool {
        self.sets.contains_file(
            self.db,
            file,
            self.vfs.file_path(file),
            self.vfs.language(file),
        )
    }
}

impl Delivery {
    /// A generation captured by a new push job.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Invalidate push results planned before a configuration change.
    pub fn invalidate(&mut self) {
        self.generation += 1;
    }

    /// Withdraw a closed file so earlier diagnostic batches refuse to rerun.
    pub fn withdraw(&mut self) {
        self.withdrawals.fetch_add(1, Ordering::Release);
    }

    /// Whether this debounce still calls for usage collection and a push.
    pub fn debounce_due(&self, generation: u64) -> (bool, bool) {
        (
            generation == self.debounce,
            generation == self.debounce && generation == self.generation && self.mode == Mode::Push,
        )
    }

    /// Paths of the closed documents still holding a diagnostic report.
    pub fn retained_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.prior_diagnostics.values().filter_map(uri::to_path)
    }

    /// A document closed. Clear the held report and return whether a build
    /// descriptor needs republication.
    pub fn close_document(
        &mut self,
        client: &Client,
        file: FileId,
        uri: Uri,
        in_working_set: bool,
        is_build: bool,
        path: &Path,
    ) -> bool {
        self.saved_declarations.remove(&file);
        if self.last_active == Some(file) {
            self.last_active = None;
        }
        if self.mode != Mode::Push {
            return false;
        }
        let republish = uri::to_path(&uri).is_some_and(|path_from_uri| {
            self.published_descriptors.remove(&path_from_uri).is_some()
                || is_build
                || self.stale.contains(path)
        });
        clear(client, uri);
        if !in_working_set {
            self.prior_diagnostics.remove(&file);
            self.published.remove(&file);
            self.closed.retain(|&queued| queued != file);
        } else if self.prior_diagnostics.contains_key(&file) {
            self.published.insert(file, FileReport::empty().result_id);
        } else {
            self.published.remove(&file);
        }
        republish
    }

    /// Deduplicate and display descriptorless notices against retained faults.
    pub fn show_configuration_notices(
        &mut self,
        client: &Client,
        notices: configuration::ConfigurationNotices,
    ) {
        for diagnostic in
            configuration::newly_active_configuration(&mut self.configuration_notices, notices)
        {
            vlie_lsp_protocol::window_log::show_warning(
                client,
                format!("{}: {}", diagnostic.code(), diagnostic.message()),
            );
        }
    }
}

/// The open documents got new file ids in a fresh file table, `renumbered`
/// pairing each old id with its new one: each keeps its last publish under
/// the new id, so a close still clears it, and every other file's is
/// dropped with the old table.
pub fn renumber(delivery: &mut Delivery, client: &Client, renumbered: &[(FileId, FileId)]) {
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
            clear(client, uri);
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

/// Reset the edit debounce or start its one timer.
pub fn schedule(delivery: &mut Delivery, client: &Client) {
    delivery.generation += 1;
    let generation = delivery.generation;
    delivery.debounce = generation;
    if delivery
        .debounce_reset
        .as_ref()
        .is_some_and(|sender| sender.send(generation).is_ok())
    {
        return;
    }
    let (sender, resets) = tokio::sync::watch::channel(generation);
    delivery.debounce_reset = Some(sender);
    let client = client.clone();
    delivery.timer.spawn_debounce(
        DEBOUNCE,
        resets,
        Box::new(move |generation| client.emit(DebounceElapsed(generation)).is_ok()),
    );
}

/// Log the internal-error diagnostics of a report the client is about to
/// get, a failure the analysis recovered from (REQ-9822).
pub fn log_internal_errors(client: &Client, uri: &Uri, report: &FileReport) {
    for line in internal_error_lines(uri, report) {
        vlie_lsp_protocol::window_log::log_error(client, line);
    }
}

/// The log line of each internal analysis error in `report`. The codes of
/// the outgoing items decide, because a report can carry no source
/// diagnostics.
fn internal_error_lines(uri: &Uri, report: &FileReport) -> impl Iterator<Item = String> {
    use vlie_diagnostics::DiagnosticKind;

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

/// The source files of a file's views, the file first, or `None` when the
/// database doesn't hold the file.
pub fn sources(
    db: &vlie_salsa::VlieDatabase,
    views: &[FileId],
) -> Option<Vec<vlie_salsa::SourceFile>> {
    let sources: Vec<_> = views.iter().filter_map(|&id| db.lookup_file(id)).collect();
    (!sources.is_empty()).then_some(sources)
}

/// Report `items` through the request's `$/progress` stream, in chunks
/// (REQ-9827). A canceled stream consumes no more items.
pub fn stream_partial<T: serde::Serialize>(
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
