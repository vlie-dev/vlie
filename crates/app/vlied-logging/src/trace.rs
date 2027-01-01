// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dynamic Chrome trace JSON recording for the daemon (`SPC-0755`).
//!
//! When no trace session is active, [`TraceFilter`] reports `LevelFilter::OFF`
//! and `Interest::never()`, so disabled analysis stage call sites pay nothing
//! on the hot path. Starting or stopping a session toggles the active flag and
//! rebuilds `tracing`'s callsite interest cache.
//!
//! Each daemon connection registers a lightweight [`RequestTrace`] with its own
//! synthetic Chrome trace track (`tid`), so concurrent requests never partially
//! overlap on shared transport threads, requests already in flight when
//! recording starts or still open when recording stops are captured, and
//! timestamps are clamped to the active recording's origin.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::subscriber::Interest;
use tracing::{Metadata, Subscriber, span};
use tracing_subscriber::layer::{Context, Filter, Layer};
use tracing_subscriber::registry::LookupSpan;
use vlie::daemon::RequestId;
use vlie_lsp_protocol::logging::DAEMON_TARGET;

/// Live snapshot of an in-process LSP session's workspace roots.
pub type TrackedLspRoots = Arc<Mutex<Vec<PathBuf>>>;

/// Maximum queued trace events before new events are dropped and counted.
/// Keeps memory bounded if disk I/O falls behind a busy daemon.
const TRACE_QUEUE_CAPACITY: usize = 65_536;

/// Explicit allowlist of span field names permitted in a Chrome trace.
/// No source text, environment values, CLI arguments, or classpaths are ever
/// recorded.
const ALLOWED_FIELDS: &[&str] = &[
    "request_id",
    "method",
    "session_kind",
    "workspace",
    "client",
    "status",
    "worker_pid",
    "exit_code",
    "signal",
    "stage",
    "query",
    "file",
    "function",
];

static RECORDING: AtomicBool = AtomicBool::new(false);
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
static NEXT_TID: AtomicU64 = AtomicU64::new(1);
static ACTIVE: Mutex<Option<ActiveRecorder>> = Mutex::new(None);
static LIVE_REQUESTS: LazyLock<Mutex<FxHashMap<u64, Arc<LiveRequest>>>> =
    LazyLock::new(|| Mutex::new(FxHashMap::default()));

thread_local! {
    static THREAD_ID: u64 = NEXT_TID.fetch_add(1, Ordering::Relaxed);
}

struct ActiveRecorder {
    generation: u64,
    started: Instant,
    sender: Option<mpsc::SyncSender<TraceMessage>>,
    dropped: Arc<AtomicU64>,
    seen_threads: FxHashSet<u64>,
    writer: Option<JoinHandle<io::Result<()>>>,
}

struct SpanRecord {
    name: &'static str,
    cat: &'static str,
    start: Instant,
    end: Instant,
    tid: u64,
    args: BTreeMap<&'static str, serde_json::Value>,
}

impl ActiveRecorder {
    fn send(&self, message: TraceMessage) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        if sender.try_send(message).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn ensure_thread_name(&mut self, pid: u32, tid: u64, name: impl FnOnce() -> String) {
        if self.seen_threads.insert(tid) {
            self.send(TraceMessage::ThreadName {
                pid,
                tid,
                name: name(),
            });
        }
    }

    fn emit_span(&mut self, record: SpanRecord, thread_name: impl FnOnce() -> String) {
        let pid = std::process::id();
        self.ensure_thread_name(pid, record.tid, thread_name);
        let (ts_us, dur_us) = span_micros(self.started, record.start, record.end);
        self.send(TraceMessage::Complete {
            name: record.name,
            cat: record.cat,
            ts_us,
            dur_us,
            pid,
            tid: record.tid,
            args: record.args,
        });
    }

    /// Close the event queue and let its writer append the final loss count
    /// after every retained event has been drained.
    fn finish(mut self) -> io::Result<()> {
        drop(self.sender.take());
        if let Some(writer) = self.writer.take() {
            return writer
                .join()
                .map_err(|_| io::Error::other("trace writer thread panicked"))?;
        }
        Ok(())
    }
}

enum TraceMessage {
    ThreadName {
        pid: u32,
        tid: u64,
        name: String,
    },
    Complete {
        name: &'static str,
        cat: &'static str,
        ts_us: u64,
        dur_us: u64,
        pid: u32,
        tid: u64,
        args: BTreeMap<&'static str, serde_json::Value>,
    },
}

