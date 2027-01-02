// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::{pending, ready};
use std::ops::ControlFlow;
use std::sync::Arc;

use async_lsp::{AnyRequest, ErrorCode, LspService, ResponseError};
use futures::FutureExt as _;
use gen_lsp_types::ProgressToken;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use tower::{Layer, Service};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::partial::{PartialResults, PartialResultsLayer, PartialSender, Streams};
use vlie_lsp_protocol::router::Router;

use crate::peer::{Mark, Peer, any_notification, any_request};

const REFERENCES: &str = "textDocument/references";

fn token(token: &str) -> ProgressToken {
    ProgressToken::String(token.to_owned())
}

/// The requests of LSP 3.18 with a partial result.
const PARTIAL_METHODS: [&str; 29] = [
    "callHierarchy/incomingCalls",
    "callHierarchy/outgoingCalls",
    "textDocument/codeAction",
    "textDocument/codeLens",
    "textDocument/colorPresentation",
    "textDocument/completion",
    "textDocument/declaration",
    "textDocument/definition",
    "textDocument/diagnostic",
    "textDocument/documentColor",
    "textDocument/documentHighlight",
    "textDocument/documentLink",
    "textDocument/documentSymbol",
    "textDocument/foldingRange",
    "textDocument/implementation",
    "textDocument/inlayHint",
    "textDocument/inlineCompletion",
    "textDocument/inlineValue",
    "textDocument/moniker",
    "textDocument/references",
    "textDocument/selectionRange",
    "textDocument/semanticTokens/full",
    "textDocument/semanticTokens/full/delta",
    "textDocument/semanticTokens/range",
    "textDocument/typeDefinition",
    "typeHierarchy/subtypes",
    "typeHierarchy/supertypes",
    "workspace/diagnostic",
    "workspace/symbol",
];

type Answer = futures::future::BoxFuture<'static, Result<Value, ResponseError>>;

/// A service that answers each request with what `handle` gives.
struct Handler<F>(F);

impl<F: FnMut(AnyRequest) -> Answer> Service<AnyRequest> for Handler<F> {
    type Response = Value;
    type Error = ResponseError;
    type Future = Answer;

    fn poll_ready(
        &mut self,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), ResponseError>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: AnyRequest) -> Answer {
        (self.0)(request)
    }
}

impl<F: FnMut(AnyRequest) -> Answer> LspService for Handler<F> {
    fn notify(&mut self, _: async_lsp::AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        ControlFlow::Break(Ok(()))
    }

    fn emit(&mut self, _: async_lsp::AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        ControlFlow::Break(Ok(()))
    }
}

fn layer<F: FnMut(AnyRequest) -> Answer>(client: &Client, handle: F) -> PartialResults<Handler<F>> {
    PartialResultsLayer::new(client.clone()).layer(Handler(handle))
}

fn code(answer: Answer) -> Option<ErrorCode> {
    answer.now_or_never()?.err().map(|error| error.code)
}

/// REQ-9827: the token of each request the protocol gives partial results is reserved while the
/// request runs, and a token on any other request is an unknown field, whatever it holds.
#[test]
fn only_a_request_with_partial_results_reserves_its_token() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let mut service = layer(&client, |_| Box::pin(pending()));
    let others = [
        "textDocument/hover",
        "textDocument/rename",
        "textDocument/signatureHelp",
        "textDocument/formatting",
        "textDocument/prepareCallHierarchy",
        "completionItem/resolve",
        "workspace/executeCommand",
        "workspace/symbol/",
        "test/stream",
    ];
    let methods = PARTIAL_METHODS.map(|method| (method, true));
    for (method, partial) in methods
        .into_iter()
        .chain(others.map(|method| (method, false)))
    {
        let params = json!({"partialResultToken": "t"});
        let running = service.call(any_request(1, method, params));
        let sender = client.partial_sender(token("t"));
        assert_eq!(sender.is_some(), partial, "{method}");
        drop(running);
        assert!(client.partial_sender(token("t")).is_none(), "{method}");

        let malformed = service.call(any_request(1, method, json!({"partialResultToken": {}})));
        let refused = partial.then_some(ErrorCode::INVALID_PARAMS);
        assert_eq!(code(malformed), refused, "{method}");
    }
}

