// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's log, sent to each session's trace (ADR-0469, SPC-0264).
//!
//! `vlie lsp` installs one `tracing` subscriber that writes to stderr and
//! carries [`ClientLog`], which sends every event the subscriber's filter
//! keeps to each live session as `$/logTrace`, at the trace level that
//! session's client set (REQ-9956, REQ-9821). A process serves one session,
//! but the sessions are a list, so an in-process test that runs several
//! gets its own events. [`log_panics`] puts each panic in the same log, as
//! it starts (REQ-8311). An event also sent typed through `window/logMessage`
//! stays out of stderr and the trace, so the client shows it once.

use std::any::Any;
use std::cell::Cell;
use std::fmt::Write as _;
use std::panic::Location;
use std::sync::Once;

use gen_lsp_types::{LogTraceNotification, LogTraceParams};
use parking_lot::Mutex;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::Context;

use crate::bridge::Client;
use crate::window::{SharedTrace, Trace};

/// One session the log reaches.
struct Session {
    client: Client,
    trace: SharedTrace,
}

static SESSIONS: Mutex<Vec<Session>> = Mutex::new(Vec::new());

thread_local! {
    /// Whether this thread is sending a log event, so an event the send
    /// itself raises is dropped and can't recurse.
    static SENDING: Cell<bool> = const { Cell::new(false) };
}

/// Send the log to the session that talks through `client`, at the level
/// `trace` holds. The session leaves the list when the returned guard
/// drops, with the session's state, or at the first event its client can
/// no longer take.
pub(crate) fn attach(client: Client, trace: SharedTrace) -> Attached {
    SESSIONS.lock().push(Session {
        client,
        trace: trace.clone(),
    });
    Attached(trace)
}

/// A session's place in the log, which it gives up when this drops.
pub(crate) struct Attached(SharedTrace);

impl Drop for Attached {
    fn drop(&mut self) {
        SESSIONS.lock().retain(|session| !session.trace.is(&self.0));
    }
}

/// Whether an event's typed `window/logMessage` or `window/showMessage`
/// reaches a client, so the stderr log and `$/logTrace` need not repeat it.
/// Stderr keeps the event when no session is attached to receive it.
pub fn sent_typed(metadata: &tracing::Metadata<'_>) -> bool {
    metadata.target() == crate::window::CLIENT_LOG_TARGET && !SESSIONS.lock().is_empty()
}

/// The `tracing` layer that sends each event to every session's trace.
#[derive(Copy, Clone, Debug, Default)]
pub struct ClientLog;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for ClientLog {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        // The transport logs every message it reads and writes; sent to the
        // client, each `$/logTrace` would be logged as written and sent
        // again without end, and the client has its own protocol trace.
        if event.metadata().target().starts_with("async_lsp") || sent_typed(event.metadata()) {
            return;
        }
        if SENDING.with(|sending| sending.replace(true)) {
            return;
        }
        let _sending = Sending;
        let mut sessions = SESSIONS.lock();
        // No session wants the event, so it isn't formatted.
        if sessions
            .iter()
            .all(|session| session.trace.get() == Trace::Off)
        {
            return;
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        let metadata = event.metadata();
        let message = format!("{} {}", metadata.level(), fields.message);
        let verbose = format!("{}{}", metadata.target(), fields.rest);
        sessions.retain(|session| {
            let verbose = match session.trace.get() {
                Trace::Off => return true,
                Trace::Messages => None,
                Trace::Verbose => Some(verbose.clone()),
            };
            session
                .client
                .notify::<LogTraceNotification>(LogTraceParams {
                    message: message.clone(),
                    verbose,
                })
                .is_ok()
        });
    }
}

/// Log every panic of this process from now on, once, with its message and
/// location, installing the hook once per process (REQ-8311).
///
/// The hook runs where the panic starts, before Salsa propagates it to a
/// query that waited on it or to a later execution of the cycle head it
/// poisoned, which unwind with `resume_unwind` and run no hook; so the
/// panic is logged once, and the requests that fail on it later name the
/// propagation alone. A Salsa cancellation is no panic and isn't logged.
/// Without a global subscriber, as in a test, the hook that was installed
/// prints the panic too.
pub fn log_panics() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let Some(line) = panic_line(info.payload(), info.location()) else {
                return;
            };
            tracing::error!("{line}");
            if !tracing::dispatcher::has_been_set() {
                previous(info);
            }
        }));
    });
}