#[derive(Serialize)]
struct CompleteEvent<'a> {
    name: &'a str,
    cat: &'a str,
    ph: &'static str,
    ts: u64,
    dur: u64,
    pid: u32,
    tid: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    args: &'a BTreeMap<&'static str, serde_json::Value>,
}

#[derive(Serialize)]
struct ThreadNameEvent<'a> {
    name: &'static str,
    ph: &'static str,
    pid: u32,
    tid: u64,
    args: ThreadNameArgs<'a>,
}

#[derive(Serialize)]
struct ThreadNameArgs<'a> {
    name: &'a str,
}

#[derive(Serialize)]
struct DroppedEvent {
    name: &'static str,
    ph: &'static str,
    pid: u32,
    tid: u64,
    args: DroppedArgs,
}

#[derive(Serialize)]
struct DroppedArgs {
    dropped_events: u64,
}

struct LiveRequest {
    track_tid: u64,
    started: Instant,
    state: Mutex<LiveRequestState>,
}

#[derive(Default)]
struct LiveRequestState {
    excluded: bool,
    finished: bool,
    request_id: Option<String>,
    method: Option<String>,
    session_kind: Option<&'static str>,
    workspace: Option<String>,
    workspace_raw: Option<PathBuf>,
    lsp_roots: Option<TrackedLspRoots>,
    client: Option<u32>,
    worker_pid: Option<u32>,
    exit_code: Option<i32>,
    signal: Option<i32>,
    handshake: Option<(Instant, Instant, &'static str)>,
    handshake_emitted_gen: u64,
    active_phase: Option<ActivePhase>,
}

struct ActivePhase {
    name: &'static str,
    started: Instant,
    session_kind: Option<&'static str>,
    worker_pid: Option<u32>,
}

impl LiveRequestState {
    fn track_name(&self, track_tid: u64) -> String {
        match self.request_id.as_deref() {
            Some(id) => format!("request {id}"),
            None => format!("request-{track_tid}"),
        }
    }

    fn resolve_workspace(&mut self) -> Option<String> {
        if let Some(workspace) = &self.workspace {
            return Some(workspace.clone());
        }
        if let Some(roots) = &self.lsp_roots {
            let roots = roots.lock();
            if !roots.is_empty() {
                let joined = roots
                    .iter()
                    .map(|p| p.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Some(joined);
            }
        }
        if let Some(raw) = self.workspace_raw.take() {
            let resolved = raw.canonicalize().unwrap_or(raw);
            let value = resolved.to_string_lossy().into_owned();
            self.workspace = Some(value.clone());
            return Some(value);
        }
        None
    }

    fn request_args(&mut self, status: &'static str) -> BTreeMap<&'static str, serde_json::Value> {
        let mut args = BTreeMap::new();
        if let Some(id) = &self.request_id {
            args.insert("request_id", serde_json::Value::String(id.clone()));
        }
        if let Some(method) = &self.method {
            args.insert("method", serde_json::Value::String(method.clone()));
        }
        if let Some(kind) = self.session_kind {
            args.insert("session_kind", serde_json::Value::String(kind.to_owned()));
        }
        if let Some(workspace) = self.resolve_workspace() {
            args.insert("workspace", serde_json::Value::String(workspace));
        }
        if let Some(client) = self.client {
            args.insert("client", serde_json::Value::from(client));
        }
        if let Some(pid) = self.worker_pid {
            args.insert("worker_pid", serde_json::Value::from(pid));
        }
        if let Some(code) = self.exit_code {
            args.insert("exit_code", serde_json::Value::from(code));
        }
        if let Some(signal) = self.signal {
            args.insert("signal", serde_json::Value::from(signal));
        }
        args.insert("status", serde_json::Value::String(status.to_owned()));
        args
    }

    fn phase_args(
        &self,
        phase: &ActivePhase,
        status: &'static str,
    ) -> BTreeMap<&'static str, serde_json::Value> {
        let mut args = BTreeMap::new();
        if let Some(id) = &self.request_id {
            args.insert("request_id", serde_json::Value::String(id.clone()));
        }
        if let Some(kind) = phase.session_kind {
            args.insert("session_kind", serde_json::Value::String(kind.to_owned()));
        }
        if let Some(pid) = phase.worker_pid {
            args.insert("worker_pid", serde_json::Value::from(pid));
        }
        args.insert("status", serde_json::Value::String(status.to_owned()));
        args
    }

    fn flush_buffered_handshake(
        &mut self,
        recorder: &mut ActiveRecorder,
        track_tid: u64,
        limit: Instant,
    ) {
        if self.excluded || self.handshake_emitted_gen == recorder.generation {
            return;
        }
        let Some((h_start, h_end, h_status)) = self.handshake else {
            return;
        };
        if h_end < recorder.started {
            return;
        }
        self.handshake_emitted_gen = recorder.generation;
        let mut args = BTreeMap::new();
        if let Some(id) = &self.request_id {
            args.insert("request_id", serde_json::Value::String(id.clone()));
        }
        args.insert("status", serde_json::Value::String(h_status.to_owned()));
        let name = self.track_name(track_tid);
        recorder.emit_span(
            SpanRecord {
                name: "handshake",
                cat: DAEMON_TARGET,
                start: h_start,
                end: h_end.min(limit),
                tid: track_tid,
                args,
            },
            || name,
        );
    }
}

/// Handle for one daemon connection's lifecycle trace, bound to a dedicated
/// synthetic track (`tid`) so concurrent requests never overlap.
#[derive(Clone)]
pub struct RequestTrace(Arc<LiveRequest>);

/// Guard that removes the request from `LIVE_REQUESTS` when the connection ends.
pub struct RequestTraceGuard {
    trace: RequestTrace,
}

impl RequestTraceGuard {
    /// Registers a new live daemon request and returns its owning guard.
    pub fn start() -> Self {
        let track_tid = NEXT_TID.fetch_add(1, Ordering::Relaxed);
        let request = Arc::new(LiveRequest {
            track_tid,
            started: Instant::now(),
            state: Mutex::new(LiveRequestState::default()),
        });
        LIVE_REQUESTS.lock().insert(track_tid, Arc::clone(&request));
        Self {
            trace: RequestTrace(request),
        }
    }

