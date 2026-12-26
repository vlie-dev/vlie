// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read as _, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread;

use parking_lot::Mutex;
use serde_json::{Value, json};
use vlie_common::context;

use crate::notify::{Listener, Watch};
use crate::protocol::{Action, PRINT_LEVEL, Protocol, RpcError, is_id, success};
use crate::{Code, EvalContext, EvalError, EvalHost, EvalOptions, result};

/// Caps a buffered request at 1 MiB, including its delimiter. Raising this
/// increases the memory a single request can hold before validation.
const MAX_FRAME_BYTES: u64 = 1_048_576;
/// Allows a small burst behind the running evaluation while bounding queued
/// scripts. A full queue rejects new evaluations so the reader can still
/// process cancellation and discovery.
const MAX_QUEUED_CALLS: usize = 8;
const INVALID_REQUEST: RpcError = RpcError::new(-32600, "Invalid Request");
const INVALID_PARAMS: RpcError = RpcError::new(-32602, "Invalid params");

/// Serve newline-delimited MCP JSON-RPC on the given byte streams.
///
/// The calling thread reads frames; a worker evaluates calls in arrival order
/// while the reader handles incoming cancellation. EOF cancels outstanding
/// work and waits for the worker to stop. The embedding application supplies
/// the workspace and server version. The host works in the caller's
/// [`vlie_common::context`].
///
/// # Errors
///
/// Returns input read, output write, and worker startup errors. A write failure
/// cancels outstanding work immediately. If the reader is already blocked in
/// input I/O, the embedding transport must unblock it for the session to return.
///
/// An evaluator panic ends the worker. Further calls requiring evaluation
/// receive an internal error, and the session returns an I/O error when the
/// input loop ends.
pub fn serve(
    mut input: impl BufRead,
    output: impl Write + Send,
    host: &dyn EvalHost,
    root: &Path,
    version: &str,
) -> io::Result<()> {
    let state = Mutex::new(State {
        output,
        pending: BTreeMap::new(),
        listeners: BTreeMap::new(),
        failure: None,
    });
    let watch = Watch::default();
    let (sender, receiver) = mpsc::sync_channel(MAX_QUEUED_CALLS);
    let session_result = thread::scope(|scope| {
        let worker_state = &state;
        let worker = thread::Builder::new()
            .name("vlie-mcp-eval".into())
            .stack_size(vlie_common::depth::stack_size())
            .spawn_scoped(
                scope,
                context::carry(move || {
                    while let Ok(job) = receiver.recv() {
                        evaluate(&job, host, worker_state);
                    }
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
        };
        // The watch ends with the session, a panic of the reader included.
        let end = watch.end_on_drop();
        let result = match &watcher {
            Ok(_) => session.read(&mut input),
            Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
        };
        drop(end);
        state.lock().cancel_all();
        // Close the queue and join explicitly so a worker panic becomes an
        // I/O error rather than unwinding out of the embedding session.
        drop(session);
        let joined = worker.join();
        result?;
        joined.map_err(|_| io::Error::other("MCP evaluation worker panicked"))
    });
    state.into_inner().failure.map_or(session_result, Err)
}

struct State<W> {
    output: W,
    pending: BTreeMap<String, Arc<AtomicBool>>,
    /// Who hears of a changed script set, by the key of the request that
    /// asked, or an empty key for the `2025-11-25` client.
    listeners: BTreeMap<String, Listener>,
    failure: Option<io::Error>,
}

impl<W: Write> State<W> {
    fn send(&mut self, frame: &Value) {
        if self.failure.is_some() {
            return;
        }
        let mut write = || {
            serde_json::to_writer(&mut self.output, frame)?;
            self.output.write_all(b"\n")?;
            self.output.flush()
        };
        if let Err(error) = write() {
            self.failure = Some(error);
            self.cancel_all();
        }
    }

    /// Sends `method` to every listener.
    fn announce(&mut self, method: &str) {
        let frames: Vec<Value> = self
            .listeners
            .values()
            .map(|listener| listener.frame(method))
            .collect();
        for frame in &frames {
            self.send(frame);
        }
    }

    fn cancel_all(&self) {
        for cancel in self.pending.values() {
            cancel.store(true, Ordering::Release);
        }
    }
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

struct Session<'a, W> {
    state: &'a Mutex<State<W>>,
    watch: &'a Watch,
    sender: SyncSender<Job>,
    host: &'a dyn EvalHost,
    root: &'a Path,
    version: &'a str,
    protocol: Protocol,
}

impl<W: Write> Session<'_, W> {
    fn read(&mut self, input: &mut impl BufRead) -> io::Result<()> {
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.state.lock().failure.is_some()
                || (&mut *input)
                    .take(MAX_FRAME_BYTES + 1)
                    .read_until(b'\n', &mut line)?
                    == 0
            {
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
                Ok(frame) => self.handle(&frame),
                Err(_) => self
                    .state
                    .lock()
                    .send(&RpcError::new(-32700, "Parse error").response(None)),
            }
        }
    }

    fn handle(&mut self, frame: &Value) {
        let id = frame.get("id").filter(|id| is_id(id));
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
        let Some(id) = id else {
            self.notification(method, params);
            return;
        };
        let key = id.to_string();
        {
            let mut state = self.state.lock();
            if state.pending.contains_key(&key) || state.listeners.contains_key(&key) {
                state.send(&INVALID_REQUEST.response(None));
                return;
            }
        }
        match self.dispatch(id, key, method, params) {
            Ok(Some(reply)) => self.state.lock().send(&reply),
            Ok(None) => {}
            Err(error) => self.state.lock().send(&error.response(Some(id))),
        }
    }

    fn notification(&mut self, method: &str, params: &Value) {
        match method {
            // A client of this revision hears of every change unasked.
            "notifications/initialized" if self.protocol.initialized() => {
                self.watch.start(self.host, self.root);
                let mut state = self.state.lock();
                state.listeners.insert(String::new(), Listener::Session);
            }
            "notifications/cancelled" => {
                let id = &params["requestId"];
                if is_id(id) {
                    let mut state = self.state.lock();
                    let key = id.to_string();
                    state.listeners.remove(&key);
                    if let Some(cancelled) = state.pending.get(&key) {
                        cancelled.store(true, Ordering::Release);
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
    ) -> Result<Option<Value>, RpcError> {
        let modern = self.protocol.modern_request(method, params)?;
        let action =
            self.protocol
                .request(method, params, modern, self.root, self.version, self.host)?;
        match action {
            Action::Reply(reply) => Ok(Some(success(id, &reply))),
            Action::ToolError(outcome, limit) => {
                Ok(Some(success(id, &result::bounded(outcome, limit, modern))))
            }
            Action::Listen { resources } => {
                let listener = Listener::Subscription(id.clone());
                if resources {
                    self.watch.start(self.host, self.root);
                }
                let mut state = self.state.lock();
                state.send(&listener.acknowledgement(resources));
                if resources {
                    state.listeners.insert(key, listener);
                }
                Ok(None)
            }
            Action::Eval {
                code,
                options,
                progress_token,
                log,
            } => {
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
                    progress_token,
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
                state.pending.insert(key, cancelled);
                Ok(None)
            }
        }
    }
}

fn evaluate(job: &Job, host: &dyn EvalHost, state: &Mutex<State<impl Write>>) {
    let previous = Cell::new(None);
    let progress = |completed, total| {
        let Some(token) = &job.progress_token else {
            return;
        };
        if previous.get().is_some_and(|last| completed <= last) {
            return;
        }
        let mut state = state.lock();
        if job.cancelled.load(Ordering::Acquire) {
            return;
        }
        previous.set(Some(completed));
        let mut params = json!({"progressToken":token,"progress":completed});
        if let Some(total) = total {
            params["total"] = json!(total);
        }
        state.send(&json!({"jsonrpc":"2.0","method":"notifications/progress","params":params}));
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
                    let reply = result::bounded(outcome, limit, job.modern);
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
    // Commit the response and remove its cancellation entry under the same lock
    // used to accept cancellation and publish progress.
    let mut state = state.lock();
    if let Some((log, reply)) = reply
        && !context.is_cancelled()
    {
        if job.log && !log.is_empty() {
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