/// The log line for a panic that carried `payload` and started at
/// `location`, or `None` for a Salsa cancellation.
fn panic_line(payload: &(dyn Any + Send), location: Option<&Location<'_>>) -> Option<String> {
    if payload.is::<salsa::Cancelled>() {
        return None;
    }
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("unnamed");
    let message = crate::panic_message(payload);
    Some(match location {
        Some(location) => format!("thread '{name}' panicked at {location}: {message}"),
        None => format!("thread '{name}' panicked: {message}"),
    })
}

/// Clears [`SENDING`] when the send ends, however it ends.
struct Sending;

impl Drop for Sending {
    fn drop(&mut self) {
        SENDING.with(|sending| sending.set(false));
    }
}

/// An event's message, and its other fields as ` name=value` pairs.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.rest, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::capabilities::CapabilityFilter;

    fn attached(trace: &SharedTrace) -> bool {
        SESSIONS
            .lock()
            .iter()
            .any(|session| session.trace.is(trace))
    }

    /// A session that traces nothing is never sent an event, so it leaves
    /// the log when its state drops, not at a failed send.
    #[test]
    fn a_session_leaves_the_log_when_it_ends() {
        let client = Client::new(
            async_lsp::ClientSocket::new_closed(),
            Arc::new(CapabilityFilter::new()),
        );
        let trace = SharedTrace::default();
        let guard = attach(client, trace.clone());
        assert!(attached(&trace));
        drop(guard);
        assert!(!attached(&trace));
    }

    /// The messages of the events a subscriber is given.
    struct Collect(Arc<Mutex<Vec<String>>>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Collect {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            let mut fields = Fields::default();
            event.record(&mut fields);
            self.0.lock().push(fields.message);
        }
    }

    /// REQ-0932: an event sent typed through `window/logMessage` is kept
    /// off stderr while a session is attached and written there otherwise;
    /// an event of any other target is always written.
    #[test]
    fn a_typed_event_is_written_to_stderr_only_without_a_session() {
        use tracing_subscriber::Layer as _;
        use tracing_subscriber::layer::SubscriberExt;

        let written = |lines: &Arc<Mutex<Vec<String>>>| {
            lines.lock().clear();
            let stderr = Collect(lines.clone()).with_filter(tracing_subscriber::filter::filter_fn(
                |metadata| !sent_typed(metadata),
            ));
            tracing::subscriber::with_default(tracing_subscriber::registry().with(stderr), || {
                tracing::warn!(target: crate::window::CLIENT_LOG_TARGET, "typed");
                tracing::warn!("plain");
            });
            lines.lock().clone()
        };
        let lines = Arc::new(Mutex::new(Vec::new()));
        assert_eq!(written(&lines), ["typed", "plain"]);

        let client = Client::new(
            async_lsp::ClientSocket::new_closed(),
            Arc::new(CapabilityFilter::new()),
        );
        let guard = attach(client, SharedTrace::default());
        assert_eq!(written(&lines), ["plain"]);
        drop(guard);
        assert_eq!(written(&lines), ["typed", "plain"]);
    }

    /// REQ-8311: a panic is logged once, with its message and location, as
    /// it starts, and a Salsa cancellation unwinding through a query isn't
    /// logged as a panic.
    #[test]
    fn a_panic_is_logged_once_with_its_message_and_location() {
        use tracing_subscriber::layer::SubscriberExt;

        log_panics();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(Collect(lines.clone()));
        let line = tracing::subscriber::with_default(subscriber, || {
            let line = line!() + 1;
            let _ = std::panic::catch_unwind(|| panic!("a query broke"));
            let _ =
                std::panic::catch_unwind(|| std::panic::panic_any(salsa::Cancelled::PendingWrite));
            let _ = std::panic::catch_unwind(|| {
                std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
            });
            line
        });
        let lines = lines.lock();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains(&format!("panicked at {}:{line}:", file!())));
        assert!(lines[0].ends_with(": a query broke"));
    }
}