    /// Borrows the clonable handle for child threads and phases.
    pub fn handle(&self) -> RequestTrace {
        self.trace.clone()
    }
}

impl Drop for RequestTraceGuard {
    fn drop(&mut self) {
        self.trace.finish_if_open("closed", None, None);
        LIVE_REQUESTS.lock().remove(&self.trace.0.track_tid);
    }
}

impl RequestTrace {
    /// Excludes this connection from emitted traces (used for `Control::Trace`).
    pub fn exclude_from_trace(&self) {
        self.0.state.lock().excluded = true;
    }

    /// Records the IPC method name.
    pub fn set_method(&self, method: &str) {
        self.0.state.lock().method = Some(method.to_owned());
    }

    /// Records the request correlation ID and client PID, emitting any buffered
    /// handshake now that `request_id` is known.
    pub fn set_request(&self, request_id: &RequestId, client_pid: u32) {
        let mut state = self.0.state.lock();
        state.request_id = Some(request_id.as_str().to_owned());
        state.client = Some(client_pid);
        if is_recording()
            && let Some(recorder) = ACTIVE.lock().as_mut()
        {
            state.flush_buffered_handshake(recorder, self.0.track_tid, Instant::now());
        }
    }

    /// Records the session kind (`check`, `script`, `lsp`, `mcp`, `worker`, `control`).
    pub fn set_session_kind(&self, kind: &'static str) {
        self.0.state.lock().session_kind = Some(kind);
    }

    /// Records a pre-canonicalized workspace path.
    pub fn set_workspace(&self, workspace: String) {
        self.0.state.lock().workspace = Some(workspace);
    }

    /// Stores an uncanonicalized workspace path resolved lazily only when
    /// recording is active.
    pub fn set_workspace_raw(&self, path: PathBuf) {
        self.0.state.lock().workspace_raw = Some(path);
    }

    /// Associates an in-process LSP session's live root snapshot.
    pub fn set_lsp_roots(&self, roots: TrackedLspRoots) {
        self.0.state.lock().lsp_roots = Some(roots);
    }

    /// Records the worker process ID.
    pub fn set_worker_pid(&self, pid: u32) {
        self.0.state.lock().worker_pid = Some(pid);
    }

    /// Starts a child phase (`handshake`, `slot_wait`, `work`, `write_reply`).
    pub fn begin_phase(
        &self,
        name: &'static str,
        session_kind: Option<&'static str>,
        worker_pid: Option<u32>,
    ) {
        self.0.state.lock().active_phase = Some(ActivePhase {
            name,
            started: Instant::now(),
            session_kind,
            worker_pid,
        });
    }