/// LSP 3.18, `ProgressToken`: an integer or a string. Anything else is refused before the handler
/// runs.
#[test]
fn a_token_is_an_integer_or_a_string() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let reached = Arc::new(Mutex::new(0));
    let count = reached.clone();
    let mut service = layer(&client, move |_| {
        *count.lock() += 1;
        Box::pin(ready(Ok(json!("answer"))))
    });
    for malformed in [
        Value::Null,
        json!(true),
        json!([]),
        json!({}),
        json!(0.5),
        json!(2_147_483_648_u32),
    ] {
        let params = json!({"partialResultToken": malformed});
        let answer = service.call(any_request(1, REFERENCES, params));
        assert_eq!(code(answer), Some(ErrorCode::INVALID_PARAMS), "{malformed}");
    }
    assert_eq!(*reached.lock(), 0);
    for params in [
        json!({"partialResultToken": ""}),
        json!({"partialResultToken": i32::MIN}),
        json!({"partialResultToken": i32::MAX}),
        json!({}),
        Value::Null,
    ] {
        let answer = service.call(any_request(1, REFERENCES, params.clone()));
        assert_eq!(
            answer.now_or_never().unwrap().unwrap(),
            "answer",
            "{params}"
        );
    }
    assert_eq!(*reached.lock(), 5);
}

/// A token in flight belongs to one request. A second request with it is refused before its handler
/// runs, and the first one's stream stays open. The number 1 and the text "1" are two tokens.
#[test]
fn a_token_in_flight_is_refused() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let reached = Arc::new(Mutex::new(Vec::new()));
    let seen = reached.clone();
    let mut service = layer(&client, move |request| {
        seen.lock().push(request.method);
        Box::pin(pending())
    });
    let with = |token: Value| json!({"partialResultToken": token});
    let first = service.call(any_request(1, REFERENCES, with(json!(1))));
    let second = service.call(any_request(2, "workspace/symbol", with(json!(1))));
    assert_eq!(code(second), Some(ErrorCode::INVALID_PARAMS));
    assert_eq!(*reached.lock(), [REFERENCES]);
    assert!(client.partial_sender(ProgressToken::Int(1)).is_some());
    let other = service.call(any_request(3, "workspace/symbol", with(json!("1"))));
    assert_eq!(reached.lock().len(), 2);
    drop(first);
    assert!(client.partial_sender(ProgressToken::Int(1)).is_none());
    assert!(client.partial_sender(token("1")).is_some());
    drop(other);
}

/// REQ-9827: every partial result leaves before the response, and none after it, whether the
/// request ends with a result or an error.
#[test]
fn the_response_follows_every_partial_result() {
    for fails in [false, true] {
        let mut peer = Peer::serve(|client| {
            let sender = client.clone();
            layer(&client, move |_| {
                let stream = sender.partial_sender(token("t")).unwrap();
                Box::pin(async move {
                    for part in 0..3 {
                        assert!(stream.send(&[part]).unwrap());
                    }
                    if fails {
                        Err(ResponseError::new(ErrorCode::CONTENT_MODIFIED, "changed"))
                    } else {
                        Ok(json!([]))
                    }
                })
            })
        });
        peer.request(1, REFERENCES, json!({"partialResultToken": "t"}));
        let received = peer.received();
        let parts: Vec<_> = received[..3].iter().map(|m| m["params"].clone()).collect();
        let part = |n: i32| json!({"token": "t", "value": [n]});
        assert_eq!(parts, [part(0), part(1), part(2)], "fails: {fails}");
        assert_eq!(received.len(), 4, "fails: {fails}");
        assert_eq!(received[3].get("error").is_some(), fails);
    }
}

/// REQ-9827: a worker that outlives its request can't send on its stream any more, neither alone
/// nor while a later request uses the same token.
#[test]
fn a_late_worker_cannot_send_on_a_reused_token() {
    let mut peer = Peer::start();
    let streams = peer.client.partials().clone();
    let first = streams.register(token("t"), REFERENCES).unwrap();
    let late = peer.client.partial_sender(token("t")).unwrap();
    assert!(late.send("first").unwrap());
    drop(first);
    assert!(!late.send("late").unwrap());
    let second = streams.register(token("t"), REFERENCES).unwrap();
    let live = peer.client.partial_sender(token("t")).unwrap();
    assert!(!late.send("later").unwrap());
    assert!(live.send("second").unwrap());
    drop(second);
    assert!(!live.send("too late").unwrap());
    let values: Vec<_> = peer
        .received()
        .iter()
        .map(|message| message["params"]["value"].clone())
        .collect();
    assert_eq!(values, ["first", "second"]);
}

