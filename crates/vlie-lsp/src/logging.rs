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
use std::io;
use std::panic::Location;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Once;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use gen_lsp_types::{
    LogMessageNotification, LogMessageParams, LogTraceNotification, LogTraceParams, MessageType,
};
use parking_lot::Mutex;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer;
use vlie_common::context::Context;

use crate::bridge::Client;
use crate::window::{SharedTrace, Trace};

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

/// Which session of a process the work on a thread belongs to, and where that
/// session's stderr lines go. A process that serves one session needs none.
///
/// It is the thread's [`Context`], so work the session hands to other threads
/// stays its own.
#[derive(Clone)]
pub struct Scope(Arc<ScopedStderr>);

struct ScopedStderr {
    writer: Mutex<Box<dyn io::Write + Send>>,
    command: bool,
    origin: Origin,
    request_id: Option<Arc<str>>,
}

/// What the work of a session is for, as its records name it.
struct Origin {
    request: &'static str,
    workspaces: Mutex<Vec<PathBuf>>,
}

impl Origin {
    fn new(request: &'static str, workspaces: Vec<PathBuf>) -> Self {
        Self {
            request,
            workspaces: Mutex::new(workspaces),
        }
    }
}

/// The origin of a process that serves one session and has no scope.
static PROCESS_ORIGIN: OnceLock<Origin> = OnceLock::new();

/// Name what this process serves, as a daemon's worker does.
pub fn set_process_origin(request: &'static str, workspace: PathBuf) {
    // A process is started for one call, so the first name stands.
    drop(PROCESS_ORIGIN.set(Origin::new(request, vec![workspace])));
}

/// Calls `use_origin` with the origin of the calling thread's work.
fn with_origin<R>(use_origin: impl FnOnce(Option<&Origin>) -> R) -> R {
    match Scope::current() {
        Some(scope) => use_origin(Some(&scope.0.origin)),
        None => use_origin(PROCESS_ORIGIN.get()),
    }
}

/// Take `roots` as the workspaces of the calling thread's session.
pub(crate) fn report_workspaces(roots: &[PathBuf]) {
    with_origin(|origin| {
        if let Some(origin) = origin {
            *origin.workspaces.lock() = roots.to_vec();
        }
    });
}

/// The target of the events a daemon's log keeps whatever the filter says,
/// and that go nowhere else.
pub const RECORD_TARGET: &str = "vlied::daemon::record";

/// Record a panic of the calling thread's work, as the handler of `method`
/// or at `location`, without its message.
pub(crate) fn record_panic(method: Option<&str>, location: Option<&Location<'_>>) {
    with_origin(|origin| {
        let workspace = origin.map(|origin| {
            let roots = origin.workspaces.lock();
            let roots: Vec<_> = roots
                .iter()
                .map(|root| root.display().to_string())
                .collect();
            roots.join(", ")
        });
        let workspace = workspace.as_deref().filter(|roots| !roots.is_empty());
        let request = method.or(origin.map(|origin| origin.request));
        let location = location.map(ToString::to_string);
        tracing::error!(
            target: RECORD_TARGET,
            workspace = workspace.unwrap_or("none"),
            request = request.unwrap_or("none"),
            location = location.as_deref().unwrap_or("unknown"),
            "a panic"
        );
    });
}

/// Record every panic of this process from now on with the workspace and the
/// request it happened in, then run the hook installed before. A daemon and
/// its workers call this once, after [`log_panics`] if they serve sessions.
pub fn record_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !info.payload().is::<salsa::Cancelled>() {
            record_panic(None, info.location());
        }
        previous(info);
    }));
}

/// The process-wide log: the sink [`set_process_log`] installed, or stderr.
#[derive(Copy, Clone, Debug)]
pub struct ProcessLog;

static PROCESS_LOG: OnceLock<Mutex<Box<dyn io::Write + Send>>> = OnceLock::new();

