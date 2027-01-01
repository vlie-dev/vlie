// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read as _, Write};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{Value, json};
use vlie_runtime::context;

use crate::notify::{Listener, SUBSCRIPTION_ID, Watch};
use crate::protocol::{Action, PRINT_LEVEL, Protocol, RpcError, is_id, server_metadata, success};
use crate::{Code, EvalContext, EvalError, EvalHost, EvalOptions, result};

/// Caps a buffered request at 1 MiB, including its delimiter. Raising this
/// increases the memory a single request can hold before validation.
const MAX_FRAME_BYTES: u64 = 1_048_576;
/// Allows a small burst behind the running evaluation while bounding queued
/// scripts. A full queue rejects new evaluations so the reader can still
/// process cancellation and discovery.
const MAX_QUEUED_CALLS: usize = 8;
/// Bounds admissions even when a client repeatedly finishes cheap evaluations.
const MAX_CALLS_PER_WINDOW: usize = 64;
const RATE_WINDOW: Duration = Duration::from_secs(1);
/// Request-local progress may be frequent inside a file or query loop.
const MAX_PROGRESS_PER_WINDOW: usize = 16;
/// Bound retained request IDs and fan-out from unsolicited subscription opens.
const MAX_SUBSCRIPTIONS: usize = 32;
const INVALID_REQUEST: RpcError = RpcError::new(-32600, "Invalid Request");
const INVALID_PARAMS: RpcError = RpcError::new(-32602, "Invalid params");

/// Serve newline-delimited MCP JSON-RPC on the given byte streams.
///
/// The calling thread reads frames; a worker evaluates calls in arrival order
/// while the reader handles incoming cancellation. EOF cancels outstanding
/// work and waits for the worker to stop. The embedding application supplies
/// the workspace and server version. The host works in the caller's
/// [`vlie_runtime::context`].
///
/// # Errors
///
/// Returns input read, output write, and worker startup errors. A write failure
/// cancels outstanding work immediately. If the reader is already blocked in
/// input I/O, the embedding transport must unblock it for the session to return.
///
/// An evaluator panic ends the worker. Pending and further calls requiring
/// evaluation receive an internal error unless cancelled. The session returns
/// an I/O error of the kind [`io::ErrorKind::Other`] when the input loop ends,
/// also if the client left before it could read those errors.
pub fn serve(
    input: impl BufRead,
    output: impl Write + Send,
    host: &dyn EvalHost,
    root: &Path,
    version: &str,
) -> io::Result<()> {
    serve_with_shutdown(input, output, host, root, version, || false)
}

/// Serve a transport whose embedding may initiate a graceful shutdown.
/// The embedding unblocks input on shutdown and keeps output writable for
/// terminal subscription frames where possible. EOF from the client alone
/// does not end subscriptions gracefully.
///
/// # Errors
///
/// Returns the same transport and worker errors as [`serve`].
pub fn serve_with_shutdown(
    mut input: impl BufRead,
    output: impl Write + Send,
    host: &dyn EvalHost,
    root: &Path,
    version: &str,
    shutdown: impl Fn() -> bool,
) -> io::Result<()> {
    let state = Mutex::new(State {
        output,
        pending: BTreeMap::new(),
        listeners: BTreeMap::new(),
        failure: None,
    });
    let watch = Watch::default();
    let (sender, receiver) = mpsc::sync_channel(MAX_QUEUED_CALLS);
    let (evaluated, read) = thread::scope(|scope| {
        let worker_state = &state;
        let worker = thread::Builder::new()
            .name("vlie-mcp-eval".into())
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn_scoped(
                scope,
                context::carry(move || {
                    while let Ok(job) = receiver.recv() {
                        // Host evaluation and caller print delivery run outside
                        // the state lock. The reservation stays in the map until
                        // a response is sent under that lock; on unwind fail_job
                        // retires any remaining reservation and the worker exits.
                        let work = AssertUnwindSafe(|| evaluate(&job, host, worker_state, version));
                        if vlie_runtime::isolation::catch(work).is_err() {
                            // Admission holds this same lock across enqueue and
                            // reservation. Drain and disconnect before another call
                            // can enqueue, and answer each non-cancelled call once.
                            let mut state = worker_state.lock();
                            let output_failed = state.failure.is_some();
                            state.fail_job(&job);
                            for queued in receiver.try_iter() {
                                state.fail_job(&queued);
                            }
                            drop(receiver);
                            // The first failure ends the session. A reply to
                            // the panic can't take its place by failing too.
                            return if output_failed {
                                Ok(())
                            } else {
                                Err(evaluator_panicked())
                            };
                        }
                    }
                    Ok(())
                }),
            )?;
        let watcher = thread::Builder::new()
            .name("vlie-mcp-watch".into())
            .spawn_scoped(
                scope,
                context::carry(|| watch.run(host, root, |change| state.lock().announce(change))),
            );
        let mut session = Session {
            state: &state,
            watch: &watch,
            sender,
            host,
            root,
            version,
            protocol: Protocol::default(),
            invocations: RateWindow::new(Instant::now()),
        };
        // The watch ends with the session, a panic of the reader included.
        let end = watch.end_on_drop();
        let result = match &watcher {
            Ok(_) => session.read(&mut input, &shutdown),
            Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
        };
        drop(end);
        let server_shutdown = result.is_ok() && shutdown();
        if server_shutdown {
            tracing::debug!(cause = "server shutdown", "MCP session stopping");
        }
        {
            let mut state = state.lock();
            state.cancel_all();
            if server_shutdown {
                state.close_subscriptions(version);
            }
        }
        // Close the queue and join explicitly so a worker panic becomes an
        // I/O error rather than unwinding out of the embedding session.
        drop(session);
        let evaluated = worker.join().unwrap_or_else(|_| Err(evaluator_panicked()));
        Ok::<_, io::Error>((evaluated, result))
    })?;
    evaluated?;
    state.into_inner().failure.map_or(read, Err)
}

