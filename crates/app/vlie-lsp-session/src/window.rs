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

pub mod build_sync;

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gen_lsp_types::{
    LogMessageNotification, LogMessageParams, LogTraceNotification, LogTraceParams,
    MessageActionItem, MessageType, ProgressNotification, ProgressParams, ProgressToken,
    SetTraceNotification, ShowDocumentParams, ShowDocumentRequest, ShowMessageRequest,
    ShowMessageRequestParams, TelemetryEventNotification, TraceValue, Uri, WorkDoneProgressBegin,
    WorkDoneProgressCancelNotification, WorkDoneProgressCreateParams,
    WorkDoneProgressCreateRequest, WorkDoneProgressEnd, WorkDoneProgressReport,
};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde::Serialize;

use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;
use crate::sync::FirstSyncAccepted;

pub use vlie_lsp_protocol::window_log::{
    CLIENT_LOG_TARGET, SharedTrace, Trace, log_error, log_info, log_warning, send_log, show_error,
    show_warning,
};

/// What the server keeps about the window channels.
#[derive(Default)]
pub struct Window {
    trace: SharedTrace,
    telemetry: bool,
    progress_support: bool,
    /// Conditions shown to the user and not cleared since.
    shown: FxHashMap<String, u64>,
    next_notice: u64,
    /// Cancellation flags of the work-done progress the server started.
    progress: Arc<Mutex<ProgressFlags>>,
    next_token: u64,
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
    /// Number of active progress registrations.
    pub fn active_progress_count(&self) -> usize {
        self.progress.lock().len()
    }

    /// Cancel the work of every progress, as the client could.
    pub fn cancel_progress(&self) {
        for cancelled in self.progress.lock().values() {
            cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// Reserve a progress token and its cancellation registration.
    pub fn reserve_progress(&mut self, client: Client) -> (String, Progress) {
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
    pub fn telemetry_enabled(&self) -> bool {
        self.telemetry
    }

    /// The trace level in force.
    pub fn trace(&self) -> Trace {
        self.trace.get()
    }

    /// The trace level as the log layer shares it.
    pub fn shared_trace(&self) -> SharedTrace {
        self.trace.clone()
    }

    /// Record a new notice and return its identity for matching late answers.
    pub fn show_once(&mut self, key: &str) -> Option<u64> {
        if self.shown.contains_key(key) {
            return None;
        }
        self.next_notice += 1;
        self.shown.insert(key.to_owned(), self.next_notice);
        Some(self.next_notice)
    }

    /// The identity of the notice currently active for a condition.
    pub fn shown(&self, key: &str) -> Option<u64> {
        self.shown.get(key).copied()
    }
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
    vlie_runtime::context::spawn(async move {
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

/// Ask whether to sync the never-synced folder `root` (REQ-9953).
pub fn ask_to_first_sync(state: &ServerState, root: PathBuf) {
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
    vlie_runtime::context::spawn(async move {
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
    /// Begin reporting after the client accepted the reserved token.
    pub fn begin(&mut self, token: Option<ProgressToken>, title: String) {
        self.token = token;
        self.send(serde_json::to_value(WorkDoneProgressBegin {
            title,
            cancellable: Some(true),
            message: None,
            percentage: None,
        }));
    }

    /// A progress token for work that reports nothing to the client.
    pub fn unreported(client: Client) -> Self {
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
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// The flag the client's cancel sets, for work that checks it on a
    /// thread of its own, such as a build tool's run.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    /// Whether `other` reports on the same work as this progress.
    pub fn is(&self, other: &Progress) -> bool {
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
    vlie_runtime::context::spawn(async move {
        let created = client
            .request::<WorkDoneProgressCreateRequest>(WorkDoneProgressCreateParams {
                token: token.clone(),
            })
            .await;
        // A client that refuses the token gets the work without progress.
        progress.begin(created.ok().map(|_| token), title);
        let _ = client.emit(ProgressReady { progress, work });
    });
}

/// Register the window handlers.
pub fn register(router: &mut Router<ServerState>) {
    build_sync::register(router);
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