    /// Ends the current child phase and emits it if recording is active.
    /// `handshake` is buffered until `request_id` is known or the request ends.
    pub fn end_phase(&self, status: &'static str) {
        let end = Instant::now();
        let mut state = self.0.state.lock();
        let Some(phase) = state.active_phase.take() else {
            return;
        };
        if state.excluded {
            return;
        }
        if phase.name == "handshake" {
            state.handshake = Some((phase.started, end, status));
            return;
        }
        if is_recording()
            && let Some(recorder) = ACTIVE.lock().as_mut()
        {
            state.flush_buffered_handshake(recorder, self.0.track_tid, end);
            let args = state.phase_args(&phase, status);
            let track_name = state.track_name(self.0.track_tid);
            recorder.emit_span(
                SpanRecord {
                    name: phase.name,
                    cat: DAEMON_TARGET,
                    start: phase.started,
                    end,
                    tid: self.0.track_tid,
                    args,
                },
                || track_name,
            );
        }
    }

    /// Finishes the request and emits its `daemon_request` span if recording.
    pub fn finish(&self, status: &'static str, exit_code: Option<i32>, signal: Option<i32>) {
        self.finish_if_open(status, exit_code, signal);
    }

    fn finish_if_open(&self, status: &'static str, exit_code: Option<i32>, signal: Option<i32>) {
        let end = Instant::now();
        let mut state = self.0.state.lock();
        if state.finished {
            return;
        }
        state.finished = true;
        state.exit_code = exit_code;
        state.signal = signal;
        if state.excluded {
            return;
        }
        if is_recording()
            && let Some(recorder) = ACTIVE.lock().as_mut()
        {
            state.flush_buffered_handshake(recorder, self.0.track_tid, end);
            if let Some(phase) = state.active_phase.take() {
                let phase_args = state.phase_args(&phase, status);
                let track_name = state.track_name(self.0.track_tid);
                recorder.emit_span(
                    SpanRecord {
                        name: phase.name,
                        cat: DAEMON_TARGET,
                        start: phase.started,
                        end,
                        tid: self.0.track_tid,
                        args: phase_args,
                    },
                    || track_name,
                );
            }
            let args = state.request_args(status);
            let track_name = state.track_name(self.0.track_tid);
            recorder.emit_span(
                SpanRecord {
                    name: "daemon_request",
                    cat: DAEMON_TARGET,
                    start: self.0.started,
                    end,
                    tid: self.0.track_tid,
                    args,
                },
                || track_name,
            );
        }
    }
}

struct SpanData {
    name: &'static str,
    cat: &'static str,
    created: Instant,
    tid: u64,
    thread_name: String,
    args: BTreeMap<&'static str, serde_json::Value>,
}

/// Whether live trace recording is currently active.
#[inline]
pub(crate) fn is_recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

/// A `tracing_subscriber` layer that records `vlie_analysis::stage` spans only
/// while a live trace session is active.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct TraceLayer;

/// Whether `metadata` is a span or `tracing::enabled!` hint for analysis stages.
#[inline]
fn is_stage_callsite(metadata: &Metadata<'_>) -> bool {
    !metadata.is_event()
        && *metadata.level() <= tracing::Level::DEBUG
        && metadata.target() == vlie_runtime::stage_spans::TARGET
}

/// A per-layer filter that disables [`TraceLayer`] completely unless a live
/// trace recording session is active.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct TraceFilter;

impl<S> Filter<S> for TraceFilter {
    fn enabled(&self, metadata: &Metadata<'_>, _ctx: &Context<'_, S>) -> bool {
        is_recording() && is_stage_callsite(metadata)
    }

