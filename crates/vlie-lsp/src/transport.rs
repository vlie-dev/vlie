// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The session transport: both byte streams of a session, and what passes between them and the
//! handlers.
//!
//! It frames, validates and admits what the client sends, and queues and writes what the server
//! sends, within the limits this module names. `async-lsp`'s main loop dispatches between the two:
//! it polls the request futures, calls the Tower stack and delivers the server's own events. It
//! reads the messages admitted for it from an `Inbox` and hands its responses to a `Responses`
//! sink, so it never touches the client's streams and never waits for the client.

use std::future::poll_fn;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use async_lsp::{LspService, MainLoop, ResponseError};
use futures::{AsyncBufRead, AsyncWrite, pin_mut};
use parking_lot::Mutex;
use serde_json::Value;
pub use vlie_ipc::jsonrpc::{
    Envelope, Frame, FrameDecoder, FrameError, INTERNAL_ERROR, MAX_BODY, MAX_HEADER, Rejection,
    encode,
};

use crate::ServerError;
use crate::bridge::Client;
use crate::capabilities::CapabilityFilter;

mod inlet;
mod link;
#[cfg(test)]
mod tests;

pub(crate) use link::Link;

use inlet::{Inbox, Inlet, Reader};
use link::{Responses, Writer};

/// The `tracing` target of the events that carry each message. The client's own log leaves it out,
/// because a message about a sent message would be logged as sent without end.
pub(crate) const WIRE_TARGET: &str = "vlie_lsp::wire";

/// How many messages wait for the handlers before the session stops reading. It leaves room to see
/// a `$/cancelRequest` behind the messages an editor sends in one burst.
const MAX_READ_AHEAD: usize = 256;

/// How many bytes of messages wait for the handlers before the session stops reading.
const MAX_READ_AHEAD_BYTES: usize = 16 * 1024 * 1024;

/// How many requests run at once. An editor has a few dozen in flight, so a client that reaches
/// this is flooding the server.
const MAX_IN_FLIGHT: usize = 1024;

/// How many messages wait for the client before the session stops handling its messages.
const MAX_QUEUED: usize = 1024;

/// How many bytes wait for the client before the session stops handling its messages.
const MAX_QUEUED_BYTES: usize = 16 * 1024 * 1024;

/// How long a session that ends waits for its client to take the last messages, within the time
/// REQ-9959 gives the process to exit.
const DRAIN: Duration = Duration::from_secs(2);

/// A service with a client's streams to serve.
pub struct Session<S: LspService> {
    main_loop: MainLoop<S>,
    client: Client,
    open: Open,
}

/// Closes the link when its session ends, however it ends.
struct Open(Link);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl<S> Session<S>
where
    S: LspService<Response = Value>,
    ResponseError: From<S::Error>,
{
    /// A session of the service `build` makes from its client, and another handle on that client.
    pub fn new(build: impl FnOnce(Client) -> S) -> (Self, Client) {
        let shared = crate::bridge::Shared::new(Arc::new(CapabilityFilter::new()));
        let (main_loop, socket) =
            MainLoop::new_server(|socket| build(Client::connect(socket, shared.clone())));
        let client = Client::connect(socket, shared);
        let session = Self {
            main_loop,
            open: Open(client.link().clone()),
            client: client.clone(),
        };
        (session, client)
    }

    /// Serves the client behind `input` and `output` until a handler ends the session or one of the
    /// streams does.
    ///
    /// # Errors
    ///
    /// Returns an error when the client leaves without `exit`, a stream fails or the client breaks
    /// the framing.
    pub async fn run(
        self,
        input: impl AsyncBufRead,
        output: impl AsyncWrite,
    ) -> Result<(), ServerError> {
        // `open` closes the link when this future ends or is dropped.
        let Self {
            main_loop,
            client,
            open,
        } = self;
        let link = &open.0;
        let inlet = Arc::new(Mutex::new(Inlet::new(
            link.clone(),
            client.ongoing().clone(),
        )));
        let dispatch = main_loop.run(Inbox::new(inlet.clone()), Responses::new(link.clone()));
        pin_mut!(input, output, dispatch);
        let mut reader = Reader::default();
        let mut writer = Writer::default();
        let served = poll_fn(|cx| {
            link.register(cx.waker());
            reader.read(cx, input.as_mut(), &mut inlet.lock());
            if let Poll::Ready(served) = dispatch.as_mut().poll(cx) {
                return Poll::Ready(served);
            }
            let written = writer.poll_write(cx, output.as_mut(), link);
            let mut inlet = inlet.lock();
            inlet.written();
            // Progress on one side can lift the limit that holds the other back.
            if std::mem::take(&mut writer.progressed) || reader.may_resume(&inlet) {
                cx.waker().wake_by_ref();
            }
            match written {
                Poll::Ready(Err(error)) => Poll::Ready(Err(async_lsp::Error::Io(error))),
                Poll::Ready(Ok(())) | Poll::Pending => Poll::Pending,
            }
        })
        .await;
        link.close();
        if !matches!(served, Err(async_lsp::Error::Io(_))) {
            let rest = poll_fn(|cx| writer.poll_write(cx, output.as_mut(), link));
            // A client that has gone or doesn't read gets no more.
            tokio::time::timeout(DRAIN, rest).await.ok();
        }
        match inlet.lock().take_fault() {
            Some(fault) => Err(fault),
            None => Ok(served?),
        }
    }
}
