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

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, LspService, ResponseError};
use tokio::sync::oneshot;
use tower::{Layer, Service};

use crate::bridge::Client;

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
        let streams = request
            .params
            .get("partialResultToken")
            .is_some_and(|token| !token.is_null());
        let answered = self.inner.call(request);
        if !streams {
            return Box::pin(answered);
        }
        let client = self.client.clone();
        Box::pin(async move {
            let answer = answered.await;
            let (sent, all_sent) = oneshot::channel();
            // Both fail only once the main loop has stopped, and then no
            // answer reaches the client either.
            if client.emit(ResultsSent(sent)).is_ok() {
                all_sent.await.ok();
            }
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
                // A request the client cancelled no longer waits.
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
    use gen_lsp_types::{LspRequestMethod, MessageDirection, ProgressToken, Request};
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

    /// REQ-9827: a request's response, a result or the error of a run a
    /// change interrupted, reaches the client after every partial result
    /// the request streamed.
    #[tokio::test]
    async fn a_response_follows_the_partial_results_it_stands_for() {
        let mut wire = Wire::serve(|router| {
            router.request::<StreamRequest, _>(|state, params| {
                let client = state.client().clone();
                async move {
                    let token = params["partialResultToken"].as_str().unwrap_or_default();
                    let token = ProgressToken::String(token.into());
                    for n in 0..3 {
                        crate::delivery::stream_partial(&client, "test/stream", &token, &[n]);
                    }
                    if params["fails"] == json!(true) {
                        return Err(ResponseError::new(ErrorCode::CONTENT_MODIFIED, "changed"));
                    }
                    Ok(json!([]))
                }
            });
        });
        wire.initialize().await;
        for (id, fails) in [(1, false), (2, true)] {
            let token = json!(format!("stream-{id}"));
            let params = json!({"partialResultToken": token, "fails": fails});
            wire.send_request(id, "test/stream", params).await;
            let answer = wire.response(id).await;
            assert_eq!(answer.get("error").is_some(), fails, "{answer}");
            let streamed: Vec<Value> = wire
                .seen()
                .iter()
                .filter(|m| m["method"] == "$/progress" && m["params"]["token"] == token)
                .map(|progress| progress["params"]["value"][0].clone())
                .collect();
            assert_eq!(streamed, [json!(0), json!(1), json!(2)], "fails: {fails}");
        }
    }
}
