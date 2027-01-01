// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::{ErrorCode, ResponseError};
use serde_json::json;

use vlie_lsp_protocol::cancellation::*;
use vlie_lsp_protocol::capabilities::CapabilityFilter;

#[test]
fn a_diagnostic_pull_is_server_cancelled() {
    let filter = CapabilityFilter::new();
    assert_eq!(
        cancellation_error("textDocument/diagnostic", &filter).code,
        SERVER_CANCELLED
    );
    assert_eq!(
        cancellation_error("textDocument/hover", &filter).code,
        ErrorCode::CONTENT_MODIFIED
    );
}

/// REQ-9816: a server cancellation says to ask again. A client reads
/// `data.retriggerRequest`, and a `null` in place of `data` breaks
/// Neovim's diagnostic handler.
#[test]
fn a_server_cancellation_carries_its_retrigger_data() {
    let error = cancellation_error("textDocument/diagnostic", &CapabilityFilter::new());
    assert_eq!(error.data, Some(json!({"retriggerRequest": true})));
}

/// REQ-9816: semantic tokens are server-cancelled only for a client
/// that declares `serverCancelSupport`.
#[test]
fn semantic_tokens_follow_server_cancel_support() {
    let without = CapabilityFilter::new();
    assert_eq!(
        cancellation_error("textDocument/semanticTokens/full", &without).code,
        ErrorCode::CONTENT_MODIFIED
    );
    let with = CapabilityFilter::new();
    with.set_client(json!({"textDocument": {"semanticTokens": {"serverCancelSupport": true}}}));
    assert_eq!(
        cancellation_error("textDocument/semanticTokens/full", &with).code,
        SERVER_CANCELLED
    );
}

/// Exercise the cancellation layer's actual response envelopes for
/// every method that allows server cancellation, including all three
/// semantic token forms with and without the client's permission.
#[tokio::test]
async fn review_server_cancellation_wire_codes_and_retrigger_data() {
    use gen_lsp_types::{
        DocumentDiagnosticRequest, HoverRequest, SemanticTokensDeltaRequest,
        SemanticTokensRangeRequest, SemanticTokensRequest, WorkspaceDiagnosticRequest,
    };

    async fn canceled<T>() -> Result<T, ResponseError> {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite));
    }

    for support in [false, true] {
        let mut wire = super::serve(|router| {
            router
                .request::<DocumentDiagnosticRequest, _>(|_, _| canceled())
                .request::<WorkspaceDiagnosticRequest, _>(|_, _| canceled())
                .request::<SemanticTokensRequest, _>(|_, _| canceled())
                .request::<SemanticTokensDeltaRequest, _>(|_, _| canceled())
                .request::<SemanticTokensRangeRequest, _>(|_, _| canceled())
                .request::<HoverRequest, _>(|_, _| canceled());
        });
        wire.initialize_with(json!({"capabilities": {"textDocument": {"semanticTokens": {
            "requests": {"full": {"delta": true}, "range": true},
            "tokenTypes": [], "tokenModifiers": [], "formats": ["relative"],
            "serverCancelSupport": support
        }}}}))
        .await;
        let document = json!({"uri": "file:///A.java"});
        for (method, params, can_cancel) in [
            (
                "textDocument/diagnostic",
                json!({"textDocument": document}),
                true,
            ),
            (
                "workspace/diagnostic",
                json!({"previousResultIds": []}),
                true,
            ),
            (
                "textDocument/semanticTokens/full",
                json!({"textDocument": document}),
                support,
            ),
            (
                "textDocument/semanticTokens/full/delta",
                json!({"textDocument": document, "previousResultId": "old"}),
                support,
            ),
            (
                "textDocument/semanticTokens/range",
                json!({"textDocument": document, "range": {
                    "start": {"line": 0, "character": 0}, "end": {"line": 1, "character": 0}
                }}),
                support,
            ),
            (
                "textDocument/hover",
                json!({"textDocument": document, "position": {"line": 0, "character": 0}}),
                false,
            ),
        ] {
            wire.send_request(1, method, params).await;
            let response = wire.response(1).await;
            let expected = if can_cancel { -32802 } else { -32801 };
            assert_eq!(response["error"]["code"], expected, "{method}: {response}");
            assert_eq!(
                response["error"]["data"],
                if can_cancel {
                    json!({"retriggerRequest": true})
                } else {
                    serde_json::Value::Null
                }
            );
            assert_eq!(response["jsonrpc"], "2.0");
            assert_eq!(response["id"], 1);
            assert!(
                response["error"]["message"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            );
            assert!(response.get("result").is_none());
        }
    }
}

#[test]
fn a_propagated_panic_is_not_a_cancellation() {
    let pending: Box<dyn std::any::Any + Send> = Box::new(salsa::Cancelled::PendingWrite);
    let propagated: Box<dyn std::any::Any + Send> = Box::new(salsa::Cancelled::PropagatedPanic);
    assert!(is_cancellation(&*pending));
    assert!(!is_cancellation(&*propagated));
}

