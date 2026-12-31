// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Window messages, trace, progress and telemetry (ADR-0444, SPC-0264).
//!
//! Each channel carries one kind of event: `window/logMessage` a failure the
//! server recovered from (REQ-9822), `window/showMessage` a feature lost for
//! the session, once per condition (REQ-9823), `window/showMessageRequest`
//! a question the user answers, `window/showDocument` a document a command
//! yields (REQ-9825), and `$/logTrace` what the client's trace level asks
//! for (REQ-9821). Telemetry is off unless the user enables it, and its
//! events can carry only counts, durations and the version (REQ-9828,
//! REQ-9829), because [`TelemetryEvent`] has no field for anything else.

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use gen_lsp_types::{
    LogMessageNotification, LogMessageParams, LogTraceNotification, LogTraceParams,
    MessageActionItem, MessageType, ProgressNotification, ProgressParams, ProgressToken,
    SetTraceNotification, ShowDocumentParams, ShowDocumentRequest, ShowMessageNotification,
    ShowMessageParams, ShowMessageRequest, ShowMessageRequestParams, TelemetryEventNotification,
    TraceValue, Uri, WorkDoneProgressBegin, WorkDoneProgressCancelNotification,
    WorkDoneProgressCreateParams, WorkDoneProgressCreateRequest, WorkDoneProgressEnd,
    WorkDoneProgressReport,
};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde::Serialize;

use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;
use crate::sync::FirstSyncAccepted;

/// The target of an event the server sends the client itself, typed with
/// its severity, through `window/logMessage` (and `window/showMessage`).
/// While a session is attached, the stderr log and `$/logTrace` leave such
/// an event out, so the client sees it once (REQ-0932, REQ-9822).
pub const CLIENT_LOG_TARGET: &str = "vlie_lsp::window::client";

/// What the server keeps about the window channels.
#[derive(Default)]
pub struct Window {
    trace: SharedTrace,
    telemetry: bool,
    progress_support: bool,
    /// Conditions shown to the user and not cleared since.
    shown: FxHashMap<String, u64>,
    next_notice: u64,
    /// Build files the user was asked about, with the content hash asked
    /// for, so a file is asked about once per change (REQ-9824).
    asked: FxHashMap<PathBuf, vlie_common::ContentHash>,
    /// Cancellation flags of the work-done progress the server started.
    progress: Arc<Mutex<ProgressFlags>>,
    next_token: u64,
}

/// The trace level the client set.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Trace {
    /// Nothing is traced.
    #[default]
    Off,
    /// Messages only.
    Messages,
    /// Messages with their detail.
    Verbose,
}

impl Trace {
    fn from_value(value: &TraceValue) -> Trace {
        match value {
            TraceValue::Messages => Trace::Messages,
            TraceValue::Verbose => Trace::Verbose,
            _ => Trace::Off,
        }
    }
}

/// The trace level in force, shared with the log layer, which reads it on
/// whatever thread raises an event (ADR-0469).
#[derive(Clone, Debug, Default)]
pub struct SharedTrace(Arc<AtomicU8>);

impl SharedTrace {
    /// The level in force.
    pub fn get(&self) -> Trace {
        match self.0.load(Ordering::Relaxed) {
            1 => Trace::Messages,
            2 => Trace::Verbose,
            _ => Trace::Off,
        }
    }

    /// Whether `other` is this same shared level, one session's.
    pub(crate) fn is(&self, other: &SharedTrace) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn set(&self, trace: Trace) {
        let level = match trace {
            Trace::Off => 0,
            Trace::Messages => 1,
            Trace::Verbose => 2,
        };
        self.0.store(level, Ordering::Relaxed);
    }
}

/// One telemetry event: a name, counts, durations and the version, and no
/// field that could hold source text, a path or a name from the project.
#[derive(Clone, Debug, Serialize)]
pub struct TelemetryEvent {
    /// What happened, from a fixed list in the server's code.
    pub event: &'static str,
    /// Vlie's version.
    pub version: &'static str,
    /// Counts, keyed by names from the server's code.
    pub counts: BTreeMap<&'static str, u64>,
    /// Durations in milliseconds, keyed by names from the server's code.
    pub durations_ms: BTreeMap<&'static str, u64>,
}