/// Send what belongs to no session to `log` in place of stderr.
pub fn set_process_log(log: impl io::Write + Send + 'static) {
    // One process has one log, so the first stands.
    drop(PROCESS_LOG.set(Mutex::new(Box::new(log))));
}

impl io::Write for ProcessLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match PROCESS_LOG.get() {
            Some(log) => log.lock().write(bytes),
            None => io::stderr().write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match PROCESS_LOG.get() {
            Some(log) => log.lock().flush(),
            None => io::stderr().flush(),
        }
    }
}

impl Scope {
    /// A new session's scope, whose log lines go to `stderr` in place of the
    /// process's.
    pub fn new(stderr: impl io::Write + Send + 'static) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: false,
            origin: Origin::new("lsp", Vec::new()),
            request_id: None,
        }))
    }

    /// A new session's scope carrying the daemon request's correlation ID.
    pub fn with_request_id(
        stderr: impl io::Write + Send + 'static,
        request_id: impl Into<Arc<str>>,
    ) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: false,
            origin: Origin::new("lsp", Vec::new()),
            request_id: Some(request_id.into()),
        }))
    }

    /// A finite CLI call uses its own stderr and the CLI's reporting filter.
    pub fn for_command(
        stderr: impl io::Write + Send + 'static,
        request: &'static str,
        workspace: PathBuf,
    ) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: true,
            origin: Origin::new(request, vec![workspace]),
            request_id: None,
        }))
    }

    /// A finite CLI call scope carrying the daemon request's correlation ID.
    pub fn for_command_with_request_id(
        stderr: impl io::Write + Send + 'static,
        request: &'static str,
        workspace: PathBuf,
        request_id: impl Into<Arc<str>>,
    ) -> Self {
        Self(Arc::new(ScopedStderr {
            writer: Mutex::new(Box::new(stderr)),
            command: true,
            origin: Origin::new(request, vec![workspace]),
            request_id: Some(request_id.into()),
        }))
    }

    /// Whether this thread works for a finite CLI command.
    pub fn is_command() -> bool {
        Self::current().is_some_and(|scope| scope.0.command)
    }

    /// The daemon request correlation ID of the calling thread's session, if any.
    #[must_use]
    pub fn current_request_id() -> Option<Arc<str>> {
        Self::current().and_then(|scope| scope.0.request_id.clone())
    }

    /// The scope of the calling thread.
    fn current() -> Option<Self> {
        vlie_common::context::current()?.get().map(Self)
    }

    /// Whether both are the scope of one session.
    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The context of the threads that work for this session.
    #[must_use]
    pub fn context(&self) -> Context {
        Context::new(Arc::clone(&self.0))
    }
}

/// The stderr of the session the calling thread works for, or the process's
/// for a thread without one.
#[derive(Copy, Clone, Debug)]
pub struct Stderr;

