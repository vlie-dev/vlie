// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP diagnostic batches, publication history, unsolicited feature refreshes, and window
//! channels.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An old diagnostic report cannot survive an edit that races with publication. | incremental recomputation | REQ-1304 | `tests/crates/vlie-lsp-tests/tests/it/session_document_race.rs::empty_cache_edit_clears_report_raced_before_generation_bump` |

pub mod batch;
pub mod configuration;
pub mod push;
pub mod declarations;
pub mod descriptors;
pub mod refresh;
pub mod window;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use async_lsp::ResponseError;
use gen_lsp_types::{PublishDiagnosticsNotification, PublishDiagnosticsParams, Uri};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::diagnostics::{FileReport, Rendering};
use vlie_lsp_protocol::partial::PartialSender;
use vlie_lsp_protocol::uri;
use vlie_lsp_editor_state::working_set::WorkingSets;
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;

pub use batch::{Analyzed, Batch, Target};

/// How long the server waits after the last edit before it pushes.
const DEBOUNCE: Duration = Duration::from_millis(200);

/// Files per partial result of a streamed workspace pull.
pub const PARTIAL_CHUNK: usize = 64;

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
    pub rendering: Rendering,
    generation: u64,
    /// How often a close took a file out of what delivery analyzes, which
    /// ends the batches planned before (REQ-9907).
    withdrawals: Arc<AtomicU64>,
    /// Configuration changes invalidate push jobs without cancelling an
    /// edit's outstanding usage collection debounce.
    debounce: u64,
    /// A single timer task, reset by the latest edit generation.
    debounce_reset: Option<tokio::sync::watch::Sender<u64>>,
    pub last_active: Option<FileId>,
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
    pub stale: Arc<BTreeSet<std::path::PathBuf>>,
    /// The declaration hash of each open document the other open
    /// documents were last published against, in push mode: its hash when
    /// it opened, then at each full publication or save.
    saved_declarations: FxHashMap<FileId, vlie_ide_invalidation::DeclarationHash>,
}

/// Mutable diagnostic-delivery history for tests of deferred delivery.
#[cfg(feature = "test-utils")]
pub struct DeliveryProbe<'a> {
    pub mode: &'a mut Mode,
    pub generation: u64,
    pub debounce_reset: &'a Option<tokio::sync::watch::Sender<u64>>,
    pub prior_diagnostics: &'a mut BTreeMap<FileId, Uri>,
    pub closed: &'a mut VecDeque<FileId>,
    pub published: &'a mut FxHashMap<FileId, String>,
    pub saved_declarations: &'a mut FxHashMap<FileId, vlie_ide_invalidation::DeclarationHash>,
}

#[cfg(feature = "test-utils")]
impl Delivery {
    /// Seed or inspect the retained state without sending a protocol message.
    pub fn probe(&mut self) -> DeliveryProbe<'_> {
        DeliveryProbe {
            mode: &mut self.mode,
            generation: self.generation,
            debounce_reset: &self.debounce_reset,
            prior_diagnostics: &mut self.prior_diagnostics,
            closed: &mut self.closed,
            published: &mut self.published,
            saved_declarations: &mut self.saved_declarations,
        }
    }
}

/// The push debounce for `generation` elapsed.
pub struct DebounceElapsed(pub u64);

impl Delivery {
    /// Queue the files whose last published diagnostics may need clearing.
    #[cfg(feature = "test-utils")]
    pub fn queue_prior_diagnostics_for_test(&mut self) {
        self.closed = self.prior_diagnostics.keys().copied().collect();
    }

    /// The mode and rendering the client's capabilities ask for.
    pub fn configure(&mut self, filter: &CapabilityFilter, encoding: vlie_lsp_protocol::position::Encoding) {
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

/// The concrete read inputs for checking working-set admission.
pub struct WorkingSetView<'a> {
    pub sets: &'a WorkingSets,
    pub db: &'a VlieDatabase,
    pub vfs: &'a Vfs,
}

impl WorkingSetView<'_> {
    pub fn contains(&self, file: FileId) -> bool {
        self.sets.contains_file(self.db, file, self.vfs.file_path(file), self.vfs.language(file))
    }
}

impl Delivery {
    /// A generation captured by a new push job.
    pub fn generation(&self) -> u64 { self.generation }

    /// Invalidate push results planned before a configuration change.
    pub fn invalidate(&mut self) { self.generation += 1; }

    /// Withdraw a closed file so earlier diagnostic batches refuse to rerun.
    pub fn withdraw(&mut self) { self.withdrawals.fetch_add(1, Ordering::Release); }

    /// Whether this debounce still calls for usage collection and a push.
    pub fn debounce_due(&self, generation: u64) -> (bool, bool) {
        (generation == self.debounce, generation == self.debounce && generation == self.generation && self.mode == Mode::Push)
    }

    /// Paths of the closed documents still holding a diagnostic report.
    pub fn retained_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.prior_diagnostics.values().filter_map(uri::to_path)
    }

    /// A document closed. Clear the held report and return whether a build
    /// descriptor needs republication.
    pub fn close_document(&mut self, client: &Client, file: FileId, uri: Uri, in_working_set: bool, is_build: bool, path: &Path) -> bool {
        self.saved_declarations.remove(&file);
        if self.last_active == Some(file) { self.last_active = None; }
        if self.mode != Mode::Push { return false; }
        let republish = uri::to_path(&uri).is_some_and(|path_from_uri| {
            self.published_descriptors.remove(&path_from_uri).is_some() || is_build || self.stale.contains(path)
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
    pub fn show_configuration_notices(&mut self, client: &Client, notices: configuration::ConfigurationNotices) {
        for diagnostic in configuration::newly_active_configuration(&mut self.configuration_notices, notices) {
            vlie_lsp_protocol::window_log::show_warning(client, format!("{}: {}", diagnostic.code(), diagnostic.message()));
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
    if delivery.debounce_reset
        .as_ref()
        .is_some_and(|sender| sender.send(generation).is_ok())
    {
        return;
    }
    let (sender, mut resets) = tokio::sync::watch::channel(generation);
    delivery.debounce_reset = Some(sender);
    let client = client.clone();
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
pub fn log_internal_errors(client: &Client, uri: &Uri, report: &FileReport) {
    for line in internal_error_lines(uri, report) {
        vlie_lsp_protocol::window_log::log_error(client, line);
    }
}

/// Match the codes in the outgoing report even when it carries no source
/// diagnostics. Only a recovered failure warrants a window log message.
/// The user-facing log lines for internal analysis errors in this report.
pub fn internal_error_lines(uri: &Uri, report: &FileReport) -> impl Iterator<Item = String> {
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

pub mod document_edit;
