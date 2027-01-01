// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rejection and response handling through the public session transport.

use std::future::ready;

use async_lsp::ErrorCode;
use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, WorkspaceFoldersRequest};
use serde_json::{Value, json};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::Layer as _;
use vlie_lsp_protocol::concurrency::ConcurrencyLayer;
use vlie_lsp_protocol::router::Router;
use vlie_lsp_protocol::transport::Session;
use vlie_lsp_tests::wire::Wire;

/// The unblocked protocol requests exercised by rejection tests.
enum Text {}

impl Request for Text {
    type Params = usize;
    type Result = String;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/text");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

enum Ask {}

impl Request for Ask {
    type Params = Value;
    type Result = Vec<i64>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/ask");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// A bare public session on the same small pipe as the queue-limit tests.
fn protocol_peer() -> Wire {
    let (session, _) = Session::new(|client| {
        let mut router = Router::new((), client.filter().clone());
        let asker = client.clone();
        router
            .request::<Text, _>(|(), size| ready(Ok("x".repeat(size))))
            .request::<Ask, _>(move |(), _| {
                let asker = asker.clone();
                async move {
                    asker.request::<WorkspaceFoldersRequest>(()).await.ok();
                    Ok(Vec::new())
                }
            });
        ConcurrencyLayer::new(&client).layer(router)
    });
    let (ours, theirs) = tokio::io::duplex(4096);
    let (input, output) = tokio::io::split(theirs);
    tokio::spawn(async move {
        let input = futures::io::BufReader::new(input.compat());
        session.run(input, output.compat_write()).await.ok();
    });
    Wire::over(ours)
}

/// REQ-9810: an answer that is no valid response ends the server's request at once, and one to no
/// open request changes nothing.
#[tokio::test]
async fn an_invalid_answer_ends_the_request_of_the_server() {
    let mut peer = protocol_peer();
    for (answer, refusals) in [
        (json!({"jsonrpc": "2.0"}), 1),
        (
            json!({"jsonrpc": "2.0", "result": 1, "error": {"code": 1, "message": "m"}}),
            1,
        ),
        (json!({"result": null}), 1),
        (
            json!({"jsonrpc": "2.0", "error": {"code": 1, "message": "m"}}),
            0,
        ),
    ] {
        peer.send_request(1, "test/ask", Value::Null).await;
        let asked = peer.next().await;
        peer.send(json!({"jsonrpc": "2.0", "id": 77, "result": null}))
            .await;
        let mut answer = answer;
        answer["id"] = asked["id"].clone();
        peer.send(answer).await;
        for _ in 0..refusals {
            let refused = peer.next().await;
            assert_eq!(refused["id"], Value::Null, "{refused}");
            assert_eq!(
                refused["error"]["code"],
                ErrorCode::INVALID_REQUEST.0,
                "{refused}"
            );
        }
        assert_eq!(peer.next().await["id"], 1);
    }
}

/// REQ-9810: a report that a message couldn't be read gets no answer, also one that can't be
/// decoded as a whole, so two peers never report each other's reports.
#[tokio::test]
async fn a_report_of_the_client_is_not_answered() {
    let mut peer = protocol_peer();
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    for extra in ["1", "1e999", &deep] {
        let report = format!(
            r#"{{"jsonrpc":"2.0","id":null,"error":{{"code":1,"message":"m"}},"extra":{extra}}}"#
        );
        peer.send_body(report.as_bytes()).await;
        peer.send_request(1, "test/text", json!(1)).await;
        assert_eq!(peer.next().await["id"], 1, "{extra:.20}");
    }
}