/// REQ-1297, REQ-9822: a panicking request handler (both synchronous on
/// the main loop and inside `executor::on_snapshot`) answers `-32603
/// InternalError`, logs the recovered failure, and leaves the server able
/// to answer subsequent requests.
#[tokio::test(flavor = "multi_thread")]
async fn panicking_request_handler_answers_internal_error_and_server_keeps_serving() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::Value;

    enum SyncPanic {}

    impl Request for SyncPanic {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/syncPanic");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    enum SnapshotPanic {}

    impl Request for SnapshotPanic {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/snapshotPanic");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let mut wire = super::serve(|router| {
        router
            .request::<SyncPanic, _>(|_, _| -> std::future::Ready<Result<Value, ResponseError>> {
                panic!("sync handler exploded");
            })
            .request::<SnapshotPanic, _>(|state, _| {
                vlie_lsp_session::executor::requests::request_snapshot::<SnapshotPanic, Value, _>(
                    state,
                    |_| {
                        panic!("snapshot worker exploded");
                    },
                )
            });
    });

    // A revision change under a request answers it `ContentModified`,
    // so the requests wait for the load and the usage collection.
    wire.initialize_full(json!({})).await;
    let uri = "file:///panic/A.java";
    let text = "class A { int value; void f() { int x = value; } }\n";
    wire.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": text}}),
    )
    .await;

    wire.wait_for_usage_collection().await;

    wire.send_request(1, "test/syncPanic", json!(null)).await;
    let sync_err = wire.response(1).await;
    assert_eq!(
        sync_err["error"]["code"],
        json!(ErrorCode::INTERNAL_ERROR.0),
        "sync panic answers -32603 InternalError: {sync_err}"
    );

    wire.send_request(2, "test/snapshotPanic", json!(null))
        .await;
    let snap_err = wire.response(2).await;
    assert_eq!(
        snap_err["error"]["code"],
        json!(ErrorCode::INTERNAL_ERROR.0),
        "snapshot panic answers -32603 InternalError: {snap_err}"
    );
    assert!(
        snap_err["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("snapshot worker exploded")),
        "{snap_err}"
    );

    // Subsequent real requests continue succeeding after both panics.
    let at = text.find("value;").expect("value use in source");
    // The open's own write may cancel a request that runs beside it,
    // which a client sends again, as `ContentModified` says.
    let mut id = 3;
    let hover = loop {
        wire.send_request(
            id,
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": {"line": 0, "character": at}}),
        )
        .await;
        let hover = wire.response(id).await;
        if hover["error"]["code"] != json!(ErrorCode::CONTENT_MODIFIED.0) {
            break hover;
        }
        id += 1;
    };
    assert!(
        hover.get("error").is_none() && !hover["result"].is_null(),
        "server keeps serving after panics: {hover}"
    );
    assert!(
        wire.seen()
            .iter()
            .any(|m| m["method"] == "window/logMessage"
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|msg| msg.contains("sync handler exploded"))),
        "sync handler panic is logged via window/logMessage: {:?}",
        wire.seen()
    );
}

/// A handler's panic is recorded with its method and the folders the
/// client has open now.
#[tokio::test(flavor = "multi_thread")]
async fn a_handler_panic_is_recorded_with_method_and_current_folders() {
    const CHILD: &str = "VLIE_TEST_LSP_RECORDS";
    if std::env::var_os(CHILD).is_none() {
        // The hook and the subscriber belong to a process.
        let name =
            "wire::cancellation_tests::a_handler_panic_is_recorded_with_method_and_current_folders";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "{output:?}"
        );
        return;
    }
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::Value;
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct Records(std::sync::Arc<parking_lot::Mutex<Vec<String>>>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Records {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() != vlie_lsp_protocol::logging::RECORD_TARGET {
                return;
            }
            let mut text = String::new();
            event.record(
                &mut |field: &tracing::field::Field, value: &dyn std::fmt::Debug| {
                    text.push_str(&format!("{field}={value:?};"));
                },
            );
            self.0.lock().push(text);
        }
    }
    let records = Records::default();
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(records.clone()))
        .unwrap();
    vlie_lsp_protocol::logging::log_panics();
    vlie_lsp_protocol::logging::record_panics();
    vlie_lsp_protocol::logging::set_process_origin("lsp", "/start".into());

    enum Panics {}
    impl Request for Panics {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/panics");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let mut wire = super::serve(|router| {
        router.request::<Panics, _>(|_, _| -> std::future::Ready<Result<Value, ResponseError>> {
            panic!("SecretSource");
        });
    });
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let folder = |at: usize| {
        let path = dirs[at].path().canonicalize().unwrap();
        json!({"uri": format!("file://{}", path.display()), "name": "f"})
    };
    wire.initialize_full(json!({})).await;
    for (id, added, removed) in [
        (1, vec![folder(0), folder(1)], vec![]),
        (2, vec![], vec![folder(0)]),
    ] {
        wire.notify(
            "workspace/didChangeWorkspaceFolders",
            json!({"event": {"added": added, "removed": removed}}),
        )
        .await;
        wire.send_request(id, "test/panics", json!(null)).await;
        wire.response(id).await;
    }
    let records = records.0.lock();
    let by_method: Vec<_> = records
        .iter()
        .filter(|record| record.contains("test/panics"))
        .collect();
    assert_eq!(by_method.len(), 2, "{records:?}");
    let name = |at: usize| dirs[at].path().file_name().unwrap().to_str().unwrap();
    assert!(
        by_method[0].contains(name(0)) && by_method[0].contains(name(1)),
        "{records:?}"
    );
    assert!(
        !by_method[1].contains(name(0)) && by_method[1].contains(name(1)),
        "{records:?}"
    );
    assert!(!records.iter().any(|record| record.contains("SecretSource")));
}