impl Window {
    /// Cancel the work of every progress, as the client could.
    pub(crate) fn cancel_progress(&self) {
        for cancelled in self.progress.lock().values() {
            cancelled.store(true, Ordering::SeqCst);
        }
    }

    fn reserve_progress(&mut self, client: Client) -> (String, Progress) {
        self.next_token += 1;
        let name = format!("vlie/{}", self.next_token);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.progress.lock().insert(name.clone(), cancelled.clone());
        let progress = Progress {
            client,
            registration: Some(Arc::new(ProgressRegistration {
                name: name.clone(),
                flags: self.progress.clone(),
                active: Mutex::new(true),
            })),
            token: None,
            cancelled,
        };
        (name, progress)
    }

    /// The trace level, telemetry choice and progress support the client
    /// gave at `initialize`.
    pub fn configure(
        &mut self,
        trace: Option<&TraceValue>,
        telemetry: bool,
        progress_support: bool,
    ) {
        self.trace
            .set(trace.map(Trace::from_value).unwrap_or_default());
        self.telemetry = telemetry;
        self.progress_support = progress_support;
    }

    /// Turn telemetry on or off, as `vlie.telemetry` in configuration says.
    pub fn set_telemetry(&mut self, enabled: bool) {
        self.telemetry = enabled;
    }

    /// The telemetry choice in force after initialization or configuration.
    pub(crate) fn telemetry_enabled(&self) -> bool {
        self.telemetry
    }

    /// The trace level in force.
    pub fn trace(&self) -> Trace {
        self.trace.get()
    }

    /// The trace level as the log layer shares it.
    pub(crate) fn shared_trace(&self) -> SharedTrace {
        self.trace.clone()
    }

    /// Record a new notice and return its identity for matching late answers.
    pub(crate) fn show_once(&mut self, key: &str) -> Option<u64> {
        if self.shown.contains_key(key) {
            return None;
        }
        self.next_notice += 1;
        self.shown.insert(key.to_owned(), self.next_notice);
        Some(self.next_notice)
    }

    /// The identity of the notice currently active for a condition.
    pub(crate) fn shown(&self, key: &str) -> Option<u64> {
        self.shown.get(key).copied()
    }
}

/// Send `message` to the client's log through `window/logMessage`, and to
/// stderr when the client can't take it, so the event is never lost.
pub(crate) fn send_log(client: &Client, kind: MessageType, message: &str) {
    if let Err(e) = client.notify::<LogMessageNotification>(LogMessageParams {
        kind,
        message: message.to_owned(),
    }) {
        let level = match kind {
            MessageType::Error => tracing::Level::ERROR,
            MessageType::Warning => tracing::Level::WARN,
            MessageType::Debug => tracing::Level::DEBUG,
            _ => tracing::Level::INFO,
        };
        let message = format!("{message} (not sent to the client: {e})");
        crate::logging::write_stderr(&crate::logging::FallbackRecord {
            level,
            target: CLIENT_LOG_TARGET,
            message: &message,
            human: format_args!("{kind:?} {message}"),
        });
    }
}

/// Log a failure the server recovered from (REQ-9822).
pub fn log_error(client: &Client, message: impl Into<String>) {
    let message = message.into();
    tracing::error!(target: CLIENT_LOG_TARGET, "{message}");
    send_log(client, MessageType::Error, &message);
}

/// Log a fact about what the server did, which needs no action.
pub fn log_info(client: &Client, message: impl Into<String>) {
    let message = message.into();
    tracing::info!(target: CLIENT_LOG_TARGET, "{message}");
    send_log(client, MessageType::Info, &message);
}

/// Log a condition the user should know of, which stopped nothing.
pub fn log_warning(client: &Client, message: impl Into<String>) {
    let message = message.into();
    tracing::warn!(target: CLIENT_LOG_TARGET, "{message}");
    send_log(client, MessageType::Warning, &message);
}

/// Log detail through `window/logMessage` with the `Debug` type, new in
/// 3.18, which a client may hide; sent only while the client traces.
pub fn log_debug(state: &ServerState, message: impl Into<String>) {
    if state.window.trace() == Trace::Off {
        return;
    }
    let _ = state
        .client
        .notify::<LogMessageNotification>(LogMessageParams {
            kind: MessageType::Debug,
            message: message.into(),
        });
}

