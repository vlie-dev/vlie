// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The way from the client: the messages read ahead, and when each reaches the handlers.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use async_lsp::{ErrorCode, RequestId, ResponseError};
use futures::{AsyncBufRead, AsyncRead};
use parking_lot::Mutex;
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;
use vlie_ipc::jsonrpc::{Envelope, Frame, FrameDecoder, Id, Rejection, encode};

use super::link::{Link, Outcome};
use super::{MAX_IN_FLIGHT, MAX_READ_AHEAD, MAX_READ_AHEAD_BYTES, WIRE_TARGET};
use crate::ServerError;
use crate::concurrency::Ongoing;

/// The messages read ahead of the handlers.
///
/// They leave in the order they came. Only a cancellation is handled as it is read, so it reaches
/// its request whether that runs or still waits here.
pub(super) struct Inlet {
    link: Link,
    ongoing: Ongoing,
    items: VecDeque<Item>,
    bytes: usize,
    /// How many of `items` are responses.
    responses: usize,
    /// Whether nothing more is read.
    ended: bool,
    /// Why the input ended, unless the client closed it.
    fault: Option<ServerError>,
    /// Whether the session is about to end, so that no limit holds the last messages back.
    ending: bool,
    /// Whether a message has left since the client's output was last written.
    delivered: bool,
}

/// A message that waits.
enum Item {
    Request {
        id: RequestId,
        cancellable: bool,
        body: Vec<u8>,
    },
    Notification(Vec<u8>),
    Response {
        id: i32,
        outcome: Outcome,
        size: usize,
    },
    /// The error response to a message the handlers don't see.
    Refused(Vec<u8>),
}

impl Item {
    fn size(&self) -> usize {
        match self {
            Self::Request { body, .. } | Self::Notification(body) | Self::Refused(body) => {
                body.len()
            }
            Self::Response { size, .. } => *size,
        }
    }
}

/// What the main loop gets next.
enum Next {
    Frame(Vec<u8>),
    Wait,
    End,
}

/// The parameters of `$/cancelRequest`.
#[derive(Deserialize)]
struct CancelParams {
    id: RequestId,
}

impl Inlet {
    pub(super) fn new(link: Link, ongoing: Ongoing) -> Self {
        Self {
            link,
            ongoing,
            items: VecDeque::new(),
            bytes: 0,
            responses: 0,
            ended: false,
            fault: None,
            ending: false,
            delivered: false,
        }
    }

    fn is_full(&self) -> bool {
        self.items.len() >= MAX_READ_AHEAD || self.bytes >= MAX_READ_AHEAD_BYTES
    }

    /// Why the input ended, if it broke.
    pub(super) fn take_fault(&mut self) -> Option<ServerError> {
        self.fault.take()
    }

    /// Let the next message leave before the client's output is written.
    pub(super) fn written(&mut self) {
        self.delivered = false;
    }

    fn end(&mut self, fault: Option<ServerError>) {
        self.ended = true;
        self.ending = true;
        self.fault = fault;
    }

    fn push(&mut self, item: Item) {
        self.bytes += item.size();
        self.items.push_back(item);
    }

    fn pop(&mut self) -> Option<Item> {
        let item = self.items.pop_front()?;
        self.bytes -= item.size();
        Some(item)
    }

    /// Take one message from the client.
    fn accept(&mut self, frame: Frame) {
        let envelope = match Envelope::read(&frame) {
            Ok(envelope) => envelope,
            Err(rejection) => return self.refuse(&rejection),
        };
        // The main loop decodes a request or a notification as a whole, and one it can't decode
        // would end the session. Of an answer it gets only the outcome.
        if matches!(
            envelope,
            Envelope::Request { .. } | Envelope::Notification { .. }
        ) && let Err(error) = serde_json::from_slice::<Decodable>(&frame.body)
        {
            return self.refuse(&envelope.reject(error.to_string()));
        }
        match envelope {
            Envelope::Request { id, ref method, .. } => {
                let Some(id) = request_id(id) else {
                    return self.refuse(&envelope.reject("the request ID can't be read"));
                };
                let cancellable = crate::concurrency::is_cancellable(method);
                self.push(Item::Request {
                    id,
                    cancellable,
                    body: frame.body,
                });
            }
            Envelope::Notification { method, params } if method == "$/cancelRequest" => {
                trace(&frame.body);
                self.cancel(params);
            }
            Envelope::Notification { method, params } => {
                if method == "exit" && params.is_none_or(|params| params.get() == "null") {
                    self.ended = true;
                    self.ending = true;
                }
                self.push(Item::Notification(frame.body));
            }
            Envelope::Response { id, outcome } => {
                trace(&frame.body);
                let outcome = match outcome {
                    Ok(result) => serde_json::from_str(result.get()).map(Ok),
                    Err(error) => serde_json::from_str(error.get()).map(Err),
                };
                let outcome = match outcome {
                    Ok(outcome) => outcome,
                    Err(error) => return self.refuse(&envelope.reject(error.to_string())),
                };
                let request = match request_id(id) {
                    Some(RequestId::Number(id)) if self.link.claim(id) => id,
                    _ => {
                        tracing::warn!(id = id.raw(), "ignored a response to no open request");
                        return;
                    }
                };
                self.responses += 1;
                self.push(Item::Response {
                    id: request,
                    outcome,
                    size: frame.body.len(),
                });
            }
            Envelope::Report { error } => {
                trace(&frame.body);
                tracing::warn!(error = error.get(), "the client couldn't read a message");
            }
        }
    }

