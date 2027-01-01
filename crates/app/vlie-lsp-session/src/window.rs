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
//! REQ-9829), because `TelemetryEvent` has no field for anything else.

pub mod build_sync;

use std::ops::ControlFlow;
use std::path::PathBuf;

use crate::router::Router;
use crate::server::ServerState;
use crate::sync::FirstSyncAccepted;
use gen_lsp_types::{SetTraceNotification, WorkDoneProgressCancelNotification};
use vlie_lsp_delivery::window as delivery_window;
use vlie_lsp_delivery::window::TelemetryEvent;

pub use vlie_lsp_protocol::window_log::{
    CLIENT_LOG_TARGET, SharedTrace, Trace, log_error, log_info, log_warning, send_log, show_error,
    show_warning,
};

/// Log detail while the client traces.
pub fn log_debug(state: &ServerState, message: impl Into<String>) {
    delivery_window::log_debug(&state.window, &state.client, message);
}

/// Show one notice until its condition clears.
pub fn show_once(state: &mut ServerState, key: &str, message: impl Into<String>) {
    delivery_window::show_once(&mut state.window, &state.client, key, message);
}

/// Clear the condition so it can be shown if it recurs.
pub fn clear_condition(state: &mut ServerState, key: &str) {
    delivery_window::clear_condition(&mut state.window, key);
}

/// Emit trace details as configured by the client.
pub fn trace(state: &ServerState, message: impl Into<String>, verbose: impl FnOnce() -> String) {
    delivery_window::trace(&state.window, &state.client, message, verbose);
}

/// Send a telemetry event if enabled.
pub fn telemetry(state: &ServerState, event: TelemetryEvent) {
    delivery_window::telemetry(&state.window, &state.client, event);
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
    delivery_window::prompt_sync(&state.client, message, accepted);
}

/// Reserve and start progress for a session job.
pub fn start_progress<W: Send + 'static>(state: &mut ServerState, title: &str, work: W) {
    delivery_window::start_progress(&mut state.window, &state.client, title, work);
}

/// Register the window handlers.
pub fn register(router: &mut Router<ServerState>) {
    build_sync::register(router);
    router
        .notification::<SetTraceNotification>(|state, params| {
            state.window.set_trace(&params.value);
            ControlFlow::Continue(())
        })
        .notification::<WorkDoneProgressCancelNotification>(|state, params| {
            state.window.cancel_token(&params.token);
            ControlFlow::Continue(())
        });
}
