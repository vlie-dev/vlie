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

use vlie_test_support as _;

use std::collections::BTreeSet;
use std::task::Poll;

use async_lsp::{AnyRequest, ClientSocket};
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

/// Incoming messages a later decision of this branch handles, with that
/// decision. The phase 2 gate of the branch plan requires this list empty.
const PENDING: &[(&str, &str)] = &[];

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

/// REQ-9812: every message the client sends has a handler, or a decision
/// of this branch that adds one.
#[test]
fn every_incoming_message_has_a_handler_or_an_owner() {
    let model = meta_model();
    assert_eq!(model.version, "3.18.0");
    let handled = handled();
    let pending: BTreeSet<&str> = PENDING.iter().map(|(m, _)| *m).collect();
    let missing: Vec<&str> = incoming(&model)
        .map(|m| m.method.as_str())
        .filter(|m| !handled.contains(*m) && !pending.contains(m))
        .collect();
    assert!(missing.is_empty(), "no handler and no owner: {missing:?}");
}

/// The pending list shrinks as handlers land, and never names a message
/// the server already handles or one 3.18 doesn't define.
#[test]
fn the_pending_list_names_only_unhandled_messages() {
    let model = meta_model();
    let handled = handled();
    let defined: BTreeSet<&str> = incoming(&model).map(|m| m.method.as_str()).collect();
    for (method, owner) in PENDING {
        assert!(
            !handled.contains(*method),
            "{method} is handled; drop it from PENDING"
        );
        assert!(
            defined.contains(method),
            "{method} ({owner}) is not an incoming 3.18 message"
        );
    }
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