    fn callsite_enabled(&self, metadata: &'static Metadata<'static>) -> Interest {
        if is_recording() && is_stage_callsite(metadata) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        if is_recording() {
            Some(LevelFilter::DEBUG)
        } else {
            Some(LevelFilter::OFF)
        }
    }
}

/// Builds the filtered trace layer so it never suppresses sibling log layers.
pub(crate) fn layer<S>() -> tracing_subscriber::filter::Filtered<TraceLayer, TraceFilter, S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    TraceLayer.with_filter(TraceFilter)
}

impl<S> Layer<S> for TraceLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: Context<'_, S>) {
        if !is_recording() || !attrs.metadata().is_span() || !is_stage_callsite(attrs.metadata()) {
            return;
        }
        let Some(span) = ctx.span(id) else {
            return;
        };
        let mut visitor = FieldVisitor::default();
        attrs.record(&mut visitor);
        if !visitor.args.contains_key("request_id")
            && let Some(request_id) = vlie_lsp_protocol::logging::Scope::current_request_id()
                .map(|id| id.to_string())
                .or_else(|| inherited_request_id(&span))
        {
            visitor
                .args
                .insert("request_id", serde_json::Value::String(request_id));
        }
        let thread_name = std::thread::current().name().unwrap_or("vlied").to_owned();
        span.extensions_mut().insert(SpanData {
            name: attrs.metadata().name(),
            cat: attrs.metadata().target(),
            created: Instant::now(),
            tid: current_tid(),
            thread_name,
            args: visitor.args,
        });
    }

    fn on_record(&self, id: &span::Id, values: &span::Record<'_>, ctx: Context<'_, S>) {
        if !is_recording() {
            return;
        }
        let Some(span) = ctx.span(id) else {
            return;
        };
        let mut extensions = span.extensions_mut();
        let Some(data) = extensions.get_mut::<SpanData>() else {
            return;
        };
        let mut visitor = FieldVisitor {
            args: std::mem::take(&mut data.args),
        };
        values.record(&mut visitor);
        data.args = visitor.args;
    }

    fn on_close(&self, id: span::Id, ctx: Context<'_, S>) {
        if !is_recording() {
            return;
        }
        let Some(span) = ctx.span(&id) else {
            return;
        };
        let Some(data) = span.extensions_mut().remove::<SpanData>() else {
            return;
        };
        let closed = Instant::now();
        let mut active = ACTIVE.lock();
        let Some(recorder) = active.as_mut() else {
            return;
        };
        let thread_name = data.thread_name;
        recorder.emit_span(
            SpanRecord {
                name: data.name,
                cat: data.cat,
                start: data.created,
                end: closed,
                tid: data.tid,
                args: data.args,
            },
            || thread_name,
        );
    }
}

fn inherited_request_id<S>(span: &tracing_subscriber::registry::SpanRef<'_, S>) -> Option<String>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let mut current = span.parent();
    while let Some(ancestor) = current {
        if let Some(data) = ancestor.extensions().get::<SpanData>()
            && let Some(serde_json::Value::String(request_id)) = data.args.get("request_id")
            && !request_id.is_empty()
        {
            return Some(request_id.clone());
        }
        current = ancestor.parent();
    }
    None
}

fn current_tid() -> u64 {
    THREAD_ID.with(|id| *id)
}

fn micros_since(origin: Instant, point: Instant) -> u64 {
    u64::try_from(point.saturating_duration_since(origin).as_micros()).unwrap_or(u64::MAX)
}

/// A span's `ts` and `dur`, both ends clamped to the recording's origin.
///
/// Each end is truncated to microseconds from the origin, and `dur` is their
/// difference. Truncating the duration on its own would let `ts + dur` fall
/// short of the close offset and make a child appear to outlive its parent.
fn span_micros(origin: Instant, start: Instant, end: Instant) -> (u64, u64) {
    let ts = micros_since(origin, start);
    let close = micros_since(origin, end).max(ts);
    (ts, close - ts)
}

#[derive(Default)]
struct FieldVisitor {
    args: BTreeMap<&'static str, serde_json::Value>,
}

impl FieldVisitor {
    fn allowed(field: &Field) -> Option<&'static str> {
        ALLOWED_FIELDS
            .iter()
            .copied()
            .find(|&name| name == field.name())
    }
}

impl Visit for FieldVisitor {
    fn record_i64(&mut self, field: &Field, value: i64) {
        if let Some(name) = Self::allowed(field) {
            self.args.insert(name, serde_json::Value::from(value));
        }
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        if let Some(name) = Self::allowed(field) {
            self.args.insert(name, serde_json::Value::from(value));
        }
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        if let Some(name) = Self::allowed(field) {
            self.args.insert(name, serde_json::Value::from(value));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if let Some(name) = Self::allowed(field)
            && !value.is_empty()
        {
            self.args
                .insert(name, serde_json::Value::String(value.to_owned()));
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if let Some(name) = Self::allowed(field) {
            let rendered = format!("{value:?}");
            let trimmed = rendered
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(&rendered);
            if !trimmed.is_empty() {
                self.args
                    .insert(name, serde_json::Value::String(trimmed.to_owned()));
            }
        }
    }
}

/// Active trace recording session. Stopping or dropping it disables recording,
/// emits still-open live requests cut at the stop timestamp, rebuilds
/// `tracing`'s callsite cache, and flushes the Chrome trace JSON file.
pub struct TraceGuard {
    finished: bool,
}

impl TraceGuard {
    /// Starts recording Chrome trace JSON to `output`.
    ///
    /// # Errors
    /// If the path is relative, a recording is active, or setup fails.
    pub fn start(output: &Path) -> io::Result<Self> {
        if !output.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "trace output path must be absolute",
            ));
        }
        let mut active = ACTIVE.lock();
        if active.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "a trace is already being recorded",
            ));
        }
        let file = File::create(output)?;
        let (sender, receiver) = mpsc::sync_channel(TRACE_QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let writer_dropped = dropped.clone();
        let writer = std::thread::Builder::new()
            .name("vlie-trace-writer".to_owned())
            .spawn(move || write_trace(file, &receiver, &writer_dropped))?;
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        *active = Some(ActiveRecorder {
            generation,
            started: Instant::now(),
            sender: Some(sender),
            dropped,
            seen_threads: FxHashSet::default(),
            writer: Some(writer),
        });
        RECORDING.store(true, Ordering::Release);
        drop(active);
        tracing::callsite::rebuild_interest_cache();
        Ok(Self { finished: false })
    }

    /// Stops recording, emits any still-open requests cut at stop time, flushes
    /// the output file, and returns any writer I/O error.
    ///
    /// # Errors
    /// If the writer cannot finish the trace.
    pub fn finish(mut self) -> io::Result<()> {
        self.finished = true;
        stop_recording()
    }
}