fn evaluator_panicked() -> io::Error {
    io::Error::other("MCP evaluation worker panicked")
}

struct State<W> {
    output: W,
    pending: BTreeMap<String, Pending>,
    /// Who hears of a changed script set, by the key of the request that
    /// asked, or an empty key for the `2025-11-25` client.
    listeners: BTreeMap<String, Listener>,
    failure: Option<io::Error>,
}

struct Pending {
    cancelled: Arc<AtomicBool>,
    progress_token: Option<Value>,
}

impl<W: Write> State<W> {
    fn send(&mut self, frame: &Value) {
        if self.failure.is_some() {
            return;
        }
        let result = write_frame(&mut self.output, frame);
        self.record_failure(result);
    }

    fn record_failure(&mut self, result: io::Result<()>) {
        if let Err(error) = result {
            self.failure = Some(error);
            self.cancel_all();
        }
    }

    /// Sends a script-list change to each interested listener, one at a time.
    fn announce(&mut self, method: &str) {
        if self.failure.is_some() {
            return;
        }
        let result = self
            .listeners
            .values()
            .filter(|listener| listener.wants_resources())
            .try_for_each(|listener| write_frame(&mut self.output, &listener.frame(method)));
        self.record_failure(result);
    }

    fn cancel_all(&self) {
        for pending in self.pending.values() {
            pending.cancelled.store(true, Ordering::Release);
        }
    }

    /// Releases the reservation of an evaluation discarded by a failed worker.
    fn fail_job(&mut self, job: &Job) {
        if self
            .pending
            .remove(&job.key)
            .is_some_and(|pending| !pending.cancelled.load(Ordering::Acquire))
        {
            let error = RpcError::new(-32603, "Evaluation worker stopped");
            self.send(&error.response(Some(&job.id)));
        }
    }

    /// Server-initiated stream teardown is signaled by cancellation and a
    /// successful terminal result for each still-active modern subscription.
    fn close_subscriptions(&mut self, version: &str) {
        for listener in std::mem::take(&mut self.listeners).into_values() {
            let Listener::Subscription { ref id, .. } = listener else {
                continue;
            };
            let mut cancelled = listener.frame("notifications/cancelled");
            cancelled["params"]["requestId"] = id.clone();
            cancelled["params"]["reason"] = json!("Server shutting down");
            self.send(&cancelled);
            let mut meta = server_metadata(version);
            meta[SUBSCRIPTION_ID] = id.clone();
            self.send(&success(
                id,
                &json!({"resultType":"complete", "_meta":meta}),
            ));
        }
    }

    fn has_progress_token(&self, token: &Value) -> bool {
        self.pending
            .values()
            .any(|pending| pending.progress_token.as_ref() == Some(token))
            || self
                .listeners
                .values()
                .any(|listener| listener.progress_token() == Some(token))
    }
}

fn write_frame(output: &mut impl Write, frame: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *output, frame)?;
    output.write_all(b"\n")?;
    output.flush()
}

