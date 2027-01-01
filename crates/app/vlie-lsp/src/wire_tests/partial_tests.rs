// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::ErrorCode;
use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};

use crate::wire_tests::Wire;
use async_lsp::ResponseError;

enum StreamRequest {}

impl Request for StreamRequest {
    type Params = Value;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/stream");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

#[test]
fn finished_streams_reuse_small_allocations_and_reclaim_bursts() {
    use crate::partial::Streams;
    use gen_lsp_types::ProgressToken;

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