impl Drop for TraceGuard {
    fn drop(&mut self) {
        if !self.finished {
            let _ = stop_recording();
        }
    }
}

fn stop_recording() -> io::Result<()> {
    let recorder = {
        // Freeze registration and request transitions before disabling recording.
        // Request writers lock their state before ACTIVE and release both before
        // unregistering, so this order also avoids a state/recorder deadlock.
        let live = LIVE_REQUESTS.lock();
        let mut requests: Vec<_> = live
            .values()
            .map(|request| (request.as_ref(), request.state.lock()))
            .collect();
        let mut active = ACTIVE.lock();
        let stop_time = Instant::now();
        RECORDING.store(false, Ordering::Release);
        if let Some(recorder) = active.as_mut() {
            for (request, state) in &mut requests {
                emit_in_flight_request(recorder, request, state, stop_time);
            }
        }
        active.take()
    };
    tracing::callsite::rebuild_interest_cache();
    if let Some(recorder) = recorder {
        recorder.finish()?;
    }
    Ok(())
}

fn emit_in_flight_request(
    recorder: &mut ActiveRecorder,
    request: &LiveRequest,
    state: &mut LiveRequestState,
    stop_time: Instant,
) {
    if state.excluded || state.finished {
        return;
    }
    state.flush_buffered_handshake(recorder, request.track_tid, stop_time);
    if let Some(phase) = &state.active_phase {
        let args = state.phase_args(phase, "in_progress");
        let track_name = state.track_name(request.track_tid);
        recorder.emit_span(
            SpanRecord {
                name: phase.name,
                cat: DAEMON_TARGET,
                start: phase.started,
                end: stop_time,
                tid: request.track_tid,
                args,
            },
            || track_name,
        );
    }
    let args = state.request_args("in_progress");
    let track_name = state.track_name(request.track_tid);
    recorder.emit_span(
        SpanRecord {
            name: "daemon_request",
            cat: DAEMON_TARGET,
            start: request.started,
            end: stop_time,
            tid: request.track_tid,
            args,
        },
        || track_name,
    );
}