struct Job {
    id: Value,
    key: String,
    code: Code,
    options: EvalOptions,
    progress_token: Option<Value>,
    log: bool,
    cancelled: Arc<AtomicBool>,
    modern: bool,
}

/// A fixed notification or admission window, independent of pending calls.
#[derive(Clone, Copy)]
struct RateWindow {
    started: Instant,
    attempts: usize,
}

impl RateWindow {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            attempts: 0,
        }
    }

    fn take(&mut self, now: Instant, capacity: usize) -> bool {
        if now.duration_since(self.started) >= RATE_WINDOW {
            *self = Self::new(now);
        }
        if self.attempts >= capacity {
            return false;
        }
        self.attempts += 1;
        true
    }
}

struct Session<'a, W> {
    state: &'a Mutex<State<W>>,
    watch: &'a Watch,
    sender: SyncSender<Job>,
    host: &'a dyn EvalHost,
    root: &'a Path,
    version: &'a str,
    protocol: Protocol,
    invocations: RateWindow,
}

impl<W: Write> Session<'_, W> {
    fn read(&mut self, input: &mut impl BufRead, shutdown: &impl Fn() -> bool) -> io::Result<()> {
        let mut line = Vec::new();
        loop {
            line.clear();
            if shutdown()
                || self.state.lock().failure.is_some()
                || (&mut *input)
                    .take(MAX_FRAME_BYTES + 1)
                    .read_until(b'\n', &mut line)?
                    == 0
            {
                return Ok(());
            }
            if shutdown() {
                return Ok(());
            }
            if line.len() as u64 > MAX_FRAME_BYTES {
                if !line.ends_with(b"\n") {
                    input.skip_until(b'\n')?;
                }
                let error = RpcError::new(-32000, "Request frame exceeds the byte limit");
                self.state.lock().send(&error.response(None));
                continue;
            }
            match serde_json::from_slice::<Value>(&line) {
                Ok(frame) => self.handle(&frame, Instant::now()),
                Err(_) => self
                    .state
                    .lock()
                    .send(&RpcError::new(-32700, "Parse error").response(None)),
            }
        }
    }

    fn handle(&mut self, frame: &Value, now: Instant) {
        let id = frame.get("id").filter(|id| is_id(id));
        let key = id.map(Value::to_string);
        // Refuse a duplicate even if its other fields are malformed. An
        // error bearing this ID would look like the active call's response.
        if let Some(key) = &key {
            let mut state = self.state.lock();
            if state.pending.contains_key(key) || state.listeners.contains_key(key) {
                state.send(&INVALID_REQUEST.response(None));
                return;
            }
        }
        if frame["jsonrpc"] != "2.0" || frame.get("id").is_some() && id.is_none() {
            self.state.lock().send(&INVALID_REQUEST.response(id));
            return;
        }
        let Some(method) = frame["method"].as_str() else {
            self.state.lock().send(&INVALID_REQUEST.response(id));
            return;
        };
        let params = &frame["params"];
        if frame
            .get("params")
            .is_some_and(|params| !params.is_object())
            || params.get("_meta").is_some_and(|meta| {
                !meta.is_object()
                    || meta
                        .get("progressToken")
                        .is_some_and(|token| !(token.is_string() || token.is_number()))
            })
        {
            if let Some(id) = id {
                self.state.lock().send(&INVALID_PARAMS.response(Some(id)));
            }
            return;
        }
        let Some((id, key)) = id.zip(key) else {
            self.notification(method, params);
            return;
        };
        match self.dispatch(id, key, method, params, now) {
            Ok(Some(reply)) => self.state.lock().send(&reply),
            Ok(None) => {}
            Err(error) => self.state.lock().send(&error.response(Some(id))),
        }
    }

    fn notification(&mut self, method: &str, params: &Value) {
        match method {
            // A client of this revision hears of every change unasked.
            "notifications/initialized" if self.protocol.initialized() => {
                if self.watch.start(self.host, self.root).is_ok() {
                    let mut state = self.state.lock();
                    state.listeners.insert(String::new(), Listener::Session);
                }
            }
            "notifications/cancelled" => {
                let id = &params["requestId"];
                if is_id(id)
                    && params.get("reason").is_none_or(Value::is_string)
                    && params["_meta"].get(SUBSCRIPTION_ID).is_none_or(is_id)
                {
                    let mut state = self.state.lock();
                    let key = id.to_string();
                    let removed = state.listeners.remove(&key).is_some();
                    let cancelled = state.pending.get_mut(&key).is_some_and(|pending| {
                        pending.progress_token = None;
                        !pending.cancelled.swap(true, Ordering::AcqRel)
                    });
                    let stop_watch =
                        removed && !state.listeners.values().any(Listener::wants_resources);
                    drop(state);
                    if removed || cancelled {
                        // The arbitrary request ID and reason may themselves
                        // contain sensitive text. Record only the cause and
                        // whether a reason was supplied.
                        tracing::debug!(
                            cause = "client cancellation",
                            reason_supplied = params.get("reason").is_some(),
                            subscription = removed,
                            "MCP request cancelled"
                        );
                    }
                    if stop_watch {
                        self.watch.stop();
                    }
                }
            }
            _ => {}
        }
    }

    fn dispatch(
        &mut self,
        id: &Value,
        key: String,
        method: &str,
        params: &Value,
        now: Instant,
    ) -> Result<Option<Value>, RpcError> {
        let modern = self.protocol.modern_request(method, params)?;
        let token = params["_meta"].get("progressToken");
        if token.is_some_and(|token| {
            (modern && !is_id(token)) || self.state.lock().has_progress_token(token)
        }) {
            return Err(INVALID_PARAMS);
        }
        let action =
            self.protocol
                .request(method, params, modern, self.root, self.version, self.host)?;
        match action {
            Action::Reply(reply) => Ok(Some(success(id, &reply))),
            Action::ToolError(outcome, limit) => Ok(Some(success(
                id,
                &result::bounded_response(outcome, limit, modern, self.version),
            ))),
            Action::Listen { resources } => {
                {
                    let state = self.state.lock();
                    let active =
                        state.listeners.len() - usize::from(state.listeners.contains_key(""));
                    if active >= MAX_SUBSCRIPTIONS {
                        return Err(RpcError::new(-32603, "Subscription limit reached"));
                    }
                }
                let listener = Listener::Subscription {
                    id: id.clone(),
                    resources,
                    progress_token: token.cloned(),
                };
                if resources {
                    self.watch.start(self.host, self.root)?;
                }
                let mut state = self.state.lock();
                state.send(&listener.acknowledgement());
                state.listeners.insert(key, listener);
                Ok(None)
            }
            Action::Eval {
                code,
                options,
                progress_token,
                log,
            } => {
                if !self.invocations.take(now, MAX_CALLS_PER_WINDOW) {
                    return Err(RpcError::new(-32001, "Evaluation rate limit reached"));
                }
                let mut state = self.state.lock();
                // Output can fail while the reader is blocked on this request.
                if state.failure.is_some() {
                    return Ok(None);
                }
                let cancelled = Arc::new(AtomicBool::new(false));
                let job = Job {
                    id: id.clone(),
                    key: key.clone(),
                    code,
                    options,
                    progress_token: progress_token.clone(),
                    log,
                    cancelled: Arc::clone(&cancelled),
                    modern,
                };
                match self.sender.try_send(job) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => {
                        return Err(RpcError::new(-32001, "Evaluation queue is full"));
                    }
                    Err(TrySendError::Disconnected(_)) => {
                        return Err(RpcError::new(-32603, "Evaluation worker stopped"));
                    }
                }
                state.pending.insert(
                    key,
                    Pending {
                        cancelled,
                        progress_token,
                    },
                );
                Ok(None)
            }
        }
    }
}

