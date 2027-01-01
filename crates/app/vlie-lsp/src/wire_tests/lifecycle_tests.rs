// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::ready;
use std::ops::ControlFlow;
use std::sync::Arc;

use async_lsp::{AnyRequest, ErrorCode, LspService, ResponseError};
use parking_lot::Mutex;
use tower::{Layer, Service};

use crate::capabilities::CapabilityFilter;
use crate::lifecycle::*;
use crate::router::Router;
use gen_lsp_types::{InitializeRequest, ShutdownRequest};
use serde_json::{Value, json};

fn request(method: &str, params: &Value) -> AnyRequest {
    serde_json::from_value(json!({"id": 1, "method": method, "params": params})).unwrap()
}

/// The client must finish the one initialized notification before
/// issuing ordinary requests. Invalid or repeated notifications cannot
/// run its startup handler.
#[tokio::test]
async fn review_initialized_is_accepted_only_once_after_the_response() {
    use gen_lsp_types::{InitializedNotification, LspRequestMethod, MessageDirection, Request};
    use std::sync::atomic::{AtomicUsize, Ordering};

    enum Count {}
    impl Request for Count {
        type Params = Value;
        type Result = usize;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/initializedCount");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let count = Arc::new(AtomicUsize::new(0));
    let mut wire = crate::wire_tests::Wire::serve(move |router| {
        let read = count.clone();
        router
            .notification::<InitializedNotification>(move |_, _| {
                count.fetch_add(1, Ordering::SeqCst);
                ControlFlow::Continue(())
            })
            .request::<Count, _>(move |_, _| ready(Ok(read.load(Ordering::SeqCst))));
    });
    wire.notify("initialized", json!({})).await;
    wire.send_request(
        0,
        "initialize",
        json!({"processId": null, "capabilities": {}}),
    )
    .await;
    assert!(wire.response(0).await.get("result").is_some());
    wire.notify("initialized", json!([])).await;
    wire.send_request(1, "test/initializedCount", Value::Null)
        .await;
    assert_eq!(
        wire.response(1).await["error"]["code"],
        ErrorCode::INVALID_REQUEST.0
    );
    wire.notify("initialized", json!({})).await;
    wire.notify("initialized", json!({})).await;
    wire.send_request(2, "test/initializedCount", Value::Null)
        .await;
    assert_eq!(wire.response(2).await["result"], json!(1));
}

#[tokio::test]
async fn malformed_lifecycle_requests_leave_the_phase_unchanged() {
    let mut router = Router::new((), Arc::new(CapabilityFilter::new()));
    router.request::<InitializeRequest, _>(|_, _| ready(Ok(Default::default())));
    router.request::<ShutdownRequest, _>(|_, ()| ready(Ok(())));
    let exit = ExitStatus::default();
    let mut lifecycle = LifecycleLayer::new(exit.clone()).layer(router);
    let error = lifecycle
        .call(request("initialize", &json!({})))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
    let error = lifecycle
        .call(request("shutdown", &Value::Null))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SERVER_NOT_INITIALIZED);
    let error = lifecycle
        .call(request(
            "initialize",
            &json!({"processId": -1, "rootUri": null, "capabilities": {}}),
        ))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
    let initialize = lifecycle.call(request(
        "initialize",
        &json!({"processId": null, "rootUri": null, "capabilities": {}}),
    ));
    let error = lifecycle
        .call(request("shutdown", &Value::Null))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SERVER_NOT_INITIALIZED);
    initialize.await.unwrap();
    let malformed_exit =
        serde_json::from_value(json!({"method": "exit", "params": {"unexpected": true}})).unwrap();
    assert!(lifecycle.notify(malformed_exit).is_continue());
    let error = lifecycle
        .call(request("shutdown", &json!({"unexpected": true})))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::INVALID_PARAMS);
    assert_eq!(exit.code(), 1);
    lifecycle
        .call(request("shutdown", &Value::Null))
        .await
        .unwrap();
    assert_eq!(exit.code(), 0);
}

/// REQ-1296, REQ-9810: an integer past the range of a `uinteger` is refused before the
/// handshake begins, so the client can still initialize the session.
#[tokio::test]
async fn an_initialize_request_past_the_range_of_a_uinteger_can_be_repeated() {
    const LAST: u32 = i32::MAX.unsigned_abs();
    let mut router = Router::new((), Arc::new(CapabilityFilter::new()));
    router.request::<InitializeRequest, _>(|_, _| ready(Ok(Default::default())));
    let mut lifecycle = LifecycleLayer::new(ExitStatus::default()).layer(router);
    let initialize = |limit: u32| {
        let folding = json!({"rangeLimit": limit});
        request(
            "initialize",
            &json!({
                "processId": null, "rootUri": null,
                "capabilities": {"textDocument": {"foldingRange": folding}}
            }),
        )
    };
    for limit in [LAST + 1, u32::MAX] {
        let error = lifecycle.call(initialize(limit)).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::INVALID_PARAMS, "{error}");
        assert_eq!(error.data, None);
    }
    lifecycle.call(initialize(LAST)).await.unwrap();
}

