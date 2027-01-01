// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::ready;

use gen_lsp_types::{HoverRequest, LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};

use crate::wire_tests::Wire;

enum Echo {}

impl Request for Echo {
    type Params = Value;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/echo");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// The actual wire retains exact IDs, UTF-8 bytes and JSON values. The
/// router checks standard named parameters while accepting the custom
/// method's own shape and ignoring unknown notifications.
#[tokio::test]
async fn review_envelopes_preserve_fields_and_validate_named_params() {
    let mut wire = Wire::serve(|router| {
        router
            .request::<Echo, _>(|_, params| ready(Ok(params)))
            .request::<HoverRequest, _>(|_, _| ready(Ok(None)));
    });
    wire.initialize().await;
    let payload = json!({
        "array": [null, true, false, -2147483648i64, 2147483647, 0, 0.125, "é😀"],
        "object": {"name": "漢字"}
    });
    for id in [json!(-2147483648i64), json!(2147483647), json!("漢字😀")] {
        wire.send(
            json!({"jsonrpc": "2.0", "id": id, "method": "test/echo", "params": payload}),
        )
        .await;
        let response = wire.until(|message| message.get("id") == Some(&id)).await;
        assert_eq!(
            response,
            json!({"jsonrpc": "2.0", "id": id, "result": payload})
        );
    }
    wire.send(json!({"jsonrpc": "2.0", "id": 10, "method": "test/echo"}))
        .await;
    assert_eq!(
        wire.response(10).await,
        json!({"jsonrpc": "2.0", "id": 10, "result": null})
    );
    wire.send_request(11, "test/echo", json!(["custom", 42]))
        .await;
    assert_eq!(wire.response(11).await["result"], json!(["custom", 42]));

    let named = json!({"textDocument": {"uri": "file:///A.java"}, "position": {"line": 0, "character": 0}});
    for (id, method, params, code) in [
        (12, "test/Echo", Value::Null, -32601),
        (13, "$/custom", named.clone(), -32601),
        (
            14,
            "textDocument/hover",
            json!([named["textDocument"], named["position"]]),
            -32602,
        ),
        (
            15,
            "textDocument/hover",
            json!({"textDocument": named["textDocument"]}),
            -32602,
        ),
    ] {
        wire.send_request(id, method, params).await;
        let response = wire.response(id).await;
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        assert_eq!(response["error"]["code"], code);
        assert!(
            response["error"]["message"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        assert!(response.get("result").is_none());
        assert!(response.get("method").is_none());
    }

    wire.forget_seen();
    wire.notify("$/unknown", json!({})).await;
    wire.notify("unknown/notification", json!({})).await;
    wire.notify("textDocument/didOpen", json!([])).await;
    let mut extra = named;
    extra["unknownField"] = json!("ignored");
    wire.send_request(16, "textDocument/hover", extra).await;
    assert_eq!(
        wire.response(16).await,
        json!({"jsonrpc": "2.0", "id": 16, "result": null})
    );
    assert!(
        wire.seen()
            .iter()
            .all(|message| message.get("method").is_some()),
        "notifications answered: {:?}",
        wire.seen()
    );
}