/// Show `message` once for condition `key`, until [`clear_condition`]
/// clears it (REQ-9823): through `window/showMessage` for a client that
/// declares it, and as a warning in the client's log through
/// `window/logMessage` for one that doesn't.
pub fn show_once(state: &mut ServerState, key: &str, message: impl Into<String>) {
    if state.window.show_once(key).is_none() {
        return;
    }
    if state.client.filter().negotiated().show_message {
        show_warning(&state.client, message);
    } else {
        log_warning(&state.client, message);
    }
}

/// Show a warning to the user through `window/showMessage`.
pub(crate) fn show_warning(client: &Client, message: impl Into<String>) {
    let message = message.into();
    tracing::warn!(target: CLIENT_LOG_TARGET, "{message}");
    // `window/showMessage` is a popup the client doesn't log, so the log
    // keeps the notice too.
    send_log(client, MessageType::Warning, &message);
    let _ = client.notify::<ShowMessageNotification>(ShowMessageParams {
        kind: MessageType::Warning,
        message,
    });
}

/// Report a failure the server recovered from that the user must know of at
/// once: in the client's log (REQ-9822) and through `window/showMessage`.
pub(crate) fn show_error(client: &Client, message: impl Into<String>) {
    let message = message.into();
    log_error(client, message.clone());
    let _ = client.notify::<ShowMessageNotification>(ShowMessageParams {
        kind: MessageType::Error,
        message,
    });
}

/// The condition `key` cleared, so it is shown again if it recurs.
pub fn clear_condition(state: &mut ServerState, key: &str) {
    state.window.shown.remove(key);
}

/// Trace `message`, with `verbose` detail at the verbose level, as far as
/// the client's trace level allows (REQ-9821).
pub fn trace(state: &ServerState, message: impl Into<String>, verbose: impl FnOnce() -> String) {
    let verbose = match state.window.trace() {
        Trace::Off => return,
        Trace::Messages => None,
        Trace::Verbose => Some(verbose()),
    };
    let _ = state.client.notify::<LogTraceNotification>(LogTraceParams {
        message: message.into(),
        verbose,
    });
}

/// Send a telemetry event, only while the user has enabled telemetry
/// (REQ-9828).
pub fn telemetry(state: &ServerState, event: TelemetryEvent) {
    if !state.window.telemetry_enabled() {
        return;
    }
    if let Ok(value) = serde_json::to_value(event) {
        let _ = state.client.notify::<TelemetryEventNotification>(value);
    }
}

/// Open `uri` in the editor, as a command's result (REQ-9825).
pub fn show_document(client: &Client, uri: Uri) {
    let client = client.clone();
    vlie_common::context::spawn(async move {
        let shown = client
            .request::<ShowDocumentRequest>(ShowDocumentParams {
                uri,
                external: None,
                take_focus: Some(true),
                selection: None,
            })
            .await;
        match shown {
            Ok(result) if result.success => (),
            Ok(_) => log_warning(&client, "the client didn't show a document"),
            Err(e) => log_warning(&client, format!("the client didn't show a document: {e}")),
        }
    });
}

/// The user accepted a sync of the build at this root.
pub struct SyncAccepted(pub PathBuf);

/// Ask whether to sync after build file `path` changed to content `hash`,
/// once per change of that file (REQ-9824).
pub fn ask_to_sync(state: &mut ServerState, path: PathBuf, hash: vlie_common::ContentHash) {
    if state.window.asked.get(&path) == Some(&hash) {
        return;
    }
    // The folder that holds the build file is the one to sync.
    let Some(root) = crate::workspace::folder_holding(&state.roots, &path) else {
        return;
    };
    if !state.is_folder_trusted(&root) {
        return;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    state.window.asked.insert(path, hash);
    let message = format!("{name} changed. Sync the project model?");
    prompt_sync(state, message, SyncAccepted(root));
}

/// Ask whether to sync the never-synced folder `root` (REQ-9953).
pub(crate) fn ask_to_first_sync(state: &ServerState, root: PathBuf) {
    let message = format!(
        "{} has not been synced; its dependencies are unknown.",
        root.display()
    );
    prompt_sync(state, message, FirstSyncAccepted(root));
}

/// Ask `message` with the actions `Sync` and `Not now`, and emit `accepted`
/// when the user picks `Sync`.
fn prompt_sync<E: Send + 'static>(state: &ServerState, message: String, accepted: E) {
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
        let answer = client
            .request::<ShowMessageRequest>(ShowMessageRequestParams {
                kind: MessageType::Info,
                message,
                actions: Some(vec![
                    MessageActionItem {
                        title: "Sync".to_owned(),
                        properties: Default::default(),
                    },
                    MessageActionItem {
                        title: "Not now".to_owned(),
                        properties: Default::default(),
                    },
                ]),
            })
            .await;
        if let Ok(Some(action)) = answer
            && action.title == "Sync"
        {
            let _ = client.emit(accepted);
        }
    });
}

