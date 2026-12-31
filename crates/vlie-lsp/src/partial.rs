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
pub(crate) struct Streams(Arc<Mutex<FxHashMap<ProgressToken, Arc<Active>>>>);

impl Streams {
    /// Reserve a token until this request's response, or refuse a token that
    /// already belongs to an in-flight request.
    pub(crate) fn register(&self, token: ProgressToken, method: &str) -> Option<StreamGuard> {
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
    pub(crate) fn sender(&self, client: &Client, token: ProgressToken) -> Option<PartialSender> {
        let active = self.0.lock().get(&token)?.clone();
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
        use super::{ProgressToken, Streams};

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
