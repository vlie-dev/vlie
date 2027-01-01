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
mod configuration;
mod documents;
pub mod push;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_lsp::ResponseError;
use gen_lsp_types::{PublishDiagnosticsNotification, PublishDiagnosticsParams, Uri};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_salsa::VlieDatabase;

use crate::bridge::Client;
use crate::capabilities::CapabilityFilter;
use crate::diagnostics::{FileReport, Rendering, file_diagnostics};
use crate::partial::PartialSender;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;

pub use self::batch::{Analyzed, Batch, Target, analysis_jobs};
pub use self::configuration::configuration_notices;
pub use self::documents::{did_save, document_changed, document_opened, will_save};
use self::push::{Publish, publish};

pub use vlie_lsp_protocol::registration_features::DIAGNOSTIC_IDENTIFIER;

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

#[cfg(test)]
impl Delivery {
    /// The build files the stale-model diagnostic goes on.
    pub fn stale(&self) -> &BTreeSet<std::path::PathBuf> {
        &self.stale
    }
}

/// The push debounce for `generation` elapsed.
struct DebounceElapsed(u64);

impl Delivery {
    /// Queue the files whose last published diagnostics may need clearing.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn queue_prior_diagnostics_for_test(&mut self) {
        self.closed = self.prior_diagnostics.keys().copied().collect();
    }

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
pub fn delivered_views(state: &ServerState, file: FileId) -> Vec<FileId> {
    if state.open.values().any(|doc| doc.file == file) || state.file_in_working_set(file) {
        state.workspace.vfs.ids_of(file)
    } else {
        Vec::new()
    }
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
pub fn indexed_descriptors(state: &mut ServerState) {
    if state.delivery.mode == Mode::Push {
        publish(state, Publish::All);
    }
}

/// The files `stale` are now the ones stale models show on (REQ-1132):
/// publish or pull them again when that changed.
pub fn staleness_changed(state: &mut ServerState, stale: BTreeSet<std::path::PathBuf>) {
    if stale != *state.delivery.stale {
        state.delivery.stale = Arc::new(stale);
        files_changed(state);
    }
}

/// The open documents got new file ids in a fresh file table, `renumbered`
/// pairing each old id with its new one: each keeps its last publish under
/// the new id, so a close still clears it, and every other file's is
/// dropped with the old table.
pub fn renumber(state: &mut ServerState, renumbered: &[(FileId, FileId)]) {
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
        crate::window::log_error(client, line);
    }
}

/// Match the codes in the outgoing report even when it carries no source
/// diagnostics. Only a recovered failure warrants a window log message.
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

/// Compute `file`'s diagnostics off the main loop so the pull that follows
/// reads them from the database; the result itself is dropped.
fn warm(state: &mut ServerState, file: FileId) {
    // The pull that follows an edit computes the file itself.
    let reruns = vlie_lsp_scheduling::revisions::Reruns::AFTER_INTERNAL;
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
pub fn sources(
    db: &vlie_salsa::VlieDatabase,
    views: &[FileId],
) -> Option<Vec<vlie_salsa::SourceFile>> {
    let sources: Vec<_> = views.iter().filter_map(|&id| db.lookup_file(id)).collect();
    (!sources.is_empty()).then_some(sources)
}

/// Register the delivery handlers and events.
pub fn register(router: &mut Router<ServerState>) {
    configuration::register(router);
    router.event::<DebounceElapsed>(|state, DebounceElapsed(generation)| {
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

/// Build a report with `n` empty diagnostics for protocol tests.
#[cfg(any(test, feature = "test-utils"))]
pub fn report(n: usize) -> FileReport {
    let items = vec![gen_lsp_types::Diagnostic::default(); n];
    let result_id = crate::diagnostics::result_id(&items);
    FileReport {
        items,
        sources: Vec::new(),
        partial: false,
        result_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::Db as _;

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
    async fn internal_errors_for_both_languages_reach_the_client_log() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

        let (server, client) =
            crate::transport::Session::new(|client| Router::new((), client.filter().clone()));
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
            result = server.run(futures::io::BufReader::new(read.compat()), write.compat_write()) => panic!("{result:?}"),
            () = read_messages => {}
        }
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
}