/// Record the handshake's required and optional fields at the typed
/// boundary. Startup work may begin only after the handshake.
#[tokio::test]
async fn review_initialize_accepts_nullable_and_optional_fields() {
    use gen_lsp_types::{InitializeResult, ServerInfo};
    let accepted = Arc::new(Mutex::new(None));
    let captured = accepted.clone();
    let mut wire = crate::wire_tests::Wire::serve(move |router| {
        router.request::<InitializeRequest, _>(move |_, params| {
            *captured.lock() = Some(serde_json::to_value(params).unwrap());
            ready(Ok(InitializeResult {
                capabilities: Default::default(),
                server_info: Some(ServerInfo {
                    name: "test editor server".to_owned(),
                    version: None,
                }),
            }))
        });
    });
    let mut id = 0;
    // The required capability object and integer/null process ID, and
    // every optional field's documented JSON type.
    for malformed in [
        json!({"processId": null, "rootUri": null}),
        json!({"processId": "123", "capabilities": {}}),
        json!({"processId": 2147483648u64, "capabilities": {}}),
        json!({"processId": 0, "capabilities": {}}),
        json!({"rootUri": 17, "capabilities": {}}),
        json!({"rootPath": true, "capabilities": {}}),
        json!({"clientInfo": {"version": "1"}, "capabilities": {}}),
        json!({"locale": 1, "capabilities": {}}),
        json!({"trace": 5, "capabilities": {}}),
        json!({"workDoneToken": false, "capabilities": {}}),
        json!({"workspaceFolders": [{"uri": "file:///x"}], "capabilities": {}}),
    ] {
        id += 1;
        wire.send_request(id, "initialize", malformed).await;
        let response = wire.response(id).await;
        assert_eq!(response["error"]["code"], -32602, "{response}");
        assert!(response.get("result").is_none(), "{response}");
    }
    assert!(accepted.lock().is_none());
    let params = json!({
        "processId": null,
        "rootUri": null,
        "rootPath": "/legacy",
        "capabilities": {},
        "clientInfo": {"name": "Éditeur", "version": "1.2"},
        "locale": "fr-CA",
        "initializationOptions": {"nested": [true, null, 0.125, -2147483648i64, 2147483647]},
        "trace": "messages",
        "workDoneToken": "initialize",
        "workspaceFolders": [{"uri": "file:///x", "name": "X"}],
        "unknown": "ignored"
    });
    id += 1;
    wire.send_request(id, "initialize", params.clone()).await;
    let response = wire.response(id).await;
    assert_eq!(response["jsonrpc"], "2.0");
    assert_eq!(response["id"], id);
    assert_eq!(response["result"]["capabilities"], json!({}));
    assert_eq!(
        response["result"]["serverInfo"],
        json!({"name": "test editor server"})
    );
    assert!(response.get("error").is_none(), "{response}");
    let mut expected = params.as_object().unwrap().clone();
    expected.remove("unknown");
    assert_eq!(*accepted.lock(), Some(Value::Object(expected)));

    // Omitting the nullable historical fields remains accepted by a
    // separate connection. The real server supplies its own identity.
    let mut wire = crate::wire_tests::Wire::serve(|_| {});
    wire.send_request(1, "initialize", json!({"capabilities": {}}))
        .await;
    let initialized = wire.response(1).await;
    assert_eq!(
        initialized["result"]["serverInfo"],
        json!({
            "name": "vlie", "version": env!("CARGO_PKG_VERSION")
        })
    );
    assert_eq!(
        initialized["result"]["capabilities"]["positionEncoding"],
        "utf-16"
    );
    for message in wire.seen() {
        assert!(
            matches!(
                message["method"].as_str(),
                Some(
                    "window/showMessage"
                        | "window/logMessage"
                        | "telemetry/event"
                        | "window/showMessageRequest"
                )
            ),
            "unexpected pre-initialization message: {message}"
        );
    }
    wire.send_request(2, "textDocument/hover", json!({})).await;
    assert_eq!(wire.response(2).await["error"]["code"], -32600);
    wire.send_request(3, "shutdown", Value::Null).await;
    assert_eq!(
        wire.response(3).await,
        json!({"jsonrpc": "2.0", "id": 3, "result": null})
    );
    wire.notify("exit", Value::Null).await;
}

/// A well-formed failed initialization has explicit retry information,
/// and never starts the normal request or notification handlers.
#[tokio::test]
async fn review_failed_initialization_reports_retry_and_refuses_work() {
    let mut wire = crate::wire_tests::Wire::serve(|router| {
        router.request::<InitializeRequest, _>(|_, _| {
            ready(Err(ResponseError::new(
                ErrorCode::REQUEST_FAILED,
                "initialization failed",
            )))
        });
    });
    let params = json!({"processId": null, "rootUri": null, "capabilities": {}});
    wire.send_request(1, "initialize", params.clone()).await;
    assert_eq!(
        wire.response(1).await,
        json!({
            "jsonrpc": "2.0", "id": 1,
            "error": {"code": -32803, "message": "initialization failed", "data": {"retry": false}}
        })
    );
    wire.notify("initialized", json!({})).await;
    wire.send_request(2, "textDocument/hover", json!({})).await;
    assert_eq!(wire.response(2).await["error"]["code"], -32002);
    wire.send_request(3, "initialize", params).await;
    assert_eq!(wire.response(3).await["error"]["code"], -32600);
    wire.send_request(4, "shutdown", Value::Null).await;
    assert_eq!(wire.response(4).await["error"]["code"], -32002);
    wire.notify("exit", Value::Null).await;
}
