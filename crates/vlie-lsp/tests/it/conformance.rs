// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The LSP 3.18 conformance test (ADR-0440, REQ-9812, REQ-9813).
//!
//! `tests/data/lsp-3.18-messages.json` lists every request and notification
//! of the 3.18 metaModel, with its direction and the capabilities that gate
//! it. It is extracted from the metaModel the LSP specification publishes,
//! as its `source` field names.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::collections::BTreeSet;
use std::task::Poll;

use async_lsp::{AnyNotification, AnyRequest, ClientSocket, ErrorCode, LspService};
use gen_lsp_types::{LspNotificationMethod, LspRequestMethod};
use serde::Deserialize;
use serde_json::{Value, json};
use tower::Service;
use vlie_lsp::bridge::Client;
use vlie_lsp::capabilities::CapabilityFilter;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    method: String,
    message_direction: String,
    server_capability: Option<String>,
}

#[derive(Deserialize)]
struct MetaModel {
    version: String,
    requests: Vec<Message>,
    notifications: Vec<Message>,
}

fn meta_model() -> MetaModel {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/lsp-3.18-messages.json"
    );
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn router() -> vlie_lsp::router::Router<vlie_lsp::server::ServerState> {
    let filter = std::sync::Arc::new(CapabilityFilter::new());
    vlie_lsp::router(Client::new(ClientSocket::new_closed(), filter))
}

fn handled() -> BTreeSet<String> {
    let router = router();
    router
        .handled_requests()
        .chain(router.handled_notifications())
        .map(str::to_owned)
        .collect()
}

fn incoming(model: &MetaModel) -> impl Iterator<Item = &Message> {
    model
        .requests
        .iter()
        .chain(&model.notifications)
        .filter(|m| m.message_direction != "serverToClient")
}

/// The advertised custom request list is exactly the registered requests
/// outside the standard LSP model.
#[test]
fn editor_protocol_lists_the_custom_request_handlers() {
    let model = meta_model();
    let standard: BTreeSet<_> = model
        .requests
        .iter()
        .map(|message| message.method.as_str())
        .collect();
    let router = router();
    let actual: BTreeSet<_> = router
        .handled_requests()
        .filter(|method| !standard.contains(method))
        .collect();
    let experimental = vlie_lsp::protocol::experimental();
    let listed: BTreeSet<_> = experimental["vlie"]["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|method| method.as_str().unwrap())
        .collect();
    assert_eq!(listed, actual);
}

/// REQ-9812: every message the client sends has a handler.
#[test]
fn every_incoming_message_has_a_handler() {
    let model = meta_model();
    assert_eq!(model.version, "3.18.0");
    let handled = handled();
    let missing: Vec<&str> = incoming(&model)
        .map(|m| m.method.as_str())
        .filter(|m| !handled.contains(*m))
        .collect();
    assert!(missing.is_empty(), "no handler: {missing:?}");
}

/// Every 3.18 message has a typed form, so the router and the client handle
/// can express it, in either direction.
#[test]
fn every_message_has_a_typed_form() {
    let model = meta_model();
    for request in &model.requests {
        assert!(
            !matches!(
                LspRequestMethod::from(request.method.as_str()),
                LspRequestMethod::Custom(_)
            ),
            "{} has no request type",
            request.method
        );
    }
    for notification in &model.notifications {
        assert!(
            !matches!(
                LspNotificationMethod::from(notification.method.as_str()),
                LspNotificationMethod::Custom(_)
            ),
            "{} has no notification type",
            notification.method
        );
    }
}

/// REQ-9813: every capability the `initialize` result advertises has a
/// handler for every message it gates.
#[tokio::test]
async fn every_advertised_capability_has_its_handlers() {
    let model = meta_model();
    let handled = handled();
    let mut router = router();
    let request: AnyRequest = serde_json::from_value(json!({
        "id": 1,
        "method": "initialize",
        "params": {"processId": null, "rootUri": null, "capabilities": {}}
    }))
    .unwrap();
    std::future::poll_fn(|cx| match router.poll_ready(cx) {
        Poll::Ready(result) => Poll::Ready(result),
        Poll::Pending => Poll::Pending,
    })
    .await
    .unwrap();
    let result = router.call(request).await.unwrap();
    let Value::Object(capabilities) = &result["capabilities"] else {
        panic!("initialize returned no capabilities: {result}");
    };

    let mut checked = 0;
    for message in incoming(&model) {
        let Some(gate) = &message.server_capability else {
            continue;
        };
        if advertised(capabilities, gate) {
            checked += 1;
            assert!(
                handled.contains(&message.method),
                "{gate} is advertised but {} has no handler",
                message.method
            );
        }
    }
    assert!(
        checked > 0,
        "the initialize result advertises nothing the test checks"
    );
}

/// Whether the capability at dotted `gate` is advertised: every segment is
/// present, and the value isn't `false` or `null`.
fn advertised(capabilities: &serde_json::Map<String, Value>, gate: &str) -> bool {
    let mut segments = gate.split('.');
    let Some(first) = segments.next() else {
        return false;
    };
    let Some(mut value) = capabilities.get(first) else {
        return false;
    };
    for segment in segments {
        match value.get(segment) {
            Some(next) => value = next,
            None => return false,
        }
    }
    !matches!(value, Value::Null | Value::Bool(false))
}

/// Invalid typed input and unknown messages never end the router session.
#[tokio::test]
async fn malformed_and_unknown_messages_leave_router_available() {
    let mut router = router();
    let request = |method: &str, params: Value| -> AnyRequest {
        serde_json::from_value(json!({"id": 1, "method": method, "params": params})).unwrap()
    };
    let notification = |method: &str, params: Value| -> AnyNotification {
        serde_json::from_value(json!({"method": method, "params": params})).unwrap()
    };
    assert_eq!(
        router
            .call(request("unknown/request", Value::Null))
            .await
            .unwrap_err()
            .code,
        ErrorCode::METHOD_NOT_FOUND
    );
    assert_eq!(
        router
            .call(request("textDocument/hover", json!({})))
            .await
            .unwrap_err()
            .code,
        ErrorCode::INVALID_PARAMS
    );
    assert!(
        router
            .notify(notification("unknown/notification", Value::Null))
            .is_continue()
    );
    assert!(
        router
            .notify(notification("textDocument/didOpen", json!({})))
            .is_continue()
    );
    assert!(
        router
            .call(request(
                "initialize",
                json!({
                    "processId": null, "capabilities": {}, "unknownField": 7
                })
            ))
            .await
            .is_ok()
    );
}