/// A stream ends with its request however that ends: answered, dropped as a cancelled one is, or by
/// a panic of its handler.
#[test]
fn a_stream_closes_however_its_request_ends() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let mut service = layer(&client, |request| match request.method.as_str() {
        "workspace/symbol" => std::panic::resume_unwind(Box::new("dispatch")),
        "workspace/diagnostic" => Box::pin(ready(Ok(Value::Null))),
        _ => Box::pin(pending()),
    });
    let params = json!({"partialResultToken": 1});
    let free = |client: &Client| client.partial_sender(ProgressToken::Int(1)).is_none();
    let dropped = service.call(any_request(1, REFERENCES, params.clone()));
    assert!(!free(&client));
    drop(dropped);
    assert!(free(&client));
    let mut answered = service.call(any_request(1, "workspace/diagnostic", params.clone()));
    assert!(!free(&client));
    assert!((&mut answered).now_or_never().is_some());
    assert!(free(&client), "the stream ends before the answer is given");
    let request = any_request(1, "workspace/symbol", params);
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drop(service.call(request));
    }));
    assert!(panicked.is_err());
    assert!(free(&client));
}

/// Only the request that holds a token has a stream, so nothing can be sent for a token nobody
/// offered.
#[test]
fn an_unknown_token_has_no_stream() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let streams = Streams::default();
    let _held = streams.register(token("t"), REFERENCES).unwrap();
    assert!(streams.register(token("t"), "workspace/symbol").is_none());
    assert!(streams.sender(&client, token("t")).is_some());
    assert!(streams.sender(&client, token("other")).is_none());
    // The client has a table of its own.
    assert!(client.partial_sender(token("t")).is_none());
}

/// REQ-9819: a partial result passes the capability filter as the final result of its request does.
#[test]
fn a_partial_result_passes_the_filter_of_its_method() {
    let item = json!({"label": "f", "labelDetails": {"detail": "()"}});
    let mut results = FxHashMap::default();
    for method in ["textDocument/completion", REFERENCES] {
        let mut peer = Peer::start();
        let _held = peer.client.partials().register(token("t"), method).unwrap();
        let stream = peer.client.partial_sender(token("t")).unwrap();
        assert!(stream.send(&[&item]).unwrap());
        results.insert(method, peer.one()["params"]["value"][0].clone());
    }
    assert_eq!(results[REFERENCES], item);
    // This client didn't declare `labelDetailsSupport`.
    assert_eq!(results["textDocument/completion"], json!({"label": "f"}));
}

/// A chunk that can't be sent fails the request, because the client would take the rest for all of
/// it. A closed stream is no failure: nobody waits for the chunk.
#[test]
fn a_chunk_that_cannot_be_sent_is_an_error() {
    let error = |sent: Result<bool, ResponseError>| sent.map_err(|error| error.code);
    let peer = Peer::start();
    let held = peer
        .client
        .partials()
        .register(token("t"), REFERENCES)
        .unwrap();
    let stream: PartialSender = peer.client.partial_sender(token("t")).unwrap();
    // JSON has no keys but strings.
    let unwritable = std::collections::BTreeMap::from([(vec![1], 1)]);
    assert_eq!(
        error(stream.send(&unwritable)),
        Err(ErrorCode::INTERNAL_ERROR)
    );
    assert_eq!(error(stream.send(&1)), Ok(true));
    peer.client.link().close();
    assert_eq!(error(stream.send(&1)), Err(ErrorCode::INTERNAL_ERROR));
    drop(held);
    assert_eq!(error(stream.send(&1)), Ok(false));
    assert_eq!(error(stream.send(&unwritable)), Ok(false));
}

/// Notifications and events pass the layer, and a token in a notification reserves nothing.
#[test]
fn a_notification_passes_the_layer() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let marks = seen.clone();
    let mut router = Router::new((), client.filter().clone());
    router.notification::<Mark>(move |(), mark| {
        marks.lock().push(mark);
        ControlFlow::Continue(())
    });
    let mut service = PartialResultsLayer::new(client).layer(router);
    let flow = service.notify(any_notification("test/mark", 7));
    assert!(flow.is_continue());
    assert_eq!(*seen.lock(), [7]);
}

/// An event passes the layer too, with what its handler decides.
#[tokio::test]
async fn an_event_passes_the_layer() {
    let mut peer = Peer::serve(|client| layer(&client, |_| Box::pin(pending())));
    peer.settle();
    assert!(peer.ended.is_none());
    peer.client.emit(()).unwrap();
    peer.settle();
    assert!(matches!(peer.ended, Some(Ok(()))), "{:?}", peer.ended);
}
