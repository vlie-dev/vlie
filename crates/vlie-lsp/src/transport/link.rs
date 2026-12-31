// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The way to the client: one queue of framed messages, and the requests that wait for an answer.

use std::collections::BTreeMap;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker, ready};

use async_lsp::ResponseError;
use futures::AsyncWrite;
use futures::task::AtomicWaker;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use vlie_ipc::jsonrpc::encode;

use super::{MAX_QUEUED, MAX_QUEUED_BYTES, WIRE_TARGET};

/// What a client answers a request with.
pub(super) type Outcome = Result<Value, ResponseError>;

/// The sending side of a session, shared by its handlers, jobs and log.
///
/// Messages leave in the order they were queued, so a response follows the progress its request
/// reported before it. Sending never waits. The bound holds because the session stops handling
/// messages at the limit, and what the server sends by itself gives way there: a log message is
/// dropped, and a report replaces the one it supersedes.
#[derive(Clone, Default)]
pub(crate) struct Link(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Wakes the task that runs the session.
    task: AtomicWaker,
}

#[derive(Default)]
struct State {
    /// The framed messages by the order they leave in.
    queue: BTreeMap<u64, Queued>,
    next_place: u64,
    bytes: usize,
    /// Where the newest queued report of a subject is.
    reports: FxHashMap<Subject, u64>,
    /// The log messages dropped since the client was last told.
    dropped: usize,
    /// The server's requests by ID.
    waiting: FxHashMap<i32, Waiting>,
    next_id: i32,
    closed: bool,
}

struct Queued {
    frame: Vec<u8>,
    subject: Option<Subject>,
}

struct Waiting {
    answer: oneshot::Sender<Outcome>,
    /// Whether the client's answer has been read, though not yet handled.
    answered: bool,
}

/// What a report is about. A newer report of the same subject makes an older one pointless.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Subject {
    Diagnostics(String),
    Progress(String),
}

/// What happens to a message the server sends by itself while the queue is at its limit.
enum Yielding {
    Never,
    Dropped,
    Replaced(Subject),
}

impl Yielding {
    fn of(method: &str, params: &Value) -> Self {
        match method {
            "window/logMessage" | "$/logTrace" | "telemetry/event" => Self::Dropped,
            "textDocument/publishDiagnostics" => {
                Self::Replaced(Subject::Diagnostics(params["uri"].to_string()))
            }
            "$/progress" if params["value"]["kind"] == "report" => {
                Self::Replaced(Subject::Progress(params["token"].to_string()))
            }
            _ => Self::Never,
        }
    }
}

/// A message of the server as it is written.
#[derive(Serialize)]
struct Outgoing<'a> {
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i32>,
    method: &'a str,
    #[serde(skip_serializing_if = "Value::is_null")]
    params: &'a Value,
}

impl Outgoing<'_> {
    fn frame(&self) -> serde_json::Result<Vec<u8>> {
        let body = serde_json::to_vec(self)?;
        trace(&body);
        Ok(encode(&body))
    }
}

/// Log a body the transport sends by itself. `async-lsp` logs what passes through it.
fn trace(body: &[u8]) {
    tracing::trace!(target: WIRE_TARGET, message = %String::from_utf8_lossy(body), "outgoing");
}

impl State {
    fn at_limit(&self) -> bool {
        self.queue.len() >= MAX_QUEUED || self.bytes >= MAX_QUEUED_BYTES
    }

    fn push(&mut self, frame: Vec<u8>, subject: Option<Subject>) {
        let place = self.next_place;
        self.next_place += 1;
        self.bytes += frame.len();
        if let Some(subject) = &subject {
            self.reports.insert(subject.clone(), place);
        }
        self.queue.insert(place, Queued { frame, subject });
    }

    fn remove(&mut self, place: u64) {
        if let Some(removed) = self.queue.remove(&place) {
            self.bytes -= removed.frame.len();
        }
    }