fn write_trace(
    file: File,
    receiver: &mpsc::Receiver<TraceMessage>,
    dropped: &AtomicU64,
) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    writer.write_all(b"{\"traceEvents\":[\n")?;
    let mut first = true;
    while let Ok(message) = receiver.recv() {
        if !first {
            writer.write_all(b",\n")?;
        }
        first = false;
        match message {
            TraceMessage::ThreadName { pid, tid, name } => {
                serde_json::to_writer(
                    &mut writer,
                    &ThreadNameEvent {
                        name: "thread_name",
                        ph: "M",
                        pid,
                        tid,
                        args: ThreadNameArgs { name: &name },
                    },
                )?;
            }
            TraceMessage::Complete {
                name,
                cat,
                ts_us,
                dur_us,
                pid,
                tid,
                args,
            } => {
                serde_json::to_writer(
                    &mut writer,
                    &CompleteEvent {
                        name,
                        cat,
                        ph: "X",
                        ts: ts_us,
                        dur: dur_us,
                        pid,
                        tid,
                        args: &args,
                    },
                )?;
            }
        }
    }
    // The channel is closed, so no producer can increment the count again.
    // The loss marker does not compete for a slot in the bounded event queue.
    let count = dropped.load(Ordering::Relaxed);
    if count > 0 {
        if !first {
            writer.write_all(b",\n")?;
        }
        serde_json::to_writer(
            &mut writer,
            &DroppedEvent {
                name: "vlie_trace_dropped",
                ph: "M",
                pid: std::process::id(),
                tid: 0,
                args: DroppedArgs {
                    dropped_events: count,
                },
            },
        )?;
    }
    writer.write_all(b"\n]}\n")?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    #[test]
    fn trace_finish_delivers_the_loss_marker_after_a_full_queue() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("trace.json");
        let (sender, receiver) = mpsc::sync_channel(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let recorder = ActiveRecorder {
            generation: 1,
            started: Instant::now(),
            sender: Some(sender),
            dropped: dropped.clone(),
            seen_threads: FxHashSet::default(),
            writer: None,
        };
        // No receiver runs until the producer closes its full queue. Every
        // subsequent event is lost, and the final marker must still arrive.
        for tid in 0..10 {
            recorder.send(TraceMessage::ThreadName {
                pid: 1,
                tid,
                name: "test".into(),
            });
        }
        recorder.finish().unwrap();
        write_trace(File::create(&output).unwrap(), &receiver, &dropped).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();
        let events = json["traceEvents"].as_array().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["name"], "thread_name");
        assert_eq!(events[0]["tid"], 0);
        assert_eq!(events[1]["name"], "vlie_trace_dropped");
        assert_eq!(events[1]["args"]["dropped_events"], 9);
    }

    #[test]
    fn a_child_span_never_ends_after_its_parent_once_truncated() {
        let origin = Instant::now();
        let at = |nanos| origin + std::time::Duration::from_nanos(nanos);
        let (outer_ts, outer_dur) = span_micros(origin, at(900), at(3_000));
        let (inner_ts, inner_dur) = span_micros(origin, at(2_000), at(3_000));
        assert_eq!((outer_ts, outer_dur), (0, 3));
        assert_eq!((inner_ts, inner_dur), (2, 1));
    }

    #[test]
    fn inactive_trace_layer_keeps_max_level_off_and_records_when_active() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("trace.json");
        let subscriber = tracing_subscriber::registry().with(layer());
        let max_level =
            || <TraceFilter as Filter<tracing_subscriber::Registry>>::max_level_hint(&TraceFilter);
        tracing::subscriber::with_default(subscriber, || {
            assert!(!is_recording());
            assert_eq!(max_level(), Some(LevelFilter::OFF));

            assert_eq!(
                TraceGuard::start(Path::new("relative.json"))
                    .err()
                    .unwrap()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            assert!(TraceGuard::start(dir.path()).is_err());
            let guard = TraceGuard::start(&output).unwrap();
            assert_eq!(
                TraceGuard::start(&output).err().unwrap().kind(),
                io::ErrorKind::AlreadyExists
            );
            assert!(is_recording());
            assert_eq!(max_level(), Some(LevelFilter::DEBUG));

            let req_guard = RequestTraceGuard::start();
            let req = req_guard.handle();
            req.begin_phase("handshake", None, None);
            req.end_phase("ok");
            let id = RequestId::parse("req-1").unwrap();
            req.set_method("command");
            req.set_request(&id, 1234);
            req.set_session_kind("check");
            req.set_workspace("/tmp/ws".to_owned());
            req.begin_phase("slot_wait", None, None);
            req.end_phase("ok");
            req.begin_phase("work", Some("check"), None);
            {
                let scope = vlie_lsp_protocol::logging::Scope::for_command_with_request_id(
                    io::sink(),
                    "check",
                    PathBuf::from("/tmp/ws"),
                    id.as_str(),
                );
                let _ctx = scope.context().enter();
                let _stage =
                    vlie_runtime::stage_spans::stage_span("parse", "diet_cst", || ("A.java", None));
            }
            req.end_phase("ok");
            req.finish("ok", Some(0), None);
            drop(req_guard);

            guard.finish().unwrap();
            assert!(!is_recording());
            assert_eq!(max_level(), Some(LevelFilter::OFF));
        });

        let text = std::fs::read_to_string(&output).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        let events = json["traceEvents"].as_array().unwrap();
        let names: Vec<_> = events.iter().filter_map(|e| e["name"].as_str()).collect();
        assert!(names.contains(&"daemon_request"), "{names:?}");
        assert!(names.contains(&"handshake"), "{names:?}");
        assert!(names.contains(&"slot_wait"), "{names:?}");
        assert!(names.contains(&"work"), "{names:?}");
        assert!(names.contains(&"analysis_stage"), "{names:?}");
        let req_event = events
            .iter()
            .find(|e| e["name"] == "daemon_request")
            .unwrap();
        assert_eq!(req_event["args"]["request_id"], "req-1");
        assert_eq!(req_event["args"]["status"], "ok");
        assert_eq!(req_event["args"]["client"], 1234);
        let handshake_event = events.iter().find(|e| e["name"] == "handshake").unwrap();
        assert_eq!(handshake_event["args"]["request_id"], "req-1");
        assert_eq!(handshake_event["tid"], req_event["tid"]);
        let stage_event = events
            .iter()
            .find(|e| e["name"] == "analysis_stage")
            .unwrap();
        assert_eq!(stage_event["args"]["request_id"], "req-1");
        assert_eq!(stage_event["args"]["stage"], "parse");
        assert_eq!(stage_event["args"]["file"], "A.java");
    }

    #[test]
    fn stopping_and_finishing_a_request_share_one_recording_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("trace.json");
        let recording = TraceGuard::start(&output).unwrap();
        let request = RequestTraceGuard::start();
        let trace = request.handle();
        trace.set_request(&RequestId::parse("cutoff").unwrap(), 99);
        trace.begin_phase("work", Some("check"), None);

        // Hold one live request's state so the recorder cannot take its
        // snapshot. Finishing must still be able to emit until that cut.
        let state = trace.0.state.lock();
        let cutoff_is_atomic = std::thread::scope(|scope| {
            let stop = scope.spawn(move || recording.finish().unwrap());
            let deadline = Instant::now() + std::time::Duration::from_secs(60);
            while is_recording() && !LIVE_REQUESTS.is_locked() && Instant::now() < deadline {
                std::thread::yield_now();
            }
            let cutoff_is_atomic = is_recording() && LIVE_REQUESTS.is_locked();
            let finish = scope.spawn(|| {
                trace.end_phase("ok");
                trace.finish("ok", Some(0), None);
            });
            drop(state);
            finish.join().unwrap();
            stop.join().unwrap();
            cutoff_is_atomic
        });
        assert!(
            cutoff_is_atomic,
            "recording stopped before the live request snapshot"
        );

        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
        let events = json["traceEvents"].as_array().unwrap();
        for name in ["daemon_request", "work"] {
            assert_eq!(
                events
                    .iter()
                    .filter(|event| event["name"] == name && event["args"]["request_id"] == "cutoff")
                    .count(),
                1,
                "missing or duplicate {name}: {events:?}"
            );
        }
    }

    #[test]
    fn in_flight_request_clamps_across_recordings_and_emits_unfinished_at_stop() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.json");
        let second = dir.path().join("second.json");

        // Request starts before recording 1 and stays in slot_wait across both recordings.
        let req_guard = RequestTraceGuard::start();
        let req = req_guard.handle();
        let id = RequestId::parse("in-flight-1").unwrap();
        req.set_method("command");
        req.set_request(&id, 99);
        req.set_session_kind("check");
        req.begin_phase("slot_wait", None, None);
        std::thread::sleep(std::time::Duration::from_millis(15));

        let g1 = TraceGuard::start(&first).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        g1.finish().unwrap();

        let g2 = TraceGuard::start(&second).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
        req.end_phase("ok");
        req.begin_phase("work", Some("check"), None);
        std::thread::sleep(std::time::Duration::from_millis(10));
        req.end_phase("ok");
        req.finish("ok", Some(0), None);
        drop(req_guard);
        g2.finish().unwrap();

        let first_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&first).unwrap()).unwrap();
        let first_events = first_json["traceEvents"].as_array().unwrap();
        let wait1 = first_events
            .iter()
            .find(|e| e["name"] == "slot_wait")
            .expect("in-flight slot_wait missing from recording 1");
        assert_eq!(wait1["ts"], 0);
        assert_eq!(wait1["args"]["status"], "in_progress");

        let second_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&second).unwrap()).unwrap();
        let second_events = second_json["traceEvents"].as_array().unwrap();
        let wait2 = second_events
            .iter()
            .find(|e| e["name"] == "slot_wait")
            .expect("slot_wait missing from recording 2");
        let work2 = second_events
            .iter()
            .find(|e| e["name"] == "work")
            .expect("work missing from recording 2");
        assert_eq!(wait2["ts"], 0);
        let wait2_end = wait2["ts"].as_u64().unwrap() + wait2["dur"].as_u64().unwrap();
        let work2_start = work2["ts"].as_u64().unwrap();
        assert!(
            wait2_end <= work2_start,
            "clamped slot_wait ({wait2_end}) overlapped work ({work2_start})"
        );
    }
}