/// Progress from a single evaluation. Only transmitted values advance
/// the monotonic cursor.
#[derive(Clone, Copy)]
struct ProgressWindow {
    previous: Option<u64>,
    rate: RateWindow,
}

impl ProgressWindow {
    fn new(now: Instant) -> Self {
        Self {
            previous: None,
            rate: RateWindow::new(now),
        }
    }

    fn frame(
        &mut self,
        token: &Value,
        completed: u64,
        total: Option<u64>,
        now: Instant,
    ) -> Option<Value> {
        if self.previous.is_some_and(|last| completed <= last)
            || !self.rate.take(now, MAX_PROGRESS_PER_WINDOW)
        {
            return None;
        }
        self.previous = Some(completed);
        let mut params = json!({"progressToken":token,"progress":completed});
        if let Some(total) = total {
            params["total"] = json!(total);
        }
        Some(json!({"jsonrpc":"2.0","method":"notifications/progress","params":params}))
    }
}

fn evaluate(job: &Job, host: &dyn EvalHost, state: &Mutex<State<impl Write>>, version: &str) {
    let notifications = Cell::new(ProgressWindow::new(Instant::now()));
    let progress = |completed, total| {
        let Some(token) = &job.progress_token else {
            return;
        };
        let mut next = notifications.get();
        let Some(frame) = next.frame(token, completed, total, Instant::now()) else {
            return;
        };
        let mut state = state.lock();
        if job.cancelled.load(Ordering::Acquire) {
            return;
        }
        notifications.set(next);
        state.send(&frame);
    };
    let context = EvalContext {
        cancelled: &job.cancelled,
        progress: &progress,
    };
    let reply = if context.is_cancelled() {
        None
    } else {
        let answer = host.eval(&job.code, &job.options, &context);
        if context.is_cancelled() {
            None
        } else {
            Some(match answer {
                Ok(mut outcome) => {
                    let log = std::mem::take(&mut outcome.log);
                    let limit = job.options.max_output_bytes;
                    let reply = result::bounded_response(outcome, limit, job.modern, version);
                    (log, success(&job.id, &reply))
                }
                Err(EvalError::Untrusted(message)) => {
                    let error = RpcError::untrusted(message);
                    (String::new(), error.response(Some(&job.id)))
                }
                Err(EvalError::InvalidParams { message, log }) => {
                    let error = RpcError::invalid_params(message);
                    (log, error.response(Some(&job.id)))
                }
            })
        }
    };
    // Modern print output goes to the embedding's separate caller stream.
    // The writer may block, so do not hold the protocol state lock while
    // delivering it. Cancellation still suppresses the JSON-RPC response.
    if let Some((log, _)) = &reply
        && job.modern
        && job.log
        && !log.is_empty()
        && !context.is_cancelled()
    {
        host.script_output(log);
    }
    // Commit the response and remove its cancellation entry under the same lock
    // used to accept cancellation and publish progress.
    let mut state = state.lock();
    if let Some((log, reply)) = reply
        && !context.is_cancelled()
    {
        if !job.modern && job.log && !log.is_empty() {
            state.send(
                &json!({"jsonrpc":"2.0","method":"notifications/message","params":{
                    "level":PRINT_LEVEL,"logger":"script","data":log
                }}),
            );
        }
        state.send(&reply);
    }
    state.pending.remove(&job.key);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoEval;

    impl EvalHost for NoEval {
        fn api_reference(&self) -> &str {
            ""
        }
        fn scripts(&self, _: &Path) -> Vec<crate::PackagedScript> {
            Vec::new()
        }
        fn script_output(&self, _: &str) {
            panic!("the test examines admission without evaluating")
        }
        fn eval(
            &self,
            _: &Code,
            _: &EvalOptions,
            _: &EvalContext<'_>,
        ) -> Result<crate::EvalOutcome, EvalError> {
            panic!("the test examines admission without evaluating")
        }
    }

    #[test]
    fn cancellation_debug_records_exclude_untrusted_ids_and_reasons() {
        #[derive(Clone)]
        struct Capture(Arc<Mutex<Vec<u8>>>);
        impl Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let capture = Capture(Arc::new(Mutex::new(Vec::new())));
        let writer = capture.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || writer.clone())
            .finish();
        let cancelled = Arc::new(AtomicBool::new(false));
        let id = json!("private-request-id");
        let state = Mutex::new(State {
            output: Vec::new(),
            pending: BTreeMap::from([(
                id.to_string(),
                Pending {
                    cancelled: Arc::clone(&cancelled),
                    progress_token: Some(json!("token")),
                },
            )]),
            listeners: BTreeMap::from([(
                "9".to_owned(),
                Listener::Subscription {
                    id: json!(9),
                    resources: false,
                    progress_token: None,
                },
            )]),
            failure: None,
        });
        let watch = Watch::default();
        let (sender, _queue) = mpsc::sync_channel(MAX_QUEUED_CALLS);
        let start = Instant::now();
        let mut session = Session {
            state: &state,
            watch: &watch,
            sender,
            host: &NoEval,
            root: Path::new("."),
            version: "test",
            protocol: Protocol::default(),
            invocations: RateWindow::new(start),
        };
        let cancel = |request_id, reason| {
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{
                "requestId":request_id, "reason":reason
            }})
        };
        let valid = cancel(id.clone(), json!("private-password=secret\nsecond line"));
        tracing::subscriber::with_default(subscriber, || {
            session.handle(&cancel(id.clone(), json!(17)), start);
            session.handle(&cancel(json!("unknown"), json!("unknown reason")), start);
            session.handle(&valid, start);
            session.handle(&valid, start);
            session.handle(&json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":9}}), start);
        });
        assert!(cancelled.load(Ordering::Acquire));
        assert!(
            state.lock().pending[&id.to_string()]
                .progress_token
                .is_none()
        );
        assert!(state.lock().listeners.is_empty());
        assert!(state.lock().output.is_empty());
        let log = String::from_utf8(capture.0.lock().clone()).unwrap();
        assert_eq!(log.lines().count(), 2, "{log}");
        assert_eq!(
            log.matches("cause=\"client cancellation\"").count(),
            2,
            "{log}"
        );
        assert!(log.contains("reason_supplied=true"), "{log}");
        assert!(log.contains("reason_supplied=false"), "{log}");
        assert!(log.contains("subscription=true"), "{log}");
        assert!(log.contains("subscription=false"), "{log}");
        for private in [
            "private-request-id",
            "private-password",
            "secret",
            "second line",
            "unknown reason",
        ] {
            assert!(!log.contains(private), "{log}");
        }
    }

    #[test]
    fn progress_window_limits_a_burst_and_preserves_monotonic_values() {
        let start = Instant::now();
        let token = json!("p");
        let mut progress = ProgressWindow::new(start);
        for completed in 1..=MAX_PROGRESS_PER_WINDOW as u64 {
            assert_eq!(
                progress.frame(&token, completed, Some(99), start).unwrap(),
                json!({
                    "jsonrpc":"2.0", "method":"notifications/progress", "params":{
                        "progressToken":"p", "progress":completed, "total":99
                    }
                })
            );
        }
        assert!(progress.frame(&token, 17, None, start).is_none());
        assert!(
            progress
                .frame(&token, 18, None, start + Duration::from_millis(999))
                .is_none()
        );
        let renewed = start + Duration::from_secs(1);
        assert!(progress.frame(&token, 16, None, renewed).is_none());
        assert_eq!(
            progress.frame(&token, 99, None, renewed).unwrap()["params"],
            json!({"progressToken":"p","progress":99})
        );
        assert!(progress.frame(&token, 99, None, renewed).is_none());
        // Each evaluation gets its own window, including on the same transport.
        assert!(
            ProgressWindow::new(start)
                .frame(&token, 1, None, start)
                .is_some()
        );
    }

    #[test]
    fn completed_calls_still_count_toward_the_invocation_limit() {
        let state = Mutex::new(State {
            output: Vec::new(),
            pending: BTreeMap::new(),
            listeners: BTreeMap::new(),
            failure: None,
        });
        let watch = Watch::default();
        let (sender, queue) = mpsc::sync_channel(MAX_QUEUED_CALLS);
        let start = Instant::now();
        let mut session = Session {
            state: &state,
            watch: &watch,
            sender,
            host: &NoEval,
            root: Path::new("."),
            version: "test",
            protocol: Protocol::default(),
            invocations: RateWindow::new(start),
        };
        let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"vlie_eval","arguments":{"script":"1"},
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{}}}});
        for _ in 0..MAX_CALLS_PER_WINDOW {
            session.handle(&call, start);
            let job = queue.try_recv().expect("accepted work");
            state.lock().pending.remove(&job.key);
        }
        let before_renewal = start + RATE_WINDOW - Duration::from_millis(1);
        session.handle(&call, before_renewal);
        assert!(matches!(queue.try_recv(), Err(mpsc::TryRecvError::Empty)));
        {
            let mut state = state.lock();
            let reply: Value = serde_json::from_slice(&state.output).unwrap();
            assert_eq!(reply["id"], 1, "{reply}");
            assert_eq!(reply["error"]["code"], -32001, "{reply}");
            assert_eq!(
                reply["error"]["message"], "Evaluation rate limit reached",
                "{reply}"
            );
            state.output.clear();
        }
        let mut discovery = call.clone();
        discovery["method"] = json!("server/discover");
        session.handle(&discovery, before_renewal);
        {
            let mut state = state.lock();
            let reply: Value = serde_json::from_slice(&state.output).unwrap();
            assert_eq!(reply["result"]["resultType"], "complete", "{reply}");
            state.output.clear();
        }
        session.handle(&call, start + RATE_WINDOW);
        assert!(queue.try_recv().is_ok(), "a new window admits calls again");
    }
}
