// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Keeps a request's response behind its partial results (`REQ-9827`,
//! `SPC-0260`).
//!
//! A request with a `partialResultToken` reports its results through
//! `$/progress` and answers with an empty result, and a client stops
//! listening to the token once it has the answer. `async-lsp`'s main loop
//! sends a finished response before the notifications still in its queue, so
//! without this layer the answer overtakes the results it stands for.
//! A stream closes before its response barrier, including when a request
//! is canceled or panics. Detached workers cannot send late progress or
//! send to a subsequent request that reuses the same token.

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{
    AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, RequestId, ResponseError,
};
use gen_lsp_types::{ProgressNotification, ProgressParams, ProgressToken};
use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use tokio::sync::oneshot;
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
pub(crate) struct Streams(Arc<Mutex<ActiveStreams>>);

#[derive(Default)]
struct ActiveStreams {
    tokens: FxHashMap<ProgressToken, Arc<Active>>,
    requests: FxHashSet<RequestId>,
}

impl Streams {
    /// A response waiting for its barrier still owns the request ID.
    fn contains_request(&self, id: &RequestId) -> bool {
        self.0.lock().requests.contains(id)
    }

    /// Reserve a token until this request's response, or refuse a token that
    /// already belongs to an in-flight request.
    pub(crate) fn register(
        &self,
        token: ProgressToken,
        method: &str,
        id: RequestId,
    ) -> Option<StreamGuard> {
        let mut streams = self.0.lock();
        if streams.tokens.contains_key(&token) || streams.requests.contains(&id) {
            return None;
        }
        let active = Arc::new(Active {
            method: method.to_owned(),
            open: Mutex::new(true),
        });
        streams.tokens.insert(token.clone(), active.clone());
        streams.requests.insert(id.clone());
        Some(StreamGuard {
            streams: self.clone(),
            token,
            id,
            active,
        })
    }

    /// Capture the stream's identity before its handler dispatches work.
    pub(crate) fn sender(&self, client: &Client, token: ProgressToken) -> Option<PartialSender> {
        let active = self.0.lock().tokens.get(&token)?.clone();
        Some(PartialSender {
            client: client.clone(),
            token,
            active,
        })
    }
}

pub(crate) struct StreamGuard {
    streams: Streams,
    token: ProgressToken,
    id: RequestId,
    active: Arc<Active>,
}

impl StreamGuard {
    /// Finish the stream before inserting the result barrier. A request
    /// awaiting that barrier still keeps its token reserved.
    fn close(&self) {
        *self.active.open.lock() = false;
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.close();
        let mut streams = self.streams.0.lock();
        streams.tokens.remove(&self.token);
        streams.requests.remove(&self.id);
        // Keep small allocations for later sequential requests and shrink
        // geometrically only once a burst has made either map large.
        if streams.tokens.capacity() > 64
            && streams.tokens.len().saturating_mul(4) < streams.tokens.capacity()
        {
            streams.tokens.shrink_to_fit();
        }
        if streams.requests.capacity() > 64
            && streams.requests.len().saturating_mul(4) < streams.requests.capacity()
        {
            streams.requests.shrink_to_fit();
        }
    }
}

/// A sender owned by one request, never by the next request that happens
/// to use the same token. Workers may keep this after cancellation, but
/// once its guard closes it can queue no more progress.
#[derive(Clone)]
pub(crate) struct PartialSender {
    client: Client,
    token: ProgressToken,
    active: Arc<Active>,
}