impl io::Write for Stderr {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match Scope::current() {
            Some(scope) => scope.0.writer.lock().write(bytes),
            None => ProcessLog.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match Scope::current() {
            Some(scope) => scope.0.writer.lock().flush(),
            None => ProcessLog.flush(),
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
pub(crate) fn attach(client: Client, trace: SharedTrace) -> Attached {
    SESSIONS.lock().push(Session {
        client,
        trace: trace.clone(),
        scope: Scope::current(),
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

/// The `window/logMessage` type the log layer sends `metadata`'s event as,
/// or `None` for an event that stays on stderr and the trace: below
/// warning, the transport's own, a panic's and the daemon's.
fn typed_kind(metadata: &tracing::Metadata<'_>) -> Option<MessageType> {
    let target = metadata.target();
    if target.starts_with("async_lsp")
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
    (metadata.target() == crate::window::CLIENT_LOG_TARGET || typed_kind(metadata).is_some())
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
pub(crate) struct FallbackRecord<'a> {
    pub level: tracing::Level,
    pub target: &'a str,
    pub message: &'a str,
    pub human: std::fmt::Arguments<'a>,
}

/// Write a failed client delivery to stderr, even while inside the subscriber.
/// A nested tracing event would reenter the subscriber or be suppressed.
pub(crate) fn write_stderr(record: &FallbackRecord<'_>) {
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
        if metadata.target().starts_with("async_lsp")
            || metadata.target() == crate::window::CLIENT_LOG_TARGET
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
        fn on_event(&self, event: &tracing::Event<'_>, _: layer::Context<'_, S>) {
            let mut fields = Fields::default();
            event.record(&mut fields);
            self.0.lock().push(fields.message);
        }
    }

    /// REQ-0932: a warning or an error goes to the attached client typed,
    /// so stderr leaves it out, and stderr carries it without a session;
    /// a panic and a lower level always go to stderr. One subscriber sees
    /// each transition, so the filter isn't cached per call site.
    #[test]
    fn a_typed_event_is_written_to_stderr_only_without_a_session() {
        use tracing_subscriber::Layer as _;
        use tracing_subscriber::layer::SubscriberExt;

        // Other tests may have attached language servers in this process.
        // Exercise the same attach/detach transitions in a unique scope.
        let _entered = Scope::new(io::sink()).context().enter();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let stderr = Collect(lines.clone()).with_filter(
            tracing_subscriber::filter::dynamic_filter_fn(|metadata, _| !sent_typed(metadata)),
        );
        let subscriber = tracing_subscriber::registry().with(stderr);
        tracing::subscriber::with_default(subscriber, || {
            let emit = || {
                lines.lock().clear();
                tracing::warn!(target: crate::window::CLIENT_LOG_TARGET, "window");
                tracing::warn!("routine");
                tracing::error!("failure");
                tracing::error!(target: PANIC_TARGET, "panic");
                tracing::info!("note");
                lines.lock().clone()
            };
            assert_eq!(emit(), ["window", "routine", "failure", "panic", "note"]);
            let client = Client::new(
                async_lsp::ClientSocket::new_closed(),
                Arc::new(CapabilityFilter::new()),
            );
            let guard = attach(client, SharedTrace::default());
            assert_eq!(emit(), ["panic", "note"]);
            drop(guard);
            assert_eq!(emit(), ["window", "routine", "failure", "panic", "note"]);
        });
    }

    #[test]
    fn failed_client_deliveries_use_json_stderr() {
        const CHILD: &str = "VLIE_TEST_JSON_FALLBACK";
        if std::env::var_os(CHILD).is_some() {
            use tracing_subscriber::layer::SubscriberExt;
            enable_json_fallback();
            let client = Client::new(
                async_lsp::ClientSocket::new_closed(),
                Arc::new(CapabilityFilter::new()),
            );
            let _guard = attach(client.clone(), SharedTrace::default());
            let subscriber = tracing_subscriber::registry().with(ClientLog);
            tracing::subscriber::with_default(subscriber, || {
                tracing::warn!(target: "test::delivery", "routine warning");
                crate::window::send_log(&client, MessageType::Error, "window failure");
                let sink = Sink::default();
                let _entered = Scope::new(sink.clone()).context().enter();
                let _guard = attach(client.clone(), SharedTrace::default());
                tracing::warn!("scoped warning");
                assert_eq!(*sink.0.lock(), b"WARN scoped warning\n");
            });
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging::tests::failed_client_deliveries_use_json_stderr",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        let records: Vec<serde_json::Value> = stderr
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
            .collect();
        assert_eq!(records.len(), 2, "{stderr}");
        assert_eq!(records[0]["level"], "WARN");
        assert_eq!(records[0]["target"], "test::delivery");
        assert_eq!(records[0]["fields"]["message"], "routine warning");
        assert_eq!(records[1]["level"], "ERROR");
        assert_eq!(records[1]["target"], crate::window::CLIENT_LOG_TARGET);
        assert!(
            records[1]["fields"]["message"]
                .as_str()
                .unwrap()
                .contains("window failure")
        );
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
        let client = Client::new(
            async_lsp::ClientSocket::new_closed(),
            Arc::new(CapabilityFilter::new()),
        );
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
            let client = Client::new(
                async_lsp::ClientSocket::new_closed(),
                Arc::new(CapabilityFilter::new()),
            );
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

    /// Set in the process [`a_warning_of_an_analysis_worker_is_its_sessions`]
    /// starts, which has the subscriber to itself.
    const OWN_PROCESS: &str = "VLIE_TEST_OWN_PROCESS";

    /// REQ-9956: two sessions analyze at once, each on a pool, and both find a
    /// broken archive. A worker of each pool raises the warning, and it goes to
    /// the session the pool works for, once.
    #[test]
    fn a_warning_of_an_analysis_worker_is_its_sessions() {
        if std::env::var_os(OWN_PROCESS).is_none() {
            // Pool threads only have the global subscriber, which would hear
            // every other test of this process.
            let name = "logging::tests::a_warning_of_an_analysis_worker_is_its_sessions";
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(OWN_PROCESS, "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }
        use tracing_subscriber::layer::SubscriberExt;

        /// The threads that raised a warning.
        struct Threads(Arc<Mutex<Vec<String>>>);
        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Threads {
            fn on_event(&self, event: &tracing::Event<'_>, _: layer::Context<'_, S>) {
                if *event.metadata().level() == tracing::Level::WARN {
                    let thread = std::thread::current();
                    self.0.lock().push(thread.name().unwrap_or("").to_owned());
                }
            }
        }

        let threads = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry()
            .with(ClientLog)
            .with(Threads(Arc::clone(&threads)));
        tracing::subscriber::set_global_default(subscriber).unwrap();

        let together = std::sync::Barrier::new(2);
        let session = |archive: &std::path::Path| {
            let stderr = Sink::default();
            let _entered = Scope::new(stderr.clone()).context().enter();
            // Its client is closed, so what it is sent goes to its stderr.
            let client = Client::new(
                async_lsp::ClientSocket::new_closed(),
                Arc::new(CapabilityFilter::new()),
            );
            let _attached = attach(client, SharedTrace::default());
            let mut db = vlie_salsa::TestDb::new();
            let units = ["A", "B", "C", "D"].map(|name| {
                let text = format!("import lib.Thing; class {name} {{ Thing thing; }}");
                db.add_java(&text).0
            });
            db.seal_workspace();
            let entry = vlie_salsa::JarEntry::new(archive.to_owned(), [0; 16]);
            let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([entry]));
            db.db_mut().set_classpath(classpath);
            together.wait();
            let analyzed = vlie_analysis::diagnostics_for(
                db.db(),
                &units,
                &vlie_analysis::Schedule::Given,
                vlie_analysis::Jobs::pool(2),
            );
            assert_eq!(analyzed.unwrap().len(), units.len());
            let heard = stderr.0.lock().clone();
            String::from_utf8(heard).unwrap()
        };
        let dir = tempfile::tempdir().unwrap();
        let archives = ["one.jar", "other.jar"].map(|name| dir.path().join(name));
        for archive in &archives {
            std::fs::write(archive, "no archive").unwrap();
        }
        let heard = std::thread::scope(|scope| {
            archives
                .each_ref()
                .map(|archive| scope.spawn(|| session(archive)))
                .map(|session| session.join().unwrap())
        });
        for (heard, archive) in heard.iter().zip(&archives) {
            assert_eq!(heard.lines().count(), 1, "{heard}");
            let expected = format!("WARN failed to index {}: ", archive.display());
            assert!(heard.starts_with(&expected), "{heard}");
        }
        let threads = threads.lock();
        assert_eq!(threads.len(), 2, "{threads:?}");
        for thread in threads.iter() {
            assert!(thread.starts_with("vlie-analysis-"), "{threads:?}");
        }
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