type ProgressFlags = FxHashMap<String, Arc<AtomicBool>>;

/// Removes the cancellation entry when the last owner of a progress ends.
struct ProgressRegistration {
    name: String,
    flags: Arc<Mutex<ProgressFlags>>,
    // Serializes queueing a report with ending this progress. A stale
    // worker holds a clone of the registration even after it ends.
    active: Mutex<bool>,
}

impl ProgressRegistration {
    fn finish(&self) {
        self.flags.lock().remove(&self.name);
    }
}

impl Drop for ProgressRegistration {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Work-done progress the server started, cancellable by the client
/// (REQ-9826).
#[derive(Clone)]
pub struct Progress {
    client: Client,
    registration: Option<Arc<ProgressRegistration>>,
    token: Option<ProgressToken>,
    cancelled: Arc<AtomicBool>,
}

impl Progress {
    /// A progress token for work that reports nothing to the client.
    pub(crate) fn unreported(client: Client) -> Self {
        Progress {
            client,
            registration: None,
            token: None,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Whether the client cancelled the work.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Cancel the work as the client would, so it stops at its next check.
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// The flag the client's cancel sets, for work that checks it on a
    /// thread of its own, such as a build tool's run.
    pub(crate) fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    /// Whether `other` reports on the same work as this progress.
    pub(crate) fn is(&self, other: &Progress) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }

    /// Report `message` on the progress.
    pub fn report(&self, message: impl Into<String>, percentage: Option<u32>) {
        self.send(serde_json::to_value(WorkDoneProgressReport {
            cancellable: Some(true),
            message: Some(message.into()),
            percentage,
        }));
    }

    /// End the progress with `message`.
    pub fn end(&self, message: impl Into<String>) {
        let Some(registration) = &self.registration else {
            return;
        };
        let value = serde_json::to_value(WorkDoneProgressEnd {
            message: Some(message.into()),
        });
        let mut active = registration.active.lock();
        if *active {
            *active = false;
            registration.finish();
            self.notify(value);
        }
    }

    fn send(&self, value: serde_json::Result<serde_json::Value>) {
        let Some(registration) = &self.registration else {
            return;
        };
        let active = registration.active.lock();
        if *active {
            self.notify(value);
        }
    }

    fn notify(&self, value: serde_json::Result<serde_json::Value>) {
        if let (Some(token), Ok(value)) = (&self.token, value) {
            let _ = self.client.notify::<ProgressNotification>(ProgressParams {
                token: token.clone(),
                value,
            });
        }
    }
}

/// The client created progress `token`, so the work it names can start.
pub struct ProgressReady<W> {
    /// The progress to report on.
    pub progress: Progress,
    /// What to run.
    pub work: W,
}

/// Start work-done progress titled `title`, and emit `work` with it once
/// the client has created the token, or at once with a progress that
/// reports nothing when the client doesn't support work-done progress.
pub fn start_progress<W: Send + 'static>(state: &mut ServerState, title: &str, work: W) {
    let client = state.client.clone();
    let (name, mut progress) = state.window.reserve_progress(client.clone());
    if !state.window.progress_support {
        let _ = client.emit(ProgressReady { progress, work });
        return;
    }
    let token = ProgressToken::String(name);
    let title = title.to_owned();
    vlie_common::context::spawn(async move {
        let created = client
            .request::<WorkDoneProgressCreateRequest>(WorkDoneProgressCreateParams {
                token: token.clone(),
            })
            .await;
        // A client that refuses the token gets the work without progress.
        progress.token = created.ok().map(|_| token);
        progress.send(serde_json::to_value(WorkDoneProgressBegin {
            title,
            cancellable: Some(true),
            message: None,
            percentage: None,
        }));
        let _ = client.emit(ProgressReady { progress, work });
    });
}

/// Register the window handlers.
pub fn register(router: &mut Router<ServerState>) {
    router
        .notification::<SetTraceNotification>(|state, params| {
            state.window.trace.set(Trace::from_value(&params.value));
            ControlFlow::Continue(())
        })
        .notification::<WorkDoneProgressCancelNotification>(|state, params| {
            let name = match &params.token {
                ProgressToken::String(name) => name.clone(),
                ProgressToken::Int(n) => n.to_string(),
            };
            if let Some(flag) = state.window.progress.lock().get(&name) {
                flag.store(true, Ordering::SeqCst);
            }
            ControlFlow::Continue(())
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-9829: an event serializes to a name, counts, durations and the
    /// version, and nothing else.
    #[test]
    fn a_telemetry_event_holds_only_counts_durations_and_the_version() {
        let event = TelemetryEvent {
            event: "indexed",
            version: env!("CARGO_PKG_VERSION"),
            counts: BTreeMap::from([("files", 3)]),
            durations_ms: BTreeMap::from([("indexing", 12)]),
        };
        let value = serde_json::to_value(event).unwrap();
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["counts", "durations_ms", "event", "version"]);
    }

    #[test]
    fn completed_and_abandoned_progress_release_their_flags() {
        let state = ServerState::for_test();
        let mut window = Window::default();
        for _ in 0..100 {
            let (_, progress) = window.reserve_progress(state.client.clone());
            assert_eq!(window.progress.lock().len(), 1);
            let worker = progress.clone();
            progress.end("Done");
            assert!(window.progress.lock().is_empty());
            drop(worker);
        }
        let (_, silent) = window.reserve_progress(state.client.clone());
        window.cancel_progress();
        assert!(silent.is_cancelled());
        drop(silent);
        assert!(window.progress.lock().is_empty());
    }

    #[tokio::test]
    async fn a_finished_progress_cannot_report_from_a_stale_worker() {
        use crate::guard::tests::Wire;

        let (client, mut wire) = Wire::capture();
        let mut window = Window::default();
        let (name, mut progress) = window.reserve_progress(client.clone());
        progress.token = Some(ProgressToken::String(name.clone()));
        let worker = progress.clone();
        progress.send(serde_json::to_value(WorkDoneProgressBegin {
            title: "Indexing".to_owned(),
            cancellable: Some(true),
            message: None,
            percentage: None,
        }));
        worker.report("Scanning", Some(10));
        progress.end("Superseded");
        worker.report("Stale", Some(20));
        worker.end("Stale end");
        log_info(&client, "barrier");
        wire.until(|message| message["method"] == "window/logMessage")
            .await;
        let kinds: Vec<_> = wire
            .seen()
            .iter()
            .filter(|message| {
                message["method"] == "$/progress" && message["params"]["token"] == name
            })
            .map(|message| message["params"]["value"]["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["begin", "report", "end"]);
    }

    #[test]
    fn trace_values_map_to_levels() {
        assert_eq!(Trace::from_value(&TraceValue::Off), Trace::Off);
        assert_eq!(Trace::from_value(&TraceValue::Messages), Trace::Messages);
        assert_eq!(Trace::from_value(&TraceValue::Verbose), Trace::Verbose);
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use crate::guard::tests::Wire;
    use serde_json::json;

    #[tokio::test]
    async fn review_window_refused_progress_is_silent_and_telemetry_is_opt_in() {
        for telemetry in [false, true] {
            let mut wire = Wire::serve(|_| {});
            wire.initialize_with(
                json!({"processId": null, "rootUri": null, "trace": "messages",
                    "initializationOptions": {"telemetry": telemetry},
                    "capabilities": {"window": {"workDoneProgress": true}, "textDocument": {
                        "references": {"dynamicRegistration": true}
                    }}
                }),
            )
            .await;
            let create = wire
                .until(|message| message["method"] == "window/workDoneProgress/create")
                .await;
            let token = create["params"]["token"].clone();
            assert!(
                token
                    .as_str()
                    .is_some_and(|token| token.starts_with("vlie/"))
            );
            assert_eq!(create["params"], json!({"token": token}));
            wire.send(json!({"jsonrpc": "2.0", "id": create["id"],
                "error": {"code": -32603, "message": "declined"}}))
                .await;
            // Full-semantic references registration follows the indexing
            // telemetry in the writer turn, establishing an output barrier.
            let registered = wire
                .until(|message| message["method"] == "client/registerCapability")
                .await;
            assert!(
                registered["params"]["registrations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|registration| registration["method"] == "textDocument/references")
            );
            wire.send(json!({"jsonrpc": "2.0", "id": registered["id"], "result": null}))
                .await;
            assert!(
                !wire
                    .seen()
                    .iter()
                    .any(|message| message["method"] == "$/progress"
                        && message["params"]["token"] == token)
            );
            let events: Vec<_> = wire
                .seen()
                .iter()
                .filter(|message| message["method"] == "telemetry/event")
                .collect();
            assert_eq!(events.len(), usize::from(telemetry), "{events:?}");
            if let Some(event) = events.first() {
                let params = &event["params"];
                assert_eq!(params.as_object().unwrap().len(), 4);
                assert_eq!(params["event"], "indexed");
                assert_eq!(params["version"], env!("CARGO_PKG_VERSION"));
                assert!(params["counts"]["files"].is_u64());
                assert!(params["durations_ms"]["indexing"].is_u64());
                assert!(event.get("id").is_none());
            }
        }
    }

    #[tokio::test]
    async fn review_show_document_uses_focus_and_reports_client_failure() {
        let (client, mut wire) = Wire::capture();
        let uri = Uri("file:///workspace/pom.xml".to_owned());
        show_document(&client, uri.clone());
        let request = wire
            .until(|message| message["method"] == "window/showDocument")
            .await;
        assert_eq!(request["params"], json!({"uri": uri, "takeFocus": true}));
        wire.send(json!({"jsonrpc": "2.0", "id": request["id"], "result": {"success": false}}))
            .await;
        let warning = wire
            .until(|message| message["method"] == "window/logMessage")
            .await;
        assert_eq!(warning["params"]["type"], 2);
        assert!(
            warning["params"]["message"]
                .as_str()
                .unwrap()
                .contains("didn't show a document")
        );
    }

    #[tokio::test]
    async fn review_set_trace_updates_message_and_verbose_delivery() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
        use serde_json::Value;

        enum TraceProbe {}
        impl Request for TraceProbe {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/traceProbe");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        let mut wire = Wire::serve(|router| {
            router.request::<TraceProbe, _>(|state, _| {
                trace(state, "trace probe", || "verbose detail".to_owned());
                log_debug(state, "debug probe");
                log_info(&state.client, "trace barrier");
                std::future::ready(Ok(Value::Null))
            });
        });
        wire.initialize().await;
        for (index, level) in ["off", "messages", "verbose", "off"]
            .into_iter()
            .enumerate()
        {
            wire.notify("$/setTrace", json!({"value": level})).await;
            let id = (index as i64) + 1;
            wire.send_request(id, "test/traceProbe", Value::Null).await;
            wire.until(|message| {
                message["method"] == "window/logMessage"
                    && message["params"]["message"] == "trace barrier"
            })
            .await;
            assert_eq!(wire.response(id).await["result"], Value::Null);
            let trace = wire.seen().iter().find(|message| {
                message["method"] == "$/logTrace" && message["params"]["message"] == "trace probe"
            });
            let debug = wire.seen().iter().find(|message| {
                message["method"] == "window/logMessage"
                    && message["params"]["message"] == "debug probe"
            });
            assert_eq!(trace.is_some(), level != "off");
            assert_eq!(debug.is_some(), level != "off");
            if let Some(trace) = trace {
                assert_eq!(
                    trace["params"].get("verbose"),
                    (level == "verbose").then_some(&json!("verbose detail"))
                );
            }
            if let Some(debug) = debug {
                assert_eq!(debug["params"]["type"], 5);
            }
            wire.forget_seen();
        }
    }
}