impl PartialSender {
    /// Send a filtered partial result, or `false` once the stream closes.
    pub(crate) fn send<T: serde::Serialize + ?Sized>(
        &self,
        value: &T,
    ) -> Result<bool, ResponseError> {
        if !*self.active.open.lock() {
            return Ok(false);
        }
        let mut value = serde_json::to_value(value)
            .map_err(|error| ResponseError::new(ErrorCode::INTERNAL_ERROR, error))?;
        self.client.filter().apply(&self.active.method, &mut value);
        // Serialize the payload and apply its capability filter before the
        // lock. Holding it across the socket enqueue orders that message
        // before closing the stream, and hence before the result barrier.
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

/// A loopback event queued behind a request's partial results. The main
/// loop takes its queue in order, so once it reaches this event it has sent
/// them all.
struct ResultsSent(oneshot::Sender<()>);

/// Builds [`PartialResults`] layers.
#[derive(Clone)]
pub struct PartialResultsLayer {
    client: Client,
}

impl PartialResultsLayer {
    /// A layer over the queue `client` sends through.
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

/// Middleware that answers a request with a partial result token only after
/// the main loop has sent the results it streamed, whether the answer is a
/// result or an error.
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
        if self.client.partials().contains_request(&request.id) {
            return Box::pin(async {
                Err(ResponseError::new(
                    ErrorCode::INVALID_REQUEST,
                    "request ID is already in flight; use a unique ID",
                ))
            });
        }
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
        let Some(guard) =
            self.client
                .partials()
                .register(token, &request.method, request.id.clone())
        else {
            return Box::pin(async {
                Err(ResponseError::new(
                    ErrorCode::INVALID_PARAMS,
                    "partial result token is already in flight; use a unique token",
                ))
            });
        };
        let answered = self.inner.call(request);
        let client = self.client.clone();
        Box::pin(async move {
            let answer = answered.await;
            guard.close();
            let (sent, all_sent) = oneshot::channel();
            // Both fail only once the main loop has stopped, and then no
            // answer reaches the client either.
            if client.emit(ResultsSent(sent)).is_ok() {
                all_sent.await.ok();
            }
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
        match event.downcast::<ResultsSent>() {
            Ok(ResultsSent(sent)) => {
                // The connection may have stopped waiting.
                sent.send(()).ok();
                ControlFlow::Continue(())
            }
            Err(event) => self.inner.emit(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use async_lsp::ErrorCode;
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};

    use super::ResponseError;
    use crate::guard::tests::Wire;

    enum StreamRequest {}

    impl Request for StreamRequest {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/stream");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    #[test]
    fn finished_streams_reuse_small_allocations_and_reclaim_bursts() {
        use super::{ProgressToken, RequestId, Streams};

        let streams = Streams::default();
        let register = |id| {
            streams
                .register(
                    ProgressToken::Int(id),
                    "textDocument/references",
                    RequestId::Number(id),
                )
                .unwrap()
        };
        drop(register(0));
        let capacities = {
            let active = streams.0.lock();
            (active.tokens.capacity(), active.requests.capacity())
        };
        assert!(capacities.0 > 0 && capacities.1 > 0, "{capacities:?}");
        for id in 1..16 {
            drop(register(id));
            let active = streams.0.lock();
            assert_eq!(
                (active.tokens.capacity(), active.requests.capacity()),
                capacities,
                "stream {id}"
            );
        }
        let burst: Vec<_> = (0..1000).map(register).collect();
        drop(burst);
        let active = streams.0.lock();
        assert!(active.tokens.is_empty() && active.requests.is_empty());
        assert!((1..=64).contains(&active.tokens.capacity()));
        assert!((1..=64).contains(&active.requests.capacity()));
    }

    /// Completing the handler releases its cancellation handle before the
    /// partial-response barrier reaches the main loop. Its ID is still
    /// reserved throughout that interval.
    #[tokio::test]
    async fn review_partial_response_barrier_reserves_the_request_id() {
        use gen_lsp_types::{Location, ReferencesRequest};
        use std::{future::ready, sync::Arc, task::Poll};
        use tower::{Layer, Service};

        use crate::bridge::Client;
        use crate::capabilities::CapabilityFilter;
        use crate::concurrency::ConcurrencyLayer;
        use crate::router::Router;

        // Keep the main loop alive without draining the response barrier.
        let (_main_loop, socket) =
            async_lsp::MainLoop::new_server(|_| async_lsp::router::Router::new(()));
        let filter = Arc::new(CapabilityFilter::new());
        let client = Client::new(socket, filter.clone());
        let mut router = Router::new((), filter);
        router
            .request::<ReferencesRequest, _>(|_, _| ready(Ok(Some(Vec::<Location>::new()))))
            .request::<StreamRequest, _>(|_, _| ready(Ok(json!("ok"))));
        let mut layer =
            super::PartialResultsLayer::new(client).layer(ConcurrencyLayer.layer(router));
        let request = |method: &str, params: Value| {
            serde_json::from_value(json!({"id": 1, "method": method, "params": params})).unwrap()
        };
        let mut first = layer.call(request(
            "textDocument/references",
            json!({
                "textDocument": {"uri": "file:///A.java"},
                "position": {"line": 0, "character": 0},
                "context": {"includeDeclaration": true},
                "partialResultToken": "stream"
            }),
        ));
        assert!(matches!(futures::poll!(&mut first), Poll::Pending));
        let duplicate = layer
            .call(request("test/stream", Value::Null))
            .await
            .unwrap_err();
        assert_eq!(duplicate.code, ErrorCode::INVALID_REQUEST);
        drop(first);
        assert_eq!(
            layer
                .call(request("test/stream", Value::Null))
                .await
                .unwrap(),
            json!("ok")
        );
    }

    /// A cancelled worker cannot deliver a late result to a subsequent
    /// request that reuses its partial-result token.
    #[tokio::test]
    async fn review_cancelled_partial_stream_cannot_send_on_reused_token() {
        use gen_lsp_types::{Location, Range, ReferencesRequest, Uri};
        use std::sync::Arc;
        use tokio::sync::Notify;

        let release = Arc::new(Notify::new());
        let attempted = Arc::new(Notify::new());
        let worker_release = release.clone();
        let worker_attempted = attempted.clone();
        let location = |name: &str| Location {
            uri: Uri(format!("file:///{name}.java")),
            range: Range::default(),
        };
        let mut wire = Wire::serve(move |router| {
            router
                .request::<ReferencesRequest, _>(move |state, params| {
                    let token = params.partial_result_params.partial_result_token.unwrap();
                    let stream = state.client().partial_sender(token).unwrap();
                    let first = params.text_document_position_params.position.line == 0;
                    crate::delivery::stream_partial(
                        &stream,
                        &[location(if first { "first" } else { "second" })],
                    )
                    .unwrap();
                    if first {
                        let release = worker_release.clone();
                        let attempted = worker_attempted.clone();
                        tokio::spawn(async move {
                            release.notified().await;
                            crate::delivery::stream_partial(&stream, &[location("late")]).unwrap();
                            attempted.notify_one();
                        });
                    }
                    std::future::pending::<Result<Option<Vec<Location>>, ResponseError>>()
                })
                .request::<StreamRequest, _>(|_, _| std::future::ready(Ok(json!("ping"))));
        });
        wire.initialize().await;
        let params = |line: u32| {
            json!({
                "textDocument": {"uri": "file:///A.java"},
                "position": {"line": line, "character": 0},
                "context": {"includeDeclaration": true},
                "partialResultToken": "reused"
            })
        };
        let is_location = |message: &Value, name: &str| {
            message["method"] == "$/progress"
                && message["params"]["value"][0]["uri"] == format!("file:///{name}.java")
        };
        wire.send_request(1, "textDocument/references", params(0))
            .await;
        wire.until(|message| is_location(message, "first")).await;
        wire.send_request(99, "textDocument/references", params(1))
            .await;
        assert_eq!(
            wire.response(99).await["error"]["code"],
            ErrorCode::INVALID_PARAMS.0
        );
        wire.notify("$/cancelRequest", json!({"id": 1})).await;
        assert_eq!(
            wire.response(1).await["error"]["code"],
            ErrorCode::REQUEST_CANCELLED.0
        );
        wire.send_request(2, "textDocument/references", params(1))
            .await;
        wire.until(|message| is_location(message, "second")).await;
        release.notify_one();
        attempted.notified().await;
        wire.send_request(3, "test/stream", Value::Null).await;
        assert_eq!(wire.response(3).await["result"], "ping");
        assert!(
            !wire
                .seen()
                .iter()
                .any(|message| is_location(message, "late"))
        );
        wire.notify("$/cancelRequest", json!({"id": 2})).await;
        assert_eq!(
            wire.response(2).await["error"]["code"],
            ErrorCode::REQUEST_CANCELLED.0
        );
    }

    /// REQ-9827: a request's response, a result or the error of a run a
    /// change interrupted, reaches the client after every partial result
    /// the request streamed.
    #[tokio::test]
    async fn a_response_follows_the_partial_results_it_stands_for() {
        use gen_lsp_types::{Location, Range, ReferencesRequest, Uri};
        let mut wire = Wire::serve(|router| {
            router.request::<ReferencesRequest, _>(|state, params| {
                let stream = state
                    .client()
                    .partial_sender(params.partial_result_params.partial_result_token.unwrap())
                    .unwrap();
                async move {
                    for n in 0..3 {
                        crate::delivery::stream_partial(
                            &stream,
                            &[Location {
                                uri: Uri(format!("file:///F{n}.java")),
                                range: Range::default(),
                            }],
                        )?;
                    }
                    if params.context.include_declaration {
                        return Err(ResponseError::new(ErrorCode::CONTENT_MODIFIED, "changed"));
                    }
                    Ok(Some(Vec::new()))
                }
            });
        });
        wire.initialize().await;
        for (id, fails, token) in [(1, false, json!("stream-1")), (2, true, json!(2))] {
            let params = json!({
                "textDocument": {"uri": "file:///A.java"},
                "position": {"line": 0, "character": 0},
                "context": {"includeDeclaration": fails},
                "partialResultToken": token
            });
            wire.send_request(id, "textDocument/references", params)
                .await;
            let answer = wire.response(id).await;
            assert_eq!(answer.get("error").is_some(), fails, "{answer}");
            if !fails {
                assert_eq!(answer["result"], json!([]));
            }
            let streamed: Vec<Value> = wire
                .seen()
                .iter()
                .filter(|m| m["method"] == "$/progress" && m["params"]["token"] == token)
                .map(|progress| progress["params"]["value"][0]["uri"].clone())
                .collect();
            assert_eq!(
                streamed,
                [
                    json!("file:///F0.java"),
                    json!("file:///F1.java"),
                    json!("file:///F2.java")
                ],
                "fails: {fails}"
            );
        }
    }

    /// An absent partial token or an offered token with no streamed
    /// chunks permits an ordinary final result. Malformed tokens are
    /// rejected only on methods that define the field.
    #[tokio::test]
    async fn review_partial_token_validation_and_optional_streaming() {
        use gen_lsp_types::{HoverRequest, Location, Range, ReferencesRequest, Uri};

        let mut wire = Wire::serve(|router| {
            router
                .request::<ReferencesRequest, _>(|_, _| {
                    std::future::ready(Ok(Some(vec![Location {
                        uri: Uri("file:///A.java".to_owned()),
                        range: Range::default(),
                    }])))
                })
                .request::<HoverRequest, _>(|_, _| std::future::ready(Ok(None)));
        });
        wire.initialize().await;
        let refs = json!({
            "textDocument": {"uri": "file:///A.java"},
            "position": {"line": 0, "character": 0},
            "context": {"includeDeclaration": true}
        });
        let mut id = 0;
        for token in [
            Value::Null,
            json!(true),
            json!([]),
            json!({}),
            json!(0.5),
            json!(2147483648u64),
        ] {
            id += 1;
            let mut params = refs.clone();
            params["partialResultToken"] = token;
            wire.send_request(id, "textDocument/references", params)
                .await;
            let response = wire.response(id).await;
            assert_eq!(response["error"]["code"], -32602, "{response}");
            assert!(response.get("result").is_none());
        }
        wire.forget_seen();
        for token in [None, Some(json!(i32::MIN)), Some(json!("stream"))] {
            id += 1;
            let mut params = refs.clone();
            if let Some(token) = token {
                params["partialResultToken"] = token;
            }
            wire.send_request(id, "textDocument/references", params)
                .await;
            assert_eq!(
                wire.response(id).await["result"][0]["uri"],
                "file:///A.java"
            );
        }
        id += 1;
        let mut hover = refs;
        hover["partialResultToken"] = json!(false);
        wire.send_request(id, "textDocument/hover", hover).await;
        assert_eq!(
            wire.response(id).await,
            json!({"jsonrpc": "2.0", "id": id, "result": null})
        );
        assert!(
            !wire
                .seen()
                .iter()
                .any(|message| message["method"] == "$/progress")
        );
    }
}
