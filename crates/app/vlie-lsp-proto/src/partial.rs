// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Keeps a request's response behind its partial results (`REQ-9827`,
//! `SPC-0260`).
//!
//! A request with a `partialResultToken` reports its results through
//! `$/progress` and answers with an empty result, and a client stops
//! listening to the token once it has the answer. The transport writes what
//! the server sends in the order it was sent, so the answer follows the
//! results if they were all sent before it. A stream therefore closes when
//! its request ends, including when it is canceled or panics. Detached
//! workers cannot send late progress or send to a subsequent request that
//! reuses the same token.

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use gen_lsp_types::{ProgressNotification, ProgressParams, ProgressToken};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use tower::{Layer, Service};

use crate::bridge::Client;

/// The partial-result requests in the LSP 3.18 metaModel. An unknown
/// extension field on another request cannot reserve a real request's token.
fn permits_partial_results(method: &str) -> bool {
    matches!(
        method,
        "callHierarchy/incomingCalls"
            | "callHierarchy/outgoingCalls"
            | "textDocument/codeAction"
            | "textDocument/codeLens"
            | "textDocument/colorPresentation"
            | "textDocument/completion"
            | "textDocument/declaration"
            | "textDocument/definition"
            | "textDocument/diagnostic"
            | "textDocument/documentColor"
            | "textDocument/documentHighlight"
            | "textDocument/documentLink"
            | "textDocument/documentSymbol"
            | "textDocument/foldingRange"
            | "textDocument/implementation"
            | "textDocument/inlayHint"
            | "textDocument/inlineCompletion"
            | "textDocument/inlineValue"
            | "textDocument/moniker"
            | "textDocument/references"
            | "textDocument/selectionRange"
            | "textDocument/semanticTokens/full"
            | "textDocument/semanticTokens/full/delta"
            | "textDocument/semanticTokens/range"
            | "textDocument/typeDefinition"
            | "typeHierarchy/subtypes"
            | "typeHierarchy/supertypes"
            | "workspace/diagnostic"
            | "workspace/symbol"
    )
}

/// The identity and lifetime of a single streaming request. The lock
/// orders queued progress against ending the stream.
struct Active {
    method: String,
    open: Mutex<bool>,
}

/// The tokens reserved by a connection, only while their requests live.
#[derive(Clone, Default)]
pub struct Streams(Arc<Mutex<FxHashMap<ProgressToken, Arc<Active>>>>);

impl Streams {
    /// Reserve a token until this request's response, or refuse a token that
    /// already belongs to an in-flight request.
    pub fn register(&self, token: ProgressToken, method: &str) -> Option<StreamGuard> {
        let mut streams = self.0.lock();
        if streams.contains_key(&token) {
            return None;
        }
        let active = Arc::new(Active {
            method: method.to_owned(),
            open: Mutex::new(true),
        });
        streams.insert(token.clone(), active.clone());
        Some(StreamGuard {
            streams: self.clone(),
            token,
            active,
        })
    }

    /// Capture the stream's identity before its handler dispatches work.
    pub fn sender(&self, client: &Client, token: ProgressToken) -> Option<PartialSender> {
        let active = self.0.lock().get(&token)?.clone();
        Some(PartialSender {
            client: client.clone(),
            token,
            active,
        })
    }
}

pub struct StreamGuard {
    streams: Streams,
    token: ProgressToken,
    active: Arc<Active>,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        *self.active.open.lock() = false;
        let mut streams = self.streams.0.lock();
        streams.remove(&self.token);
        // Keep a small allocation for later sequential requests, and shrink
        // geometrically only once a burst has made the map large.
        if streams.capacity() > 64 && streams.len().saturating_mul(4) < streams.capacity() {
            streams.shrink_to_fit();
        }
    }
}

/// A sender owned by one request, never by the next request that happens
/// to use the same token. Workers may keep this after cancellation, but
/// once its guard closes it can queue no more progress.
#[derive(Clone)]
pub struct PartialSender {
    client: Client,
    token: ProgressToken,
    active: Arc<Active>,
}

impl PartialSender {
    /// Send a filtered partial result, or `false` once the stream closes.
    pub fn send<T: serde::Serialize + ?Sized>(&self, value: &T) -> Result<bool, ResponseError> {
        if !*self.active.open.lock() {
            return Ok(false);
        }
        let mut value = serde_json::to_value(value)
            .map_err(|error| ResponseError::new(ErrorCode::INTERNAL_ERROR, error))?;
        self.client.filter().apply(&self.active.method, &mut value);
        // Serialize the payload and apply its capability filter before the
        // lock. Holding it across the send orders that message before
        // closing the stream, and hence before the response.
        let open = self.active.open.lock();
        if !*open {
            return Ok(false);
        }
        self.client
            .notify::<ProgressNotification>(ProgressParams {
                token: self.token.clone(),
                value,
            })
            .map_err(|error| ResponseError::new(ErrorCode::INTERNAL_ERROR, error))?;
        Ok(true)
    }
}

/// Builds [`PartialResults`] layers.
#[derive(Clone)]
pub struct PartialResultsLayer {
    client: Client,
}

impl PartialResultsLayer {
    /// A layer that reserves the streams of `client`.
    pub fn new(client: Client) -> Self {
        PartialResultsLayer { client }
    }
}

impl<S> Layer<S> for PartialResultsLayer {
    type Service = PartialResults<S>;

    fn layer(&self, inner: S) -> Self::Service {
        PartialResults {
            inner,
            client: self.client.clone(),
        }
    }
}

/// Middleware that ends the stream of a request with a partial result token
/// before it is answered, whether the answer is a result or an error.
pub struct PartialResults<S> {
    inner: S,
    client: Client,
}

impl<S> Service<AnyRequest> for PartialResults<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
    S::Response: Send,
{
    type Response = S::Response;
    type Error = ResponseError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, ResponseError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        let Some(token) = request
            .params
            .get("partialResultToken")
            .filter(|_| permits_partial_results(&request.method))
        else {
            return Box::pin(self.inner.call(request));
        };
        let token = match serde_json::from_value::<ProgressToken>(token.clone()) {
            Ok(token) => token,
            Err(error) => {
                return Box::pin(async move {
                    Err(ResponseError::new(ErrorCode::INVALID_PARAMS, error))
                });
            }
        };
        let Some(guard) = self.client.partials().register(token, &request.method) else {
            return Box::pin(async {
                Err(ResponseError::new(
                    ErrorCode::INVALID_PARAMS,
                    "partial result token is already in flight; use a unique token",
                ))
            });
        };
        let answered = self.inner.call(request);
        Box::pin(async move {
            let answer = answered.await;
            drop(guard);
            answer
        })
    }
}

impl<S> LspService for PartialResults<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
    S::Response: Send,
{
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.notify(notification)
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.emit(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_streams_reuse_small_allocations_and_reclaim_bursts() {
        let streams = Streams::default();
        let register = |id| {
            streams
                .register(ProgressToken::Int(id), "textDocument/references")
                .unwrap()
        };
        drop(register(0));
        let capacity = streams.0.lock().capacity();
        assert!(capacity > 0);
        for id in 1..16 {
            drop(register(id));
            assert_eq!(streams.0.lock().capacity(), capacity, "stream {id}");
        }
        let burst: Vec<_> = (0..1000).map(register).collect();
        drop(burst);
        let active = streams.0.lock();
        assert!(active.is_empty());
        assert!((1..=64).contains(&active.capacity()));
    }
}