    /// The next message to write.
    fn pop(&mut self) -> Option<Vec<u8>> {
        let (place, Queued { frame, subject }) = self.queue.pop_first()?;
        self.bytes -= frame.len();
        if let Some(subject) = subject
            && self.reports.get(&subject) == Some(&place)
        {
            self.reports.remove(&subject);
        }
        Some(frame)
    }
}

impl Link {
    /// Queue a notification for the client.
    pub(crate) fn notify(&self, method: &str, params: &Value) -> async_lsp::Result<()> {
        let yielding = Yielding::of(method, params);
        {
            let mut state = self.0.state.lock();
            if state.closed {
                return Err(async_lsp::Error::ServiceStopped);
            }
            if matches!(yielding, Yielding::Dropped) && state.at_limit() {
                state.dropped += 1;
                return Ok(());
            }
        }
        // Serialize and log without the lock, which every sender of the session shares.
        let frame = Outgoing {
            jsonrpc: "2.0",
            id: None,
            method,
            params,
        }
        .frame()?;
        let mut state = self.0.state.lock();
        if state.closed {
            return Err(async_lsp::Error::ServiceStopped);
        }
        let subject = match yielding {
            Yielding::Never | Yielding::Dropped => None,
            Yielding::Replaced(subject) => {
                if state.at_limit()
                    && let Some(place) = state.reports.remove(&subject)
                {
                    state.remove(place);
                }
                Some(subject)
            }
        };
        state.push(frame, subject);
        drop(state);
        self.0.task.wake();
        Ok(())
    }

    /// Queue a request for the client. The channel closes without an answer when the session ends.
    pub(crate) fn request(
        &self,
        method: &str,
        params: &Value,
    ) -> async_lsp::Result<oneshot::Receiver<Outcome>> {
        let (answer, answered) = oneshot::channel();
        let id = {
            let mut state = self.0.state.lock();
            if state.closed {
                return Err(async_lsp::Error::ServiceStopped);
            }
            let mut id = state.next_id;
            while state.waiting.contains_key(&id) {
                id = id.wrapping_add(1);
            }
            state.next_id = id.wrapping_add(1);
            // Nobody waits for these any more, and the client may never answer them.
            state
                .waiting
                .retain(|_, waiting| !waiting.answer.is_closed());
            state.waiting.insert(
                id,
                Waiting {
                    answer,
                    answered: false,
                },
            );
            id
        };
        let outgoing = Outgoing {
            jsonrpc: "2.0",
            id: Some(id),
            method,
            params,
        };
        match outgoing.frame() {
            Ok(frame) => self.queue(frame),
            Err(error) => {
                self.0.state.lock().waiting.remove(&id);
                return Err(error.into());
            }
        }
        Ok(answered)
    }

    /// Queue the body of a response the transport gives by itself.
    pub(super) fn answer(&self, body: &[u8]) {
        trace(body);
        self.queue(encode(body));
    }

    /// Queue a framed message that is never dropped, unless the session has ended.
    fn queue(&self, frame: Vec<u8>) {
        let mut state = self.0.state.lock();
        if !state.closed {
            state.push(frame, None);
        }
        drop(state);
        self.0.task.wake();
    }

    /// Whether so much waits for the client that the session must not add to it.
    pub(super) fn at_limit(&self) -> bool {
        self.0.state.lock().at_limit()
    }

    /// Whether anything waits for the client.
    pub(super) fn has_output(&self) -> bool {
        !self.0.state.lock().queue.is_empty()
    }

    /// Whether a request of the server waits for an answer that hasn't been read.
    pub(super) fn awaits_answer(&self) -> bool {
        let state = self.0.state.lock();
        let mut waiting = state.waiting.values();
        waiting.any(|waiting| !waiting.answered && !waiting.answer.is_closed())
    }

    /// Whether the client's answer to request `id` is its first, and so will be handled.
    pub(super) fn claim(&self, id: i32) -> bool {
        self.0
            .state
            .lock()
            .waiting
            .get_mut(&id)
            .is_some_and(|waiting| !std::mem::replace(&mut waiting.answered, true))
    }