    /// Answer a message the handlers can't take, and end the request an invalid response names.
    fn refuse(&mut self, rejection: &Rejection) {
        tracing::warn!(error = %rejection, "refused an invalid message");
        if let Some(id) = rejection
            .response_to
            .as_ref()
            .and_then(serde_json::Value::as_i64)
            && let Ok(id) = i32::try_from(id)
            && self.link.claim(id)
        {
            let error = ResponseError::new(ErrorCode(rejection.code), rejection);
            self.link.resolve(id, Err(error));
        }
        if self.link.at_limit() {
            self.push(Item::Refused(rejection.answer()));
        } else {
            self.link.answer(&rejection.answer());
        }
    }

    /// End a request that runs, or answer one that still waits.
    fn cancel(&mut self, params: Option<&RawValue>) {
        // Serde would also read the struct from an array.
        let params = params
            .map(RawValue::get)
            .filter(|params| params.starts_with('{'));
        let Some(CancelParams { id }) = params.and_then(|p| serde_json::from_str(p).ok()) else {
            tracing::warn!(
                "ignored a malformed $/cancelRequest; supply an object with a request ID"
            );
            return;
        };
        if self.ongoing.cancel(&id) {
            return;
        }
        let waits = |item: &Item| matches!(item, Item::Request { id: waiting, cancellable: true, .. } if *waiting == id);
        while let Some(place) = self.items.iter().position(waits) {
            let answer = refusal(
                &id,
                ErrorCode::REQUEST_CANCELLED,
                "client cancelled the request",
            );
            if self.link.at_limit() {
                // Answered once the client reads again.
                let refused = Item::Refused(answer);
                self.bytes += refused.size();
                let request = std::mem::replace(&mut self.items[place], refused);
                self.bytes -= request.size();
            } else if let Some(request) = self.items.remove(place) {
                self.bytes -= request.size();
                self.link.answer(&answer);
            }
        }
    }

    /// The next message the main loop may have.
    fn next(&mut self) -> Next {
        loop {
            if !self.ending && self.link.at_limit() {
                return Next::Wait;
            }
            let overloaded = !self.ending
                && self.responses == 0
                && matches!(self.items.front(), Some(Item::Request { .. }))
                && self.ongoing.len() >= MAX_IN_FLIGHT;
            // A request that runs may wait for an answer of the client. One that has been read is
            // reached by going on; one that hasn't needs room to be read.
            let stuck = overloaded && self.is_full() && self.link.awaits_answer();
            if overloaded && !stuck {
                return Next::Wait;
            }
            match self.pop() {
                None if self.ended => return Next::End,
                None => return Next::Wait,
                Some(Item::Request { id, .. }) if stuck => self.link.answer(&refusal(
                    &id,
                    ErrorCode::REQUEST_FAILED,
                    "too many requests are in flight while the server waits for the client",
                )),
                Some(Item::Request { body, .. } | Item::Notification(body)) => {
                    self.delivered = true;
                    return Next::Frame(encode(&body));
                }
                Some(Item::Response { id, outcome, .. }) => {
                    self.responses -= 1;
                    self.link.resolve(id, outcome);
                }
                Some(Item::Refused(answer)) => self.link.answer(&answer),
            }
        }
    }
}

/// The body of the error response to request `id`.
fn refusal(id: &RequestId, code: ErrorCode, message: &str) -> Vec<u8> {
    let error = serde_json::json!({
        "jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}
    });
    error.to_string().into_bytes()
}

fn request_id(id: Id<'_>) -> Option<RequestId> {
    serde_json::from_str(id.raw()).ok()
}

