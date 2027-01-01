// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's log, sent to each session's trace (ADR-0469, SPC-0264).
//!
//! The engine installs one `tracing` subscriber that writes to stderr and
//! carries [`ClientLog`], which sends every event the subscriber's filter
//! keeps to the session it belongs to as `$/logTrace`, at the trace level that
//! session's client set (REQ-9956, REQ-9821). A daemon serves several
//! sessions, each on threads that work in the context of its [`Scope`], and an
//! event from such a thread reaches that session alone. An event raised in no
//! scope, as by the writer of the stub cache the sessions share, names no
//! session's work, so it stays in the process's log.
//! [`log_panics`] puts each panic in the same log, as it starts (REQ-8311). A
//! warning or error is sent typed through
//! `window/logMessage` instead, and stays out of stderr and the trace
//! while a client is attached, so the client shows it once.
//!
//! A daemon also keeps a few records in its own log whatever the filter says
//! ([`RECORD_TARGET`]), such as a session's panic, named by the workspace and
//! the request ([`record_panics`]). They never carry a panic's message, which
//! may quote source text.

use std::any::Any;
use std::cell::Cell;
use std::fmt::Write as _;
use std::panic::Location;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use gen_lsp_types::{
    LogMessageNotification, LogMessageParams, LogTraceNotification, LogTraceParams, MessageType,
};
use parking_lot::Mutex;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer;

mod scope;

pub use self::scope::{
    ProcessLog, RECORD_TARGET, Scope, Stderr, record_panics, set_process_log, set_process_origin,
};
pub use self::scope::{record_panic, report_workspaces};
use crate::bridge::Client;
use crate::window_log::{SharedTrace, Trace};

/// One session the log reaches.
struct Session {
    client: Client,
    trace: SharedTrace,
    /// The scope of the thread that attached it.
    scope: Option<Scope>,
}

impl Session {
    /// Whether an event of the thread that asks belongs in this session's
    /// log. An event raised outside every scope is no scoped session's.
    fn hears_this_thread(&self) -> bool {
        match (&self.scope, Scope::current()) {
            (Some(own), Some(current)) => own.is(&current),
            (None, None) => true,
            _ => false,
        }
    }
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
pub fn attach(client: Client, trace: SharedTrace) -> Attached {
    SESSIONS.lock().push(Session {
        client,
        trace: trace.clone(),
        scope: Scope::current(),
    });
    Attached(trace)
}

/// A session's place in the log, which it gives up when this drops.
pub struct Attached(SharedTrace);

impl Drop for Attached {
    fn drop(&mut self) {
        SESSIONS.lock().retain(|session| !session.trace.is(&self.0));
    }
}

/// The target of a panic's event, which stays on stderr and the trace so a
/// crash log is complete even when the main loop can't send.
const PANIC_TARGET: &str = "vlie_lsp::panic";

/// Whether the calling thread works for no session.
#[must_use]
pub fn is_unscoped() -> bool {
    Scope::current().is_none()
}

/// Whether `metadata` is a panic's event of no session, whose message a
/// daemon's log leaves out.
#[must_use]
pub fn is_unscoped_panic(metadata: &tracing::Metadata<'_>) -> bool {
    metadata.target() == PANIC_TARGET && is_unscoped()
}

/// The target of the daemon's own events, which are no session's: they stay
/// in the daemon's log.
pub const DAEMON_TARGET: &str = "vlied::daemon";

/// Whether `target` is of the events the transport logs each message under.
fn is_wire(target: &str) -> bool {
    target.starts_with("async_lsp") || target == crate::transport::WIRE_TARGET
}

/// The `window/logMessage` type the log layer sends `metadata`'s event as,
/// or `None` for an event that stays on stderr and the trace: below
/// warning, the transport's own, a panic's and the daemon's.
fn typed_kind(metadata: &tracing::Metadata<'_>) -> Option<MessageType> {
    let target = metadata.target();
    if is_wire(target)
        || target == PANIC_TARGET
        || target == DAEMON_TARGET
        || target == RECORD_TARGET
    {
        return None;
    }
    match *metadata.level() {
        tracing::Level::ERROR => Some(MessageType::Error),
        tracing::Level::WARN => Some(MessageType::Warning),
        _ => None,
    }
}

/// Whether an event goes to the attached client as a typed
/// `window/logMessage`, which shows it at its own severity, so the stderr
/// log and `$/logTrace` leave it out. It depends on the sessions attached
/// now, so a layer that asks needs a dynamic filter. Stderr carries the
/// event when no session is attached, and the sender writes it there
/// itself when a send fails.
pub fn sent_typed(metadata: &tracing::Metadata<'_>) -> bool {
    (metadata.target() == crate::window_log::CLIENT_LOG_TARGET || typed_kind(metadata).is_some())
        && SESSIONS.lock().iter().any(Session::hears_this_thread)
}

// The engine chooses its process format once, before installing its subscriber.
// Scoped client sessions in a foreground daemon keep their own human format.
static JSON_FALLBACK: AtomicBool = AtomicBool::new(false);

/// Select JSON for failed client deliveries in the unscoped process log.
pub fn enable_json_fallback() {
    JSON_FALLBACK.store(true, Ordering::Relaxed);
}

/// The original details and human rendering of a failed client delivery.
pub struct FallbackRecord<'a> {
    pub level: tracing::Level,
    pub target: &'a str,
    pub message: &'a str,
    pub human: std::fmt::Arguments<'a>,
}

