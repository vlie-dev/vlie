// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Client-directed window log/message notifications and shared trace level
//! (`ADR-0444`, `SPC-0264`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use gen_lsp_types::{
    LogMessageNotification, LogMessageParams, MessageType, ShowMessageNotification,
    ShowMessageParams, TraceValue,
};

use crate::bridge::Client;

/// The target of an event the server sends the client itself, typed with
/// its severity, through `window/logMessage` (and `window/showMessage`).
/// While a session is attached, the stderr log and `$/logTrace` leave such
/// an event out, so the client sees it once (REQ-0932, REQ-9822).
pub const CLIENT_LOG_TARGET: &str = "vlie_lsp::window::client";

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
    /// Converts a protocol [`TraceValue`] to [`Trace`].
    pub fn from_value(value: &TraceValue) -> Trace {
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
    pub fn is(&self, other: &SharedTrace) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Updates the shared trace level.
    pub fn set(&self, trace: Trace) {
        let level = match trace {
            Trace::Off => 0,
            Trace::Messages => 1,
            Trace::Verbose => 2,
        };
        self.0.store(level, Ordering::Relaxed);
    }
}

/// Send `message` to the client's log through `window/logMessage`, and to
/// stderr when the client can't take it, so the event is never lost.
pub fn send_log(client: &Client, kind: MessageType, message: &str) {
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

/// Show a warning to the user through `window/showMessage`.
pub fn show_warning(client: &Client, message: impl Into<String>) {
    let message = message.into();
    tracing::warn!(target: CLIENT_LOG_TARGET, "{message}");
    send_log(client, MessageType::Warning, &message);
    let _ = client.notify::<ShowMessageNotification>(ShowMessageParams {
        kind: MessageType::Warning,
        message,
    });
}

/// Report a failure the server recovered from that the user must know of at
/// once: in the client's log (REQ-9822) and through `window/showMessage`.
pub fn show_error(client: &Client, message: impl Into<String>) {
    let message = message.into();
    log_error(client, message.clone());
    let _ = client.notify::<ShowMessageNotification>(ShowMessageParams {
        kind: MessageType::Error,
        message,
    });
}