    /// Give request `id` its answer.
    pub(super) fn resolve(&self, id: i32, outcome: Outcome) {
        let waiting = self.0.state.lock().waiting.remove(&id);
        if let Some(waiting) = waiting {
            // The caller may have stopped waiting.
            waiting.answer.send(outcome).ok();
        }
    }

    /// Refuse everything from now on. What is queued can still be written.
    pub(crate) fn close(&self) {
        let waiting = {
            let mut state = self.0.state.lock();
            state.closed = true;
            std::mem::take(&mut state.waiting)
        };
        drop(waiting);
    }

    /// Wake `task` when something is queued.
    pub(super) fn register(&self, task: &Waker) {
        self.0.task.register(task);
    }

    /// The next message to write. Once the client has caught up, it learns how much of the log it
    /// missed.
    fn next(&self) -> Option<Vec<u8>> {
        let mut state = self.0.state.lock();
        if let Some(frame) = state.pop() {
            return Some(frame);
        }
        let dropped = std::mem::take(&mut state.dropped);
        drop(state);
        if dropped == 0 {
            return None;
        }
        let message =
            format!("{dropped} log messages were dropped while the client wasn't reading");
        let warning = Outgoing {
            jsonrpc: "2.0",
            id: None,
            method: "window/logMessage",
            params: &json!({"type": 2, "message": message}),
        };
        warning.frame().ok()
    }

    #[cfg(test)]
    pub(super) fn queued(&self) -> (usize, usize) {
        let state = self.0.state.lock();
        (state.queue.len(), state.bytes)
    }
}

/// Where the main loop writes. All it sends are the responses to the client's requests, each
/// flushed as one frame, and the queue takes them at once.
pub(super) struct Responses {
    link: Link,
    frame: Vec<u8>,
}

impl Responses {
    pub(super) fn new(link: Link) -> Self {
        Self {
            link,
            frame: Vec::new(),
        }
    }
}

impl AsyncWrite for Responses {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.frame.extend_from_slice(bytes);
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        let frame = std::mem::take(&mut self.frame);
        if !frame.is_empty() {
            self.link.queue(frame);
        }
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

/// Writes a link's queue to the client.
#[derive(Default)]
pub(super) struct Writer {
    frame: Vec<u8>,
    written: usize,
    unflushed: bool,
    /// Whether the client has taken anything since this was last cleared.
    pub(super) progressed: bool,
}

impl Writer {
    /// Writes until the client takes no more or, when it is ready, until nothing is left.
    pub(super) fn poll_write(
        &mut self,
        cx: &mut Context<'_>,
        mut output: Pin<&mut impl AsyncWrite>,
        link: &Link,
    ) -> Poll<io::Result<()>> {
        loop {
            if self.written == self.frame.len() {
                self.written = 0;
                self.frame = link.next().unwrap_or_default();
                if self.frame.is_empty() {
                    if self.unflushed {
                        ready!(output.as_mut().poll_flush(cx))?;
                        self.unflushed = false;
                    }
                    return Poll::Ready(Ok(()));
                }
            }
            let size = ready!(output.as_mut().poll_write(cx, &self.frame[self.written..]))?;
            if size == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.written += size;
            self.unflushed = true;
            self.progressed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-9812: a request whose caller stopped waiting isn't kept for a client that never answers.
    #[test]
    fn abandoned_requests_are_forgotten() {
        let link = Link::default();
        for _ in 0..3 {
            drop(link.request("test/ask", &Value::Null).unwrap());
        }
        let mut answered = link.request("test/ask", &Value::Null).unwrap();
        assert_eq!(link.0.state.lock().waiting.len(), 1);
        link.resolve(3, Ok(Value::Bool(true)));
        assert!(matches!(answered.try_recv(), Ok(Ok(Value::Bool(true)))));
    }
}
