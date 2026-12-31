// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sending `gen-lsp-types` messages through `async-lsp`'s sockets.
//!
//! `async-lsp`'s `ClientSocket::request` and `notify` are generic over the
//! `lsp-types` traits, which carry only a method name and two serde types. A
//! zero-sized adapter implements those traits for any `gen-lsp-types`
//! message, so the server uses one set of protocol types, the 3.18 ones, and
//! `lsp-types` stays an implementation detail of the transport (ADR-0440).
//!
//! Every message the server sends goes through [`Client`], which passes its
//! parameters through the capability filter first (REQ-9819, REQ-9820).

use std::marker::PhantomData;
use std::sync::Arc;

use async_lsp::ClientSocket;
use async_lsp::lsp_types;
use gen_lsp_types::{Notification, ProgressToken, Request};
use serde_json::Value;

use crate::capabilities::CapabilityFilter;
use crate::partial::{PartialSender, Streams};

/// A `gen-lsp-types` request with already-filtered JSON parameters, seen
/// through `lsp-types`' trait.
struct Req<R>(PhantomData<R>);

impl<R: Request> lsp_types::request::Request for Req<R> {
    type Params = Value;
    type Result = R::Result;
    const METHOD: &'static str = R::METHOD.as_str();
}

/// A `gen-lsp-types` notification with already-filtered JSON parameters.
struct Notif<N>(PhantomData<N>);

impl<N: Notification> lsp_types::notification::Notification for Notif<N> {
    type Params = Value;
    const METHOD: &'static str = N::METHOD.as_str();
}

/// The server's handle on the client: typed sends in `gen-lsp-types` terms,
/// each through the capability filter.
#[derive(Clone)]
pub struct Client {
    socket: ClientSocket,
    filter: Arc<CapabilityFilter>,
    partials: Streams,
}

impl Client {
    /// A handle sending through `socket`, filtered by `filter`.
    pub fn new(socket: ClientSocket, filter: Arc<CapabilityFilter>) -> Self {
        Client { socket, filter, partials: Streams::default() }
    }

    /// The capability filter every outgoing message passes.
    pub fn filter(&self) -> &Arc<CapabilityFilter> {
        &self.filter
    }

    /// Reserve and release partial-result streams at the middleware boundary.
    pub(crate) fn partials(&self) -> &Streams {
        &self.partials
    }

    /// Capture this request's stream in its synchronous handler, before
    /// the work can outlive the request or the token is reused.
    pub(crate) fn partial_sender(&self, token: ProgressToken) -> Option<PartialSender> {
        self.partials.sender(self, token)
    }

    /// Send request `R` to the client and wait for its answer.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the parameters don't serialize, the main loop has
    /// stopped or the client answers with an error.
    pub async fn request<R: Request>(&self, params: R::Params) -> async_lsp::Result<R::Result> {
        let mut value = serde_json::to_value(params)?;
        self.filter.apply(R::METHOD.as_str(), &mut value);
        self.socket.request::<Req<R>>(value).await
    }

    /// Send notification `N` to the client.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the parameters don't serialize or the main loop has
    /// stopped.
    pub fn notify<N: Notification>(&self, params: N::Params) -> async_lsp::Result<()> {
        let mut value = serde_json::to_value(params)?;
        self.filter.apply(N::METHOD.as_str(), &mut value);
        self.socket.notify::<Notif<N>>(value)
    }

    /// Queue `event` for the server's own event handlers.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the main loop has stopped.
    pub fn emit<E: Send + 'static>(&self, event: E) -> async_lsp::Result<()> {
        self.socket.emit(event)
    }

    /// The raw socket, for the layers that take one.
    pub(crate) fn socket(&self) -> &ClientSocket {
        &self.socket
    }
}