/// Log a body the main loop doesn't see. `async-lsp` logs the others.
fn trace(body: &[u8]) {
    tracing::trace!(target: WIRE_TARGET, message = %String::from_utf8_lossy(body), "incoming");
}

/// A message whose every value the main loop can decode. Reading an [`Envelope`] skips over the
/// payloads, which leaves their nesting, numbers and escapes unchecked.
struct Decodable;

impl<'de> Deserialize<'de> for Decodable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(DecodableVisitor)
    }
}

struct DecodableVisitor;

impl<'de> Visitor<'de> for DecodableVisitor {
    type Value = Decodable;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Decodable, E> {
        Ok(Decodable)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Decodable, E> {
        Ok(Decodable)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Decodable, E> {
        Ok(Decodable)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Decodable, E> {
        Ok(Decodable)
    }

    fn visit_str<E>(self, _: &str) -> Result<Decodable, E> {
        Ok(Decodable)
    }

    fn visit_unit<E>(self) -> Result<Decodable, E> {
        Ok(Decodable)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Decodable, A::Error> {
        while items.next_element::<Decodable>()?.is_some() {}
        Ok(Decodable)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<Decodable, A::Error> {
        while members.next_entry::<Decodable, Decodable>()?.is_some() {}
        Ok(Decodable)
    }
}

/// Reads the client's stream into an [`Inlet`].
#[derive(Default)]
pub(super) struct Reader {
    decoder: FrameDecoder,
    /// Whether it stopped for want of room.
    stalled: bool,
}

impl Reader {
    /// Whether it can go on after it stopped for want of room.
    pub(super) fn may_resume(&self, inlet: &Inlet) -> bool {
        self.stalled && !inlet.is_full()
    }

    /// Reads until the stream has no more for now, the inlet is full, or the handlers and the
    /// writer should have their turn. A client can always have more of the messages that take no
    /// room, such as cancellations.
    pub(super) fn read(
        &mut self,
        cx: &mut Context<'_>,
        mut input: Pin<&mut impl AsyncBufRead>,
        inlet: &mut Inlet,
    ) {
        for _ in 0..MAX_READ_AHEAD {
            if inlet.ended {
                return;
            }
            self.stalled = inlet.is_full();
            if self.stalled {
                return;
            }
            match self.decoder.next_frame() {
                Ok(Some(frame)) => {
                    inlet.accept(frame);
                    continue;
                }
                Ok(None) => {}
                Err(error) => return inlet.end(Some(error.into())),
            }
            match input.as_mut().poll_fill_buf(cx) {
                Poll::Pending => return,
                Poll::Ready(Ok([])) => {
                    return inlet.end(self.decoder.finish().err().map(Into::into));
                }
                Poll::Ready(Ok(bytes)) => {
                    self.decoder.push(bytes);
                    let size = bytes.len();
                    input.as_mut().consume(size);
                }
                Poll::Ready(Err(error)) => {
                    return inlet.end(Some(async_lsp::Error::Io(error).into()));
                }
            }
        }
        cx.waker().wake_by_ref();
    }
}

/// Where the main loop reads: the messages it may have, framed again.
///
/// The main loop asks for a message only when it has dispatched the one before, so what a message
/// changed is in place before the next one, an answer to the server included, is handled.
pub(super) struct Inbox {
    inlet: Arc<Mutex<Inlet>>,
    frame: Vec<u8>,
    read: usize,
}

impl Inbox {
    pub(super) fn new(inlet: Arc<Mutex<Inlet>>) -> Self {
        Self {
            inlet,
            frame: Vec::new(),
            read: 0,
        }
    }
}

impl AsyncBufRead for Inbox {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<&[u8]>> {
        let this = self.get_mut();
        if this.read == this.frame.len() {
            let mut inlet = this.inlet.lock();
            if inlet.delivered && inlet.link.has_output() {
                // Write what the last message caused before handling another.
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            this.read = 0;
            this.frame = match inlet.next() {
                Next::Frame(frame) => frame,
                Next::End => Vec::new(),
                // The session's task polls again when a limit no longer holds.
                Next::Wait => {
                    this.frame = Vec::new();
                    return Poll::Pending;
                }
            };
        }
        Poll::Ready(Ok(&this.frame[this.read..]))
    }

    fn consume(self: Pin<&mut Self>, size: usize) {
        self.get_mut().read += size;
    }
}

impl AsyncRead for Inbox {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let available = ready!(self.as_mut().poll_fill_buf(cx))?;
        let size = available.len().min(buffer.len());
        buffer[..size].copy_from_slice(&available[..size]);
        self.consume(size);
        Poll::Ready(Ok(size))
    }
}
