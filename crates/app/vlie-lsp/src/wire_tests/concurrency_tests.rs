// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::Duration;

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::wire_tests::Wire;

enum WaitRequest {}

impl Request for WaitRequest {
    type Params = Value;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/wait");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

enum PingRequest {}

impl Request for PingRequest {
    type Params = Value;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/ping");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// A duplicate ID is malformed; it must not dispatch another handler
/// or replace the first request's cancellation handle.
#[tokio::test]
async fn duplicate_request_id_leaves_the_original_cancellable() {
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let entered = parking_lot::Mutex::new(Some(entered));
    let mut wire = Wire::serve(move |router| {
        router
            .request::<WaitRequest, _>(move |_, _| {
                if let Some(entered) = entered.lock().take() {
                    let _ = entered.send(());
                }
                std::future::pending::<Result<Value, async_lsp::ResponseError>>()
            })
            .request::<PingRequest, _>(|_, _| std::future::ready(Ok(json!("ping"))));
    });
    wire.initialize().await;
    wire.send_request(1, "test/wait", json!(null)).await;
    tokio::time::timeout(Duration::from_secs(10), waiting)
        .await
        .unwrap()
        .unwrap();
    wire.send_request(1, "test/ping", json!(null)).await;
    let duplicate = wire.response(1).await;
    assert_eq!(
        duplicate["error"]["code"],
        json!(async_lsp::ErrorCode::INVALID_REQUEST.0)
    );
    wire.notify("$/cancelRequest", json!({"id": 1})).await;
    let original = wire.response(1).await;
    assert_eq!(
        original["error"]["code"],
        json!(async_lsp::ErrorCode::REQUEST_CANCELLED.0)
    );
    wire.send_request(1, "test/ping", json!(null)).await;
    assert_eq!(wire.response(1).await["result"], json!("ping"));
}

/// Only an object containing a valid string or integer ID cancels a
/// request. An array's first value cannot cancel a string-ID request,
/// and the string is distinct from a numeric ID with the same spelling.
#[tokio::test]
async fn review_cancellation_requires_object_params_and_preserves_id_type() {
    let mut wire = Wire::serve(|router| {
        router
            .request::<WaitRequest, _>(|_, _| {
                std::future::pending::<Result<Value, async_lsp::ResponseError>>()
            })
            .request::<PingRequest, _>(|_, _| std::future::ready(Ok(json!("ping"))));
    });
    wire.initialize().await;
    wire.send(json!({"jsonrpc": "2.0", "id": "1", "method": "test/wait"}))
        .await;
    wire.send_request(1, "test/wait", Value::Null).await;
    wire.notify("$/cancelRequest", json!(["1"])).await;
    wire.notify("$/cancelRequest", json!({"id": 1})).await;
    let cancelled = wire.response(1).await;
    assert_eq!(
        cancelled["error"]["code"],
        async_lsp::ErrorCode::REQUEST_CANCELLED.0
    );
    wire.send_request(2, "test/ping", Value::Null).await;
    assert_eq!(wire.response(2).await["result"], "ping");
    assert!(!wire.seen().iter().any(|message| message["id"] == "1"));
    wire.notify("$/cancelRequest", json!({"id": "1"})).await;
    let cancelled = wire.until(|message| message["id"] == "1").await;
    assert_eq!(
        cancelled["error"]["code"],
        async_lsp::ErrorCode::REQUEST_CANCELLED.0
    );
}

/// REQ-1299, REQ-1300: many concurrent in-flight requests (more than
/// `available_parallelism()`) never deadlock the main loop, later requests
/// still answer immediately, and `$/cancelRequest` cancels any of them.
#[tokio::test(flavor = "multi_thread")]
async fn many_concurrent_requests_never_deadlock_main_loop() {
    let release = Arc::new(Notify::new());
    let wait_release = release.clone();
    let mut wire = Wire::serve(move |router| {
        router
            .request::<WaitRequest, _>(move |_, params| {
                let wait_release = wait_release.clone();
                async move {
                    let _ =
                        tokio::time::timeout(Duration::from_secs(30), wait_release.notified())
                            .await;
                    Ok(params)
                }
            })
            .request::<PingRequest, _>(|_, params| std::future::ready(Ok(params)));
    });
    wire.initialize().await;

    let count = std::thread::available_parallelism()
        .map_or(4, usize::from)
        .saturating_add(8);
    for id in 1..=(count as i64) {
        wire.send_request(id, "test/wait", json!({"id": id})).await;
    }
    // A later request must answer immediately even though `count` > CPU
    // cores are already in flight.
    let ping_id = (count as i64) + 100;
    wire.send_request(ping_id, "test/ping", json!("ok")).await;
    let pong = wire.response(ping_id).await;
    assert_eq!(pong["result"], json!("ok"), "{pong}");

    // Cancelling one in-flight request answers `-32800 RequestCancelled`
    // immediately while the rest remain parked.
    wire.notify("$/cancelRequest", json!({"id": 1})).await;
    let cancelled = wire.response(1).await;
    assert_eq!(
        cancelled["error"]["code"],
        json!(async_lsp::ErrorCode::REQUEST_CANCELLED.0),
        "{cancelled}"
    );

    release.notify_waiters();
    for id in 2..=(count as i64) {
        let answered = wire.response(id).await;
        assert_eq!(answered["result"], json!({"id": id}), "{answered}");
    }
}