/// Write a failed client delivery to stderr, even while inside the subscriber.
/// A nested tracing event would reenter the subscriber or be suppressed.
pub fn write_stderr(record: &FallbackRecord<'_>) {
    let FallbackRecord {
        level,
        target,
        message,
        human,
    } = record;
    use std::io::Write as _;
    let line = if JSON_FALLBACK.load(Ordering::Relaxed) && is_unscoped() {
        let record = serde_json::json!({
            "level": level.as_str(),
            "target": target,
            "fields": { "message": message },
        });
        format!("{record}\n")
    } else {
        format!("{human}\n")
    };
    // One write per line, so lines of two threads don't mix.
    drop(Stderr.write_all(line.as_bytes()));
}

/// The `tracing` layer that sends each event to the trace of its session.
#[derive(Copy, Clone, Debug, Default)]
pub struct ClientLog;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for ClientLog {
    fn on_event(&self, event: &tracing::Event<'_>, _: layer::Context<'_, S>) {
        // The transport logs every message it reads and writes; sent to the
        // client, each `$/logTrace` would be logged as written and sent
        // again without end, and the client has its own protocol trace.
        let metadata = event.metadata();
        if is_wire(metadata.target())
            || metadata.target() == crate::window_log::CLIENT_LOG_TARGET
            || metadata.target() == DAEMON_TARGET
            || metadata.target() == RECORD_TARGET
        {
            // The transport's events would re-log themselves without end,
            // and the window functions send theirs typed.
            return;
        }
        if SENDING.with(|sending| sending.replace(true)) {
            return;
        }
        let _sending = Sending;
        let kind = typed_kind(metadata);
        // Keep only owned handles while formatting or sending. A fallback
        // stderr sink may block, and must not hold up other sessions.
        let sessions: Vec<_> = SESSIONS
            .lock()
            .iter()
            .filter(|session| session.hears_this_thread())
            .filter(|session| kind.is_some() || session.trace.get() != Trace::Off)
            .map(|session| (session.client.clone(), session.trace.clone()))
            .collect();
        if sessions.is_empty() {
            return;
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        let mut disconnected = Vec::new();
        if let Some(kind) = kind {
            let message = format!("{}{}", fields.message, fields.rest);
            for (client, trace) in &sessions {
                if client
                    .notify::<LogMessageNotification>(LogMessageParams {
                        kind,
                        message: message.clone(),
                    })
                    .is_err()
                {
                    disconnected.push(trace);
                }
            }
            if disconnected.len() == sessions.len() {
                write_stderr(&FallbackRecord {
                    level: *metadata.level(),
                    target: metadata.target(),
                    message: &message,
                    human: format_args!("{} {message}", metadata.level()),
                });
            }
        } else {
            let message = format!("{} {}", metadata.level(), fields.message);
            let verbose = format!("{}{}", metadata.target(), fields.rest);
            for (client, trace) in &sessions {
                let verbose = match trace.get() {
                    Trace::Off => continue,
                    Trace::Messages => None,
                    Trace::Verbose => Some(verbose.clone()),
                };
                if client
                    .notify::<LogTraceNotification>(LogTraceParams {
                        message: message.clone(),
                        verbose,
                    })
                    .is_err()
                {
                    disconnected.push(trace);
                }
            }
        }
        if !disconnected.is_empty() {
            SESSIONS
                .lock()
                .retain(|session| !disconnected.iter().any(|trace| session.trace.is(trace)));
        }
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
            tracing::error!(target: PANIC_TARGET, "{line}");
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
    use std::io;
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
        let client = Client::closed(Arc::new(CapabilityFilter::new()));
        let trace = SharedTrace::default();
        let guard = attach(client, trace.clone());
        assert!(attached(&trace));
        drop(guard);
        assert!(!attached(&trace));
    }

    /// A session's stderr that keeps what it is sent.
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn fallback_stderr_does_not_hold_the_session_registry() {
        use tracing_subscriber::layer::SubscriberExt;

        struct CheckRegistry;
        impl io::Write for CheckRegistry {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                assert!(
                    SESSIONS
                        .try_lock_for(std::time::Duration::from_secs(5))
                        .is_some()
                );
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let _entered = Scope::new(CheckRegistry).context().enter();
        let client = Client::closed(Arc::new(CapabilityFilter::new()));
        let _attached = attach(client, SharedTrace::default());
        let subscriber = tracing_subscriber::registry().with(ClientLog);
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("fallback");
        });
    }

    /// REQ-9956: with two sessions in one process, an event of one session's
    /// thread is sent to that session, and written to its stderr when it has
    /// gone. An event of the daemon is sent to neither.
    #[test]
    fn an_event_reaches_only_the_session_of_its_thread() {
        use tracing_subscriber::layer::SubscriberExt;

        let session = |sink: &Sink| {
            let scope = Scope::new(sink.clone());
            let trace = SharedTrace::default();
            let entered = scope.context().enter();
            // A closed client takes no event, so one sent to it ends its
            // session's place in the log.
            let client = Client::closed(Arc::new(CapabilityFilter::new()));
            let guard = attach(client, trace.clone());
            drop(entered);
            (scope, trace, guard)
        };
        let (one_stderr, other_stderr) = (Sink::default(), Sink::default());
        let (one, one_trace, _one) = session(&one_stderr);
        let (_, other_trace, _other) = session(&other_stderr);

        let subscriber = tracing_subscriber::registry().with(ClientLog);
        tracing::subscriber::with_default(subscriber, || {
            let _entered = one.context().enter();
            tracing::warn!(target: DAEMON_TARGET, "a client connected");
            assert!(attached(&one_trace), "the daemon's event was sent");
            tracing::warn!("a session's own");
        });
        assert!(!attached(&one_trace), "the event wasn't sent");
        assert!(attached(&other_trace), "another session's event was sent");
        assert_eq!(*one_stderr.0.lock(), b"WARN a session's own\n");
        assert!(other_stderr.0.lock().is_empty());
    }
}
