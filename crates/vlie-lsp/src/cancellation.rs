// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Salsa cancellation layer (ADR-0441, REQ-9816, REQ-9817).
//!
//! A mutation of the database cancels every query running on an older
//! snapshot by unwinding with `salsa::Cancelled`. A handler whose request a
//! document edit cancelled reruns it on the new revision (REQ-9818), so a
//! cancellation that reaches this layer is one no rerun answers: a project
//! reload or a configuration change, or a request whose rerun was itself
//! superseded. It becomes the error code 3.18 gives it:
//!
//! - `-32802 ServerCancelled` for a document or workspace diagnostic pull,
//!   and for a semantic tokens request from a client that declares
//!   `serverCancelSupport`, because those clients retrigger the request;
//! - `-32801 ContentModified` for every other request.
//!
//! Any other panic passes through unchanged to the catch-unwind layer
//! outside this one, which turns it into `-32603 InternalError`, and so
//! does a panic Salsa propagated, because a client that retries it on the
//! same revision meets it again (REQ-8309).
//!
//! A notification or a loopback event has no response to carry a failure, and
//! a panic in one would unwind the main loop, so this layer catches it, reports
//! it to the user and keeps the loop running (REQ-9942). A document whose
//! change didn't finish stays poisoned.

use std::future::Future;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::pin::Pin;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use salsa::Database;
use tower::{Layer, Service};
use vlie_salsa::{Db as _, VlieDatabase};

use crate::bridge::Client;
use crate::capabilities::CapabilityFilter;

/// `-32802 ServerCancelled`, new in 3.17 and absent from `async-lsp`.
pub const SERVER_CANCELLED: ErrorCode = ErrorCode(-32802);

/// Whether the protocol allows the server to cancel this client's request
/// so the client asks again.
pub(crate) fn server_cancellable(method: &str, filter: &CapabilityFilter) -> bool {
    match method {
        "textDocument/diagnostic" | "workspace/diagnostic" => true,
        "textDocument/semanticTokens/full"
        | "textDocument/semanticTokens/full/delta"
        | "textDocument/semanticTokens/range" => filter.negotiated().semantic_server_cancel,
        _ => false,
    }
}

/// The error a cancelled request with `method` gets.
pub fn cancellation_error(method: &str, filter: &CapabilityFilter) -> ResponseError {
    if server_cancellable(method, filter) {
        ResponseError::new_with_data(
            SERVER_CANCELLED,
            "a newer revision cancelled the request",
            serde_json::json!({"retriggerRequest": true}),
        )
    } else {
        ResponseError::new(
            ErrorCode::CONTENT_MODIFIED,
            "the project changed while the request ran",
        )
    }
}

/// The error a request a newer one for its document superseded, or its
/// document's closing ended, gets (REQ-1355): `-32800 RequestCancelled`, as
/// if the client itself had cancelled it, never `-32802 ServerCancelled`,
/// which only server-cancellable requests may answer.
pub(crate) fn superseded() -> ResponseError {
    ResponseError::new(
        ErrorCode::REQUEST_CANCELLED,
        "a newer request for the document, or its closing, ended the request",
    )
}

/// Whether `payload` is a Salsa cancellation, as opposed to a panic.
///
/// A panic propagated from another thread is a panic, because no newer
/// revision fixes it; the executor tells the ones a cancellation caused
/// by whether a write waits on the revision.
pub fn is_cancellation(payload: &(dyn std::any::Any + Send)) -> bool {
    matches!(
        payload.downcast_ref::<salsa::Cancelled>(),
        Some(cancelled) if !matches!(cancelled, salsa::Cancelled::PropagatedPanic)
    )
}

/// Whether `payload` is Salsa's `PropagatedPanic`. Salsa unwinds a query
/// with it when the query waited on another thread's query and that thread
/// unwound, whatever unwound it, a pending write as much as a panic, and
/// when the query meets a cycle head that unwound earlier in the revision
/// (BUG-0854).
pub(crate) fn is_propagated(payload: &(dyn std::any::Any + Send)) -> bool {
    matches!(
        payload.downcast_ref::<salsa::Cancelled>(),
        Some(salsa::Cancelled::PropagatedPanic)
    )
}

/// Whether a write waits for `db`'s revision to end. The write can't
/// start until `db` drops, so while the caller holds `db` this tells a
/// `PropagatedPanic` the write caused, by cancelling the query it waited
/// on, from one a panic caused, which every run on the revision meets
/// again.
pub(crate) fn revision_cancelled(db: &VlieDatabase) -> bool {
    db.has_stale_load()
        || salsa::Cancelled::catch(AssertUnwindSafe(|| db.unwind_if_revision_cancelled())).is_err()
}

/// Builds [`SalsaCancellation`] layers.
#[derive(Clone)]
pub struct SalsaCancellationLayer {
    client: Client,
}

impl SalsaCancellationLayer {
    /// A layer that reads the client's capabilities through `client`, and
    /// logs a handler panic to it.
    pub fn new(client: Client) -> Self {
        SalsaCancellationLayer { client }
    }
}

impl<S> Layer<S> for SalsaCancellationLayer {
    type Service = SalsaCancellation<S>;

    fn layer(&self, inner: S) -> Self::Service {
        SalsaCancellation {
            inner,
            client: self.client.clone(),
        }
    }
}

/// The Salsa cancellation layer over service `S`.
pub struct SalsaCancellation<S> {
    inner: S,
    client: Client,
}

/// Log a handler panic the server recovers from (REQ-9822), and pass it on
/// to the catch-unwind layer, which answers it with `-32603`.
fn log_and_resume(client: &Client, method: &str, payload: Box<dyn std::any::Any + Send>) -> ! {
    crate::logging::record_panic(Some(method), None);
    crate::window::log_error(
        client,
        format!(
            "the {method} handler panicked: {}",
            crate::panic_message(&*payload)
        ),
    );
    resume_unwind(payload)
}

/// Run `handle`, the handler of notification or event `name`, and keep the
/// main loop running when it unwinds. A panic is reported to the user
/// (REQ-9822, REQ-9942). A Salsa cancellation is dropped, because the next
/// request computes the answer again.
fn isolated(
    client: &Client,
    name: &str,
    handle: impl FnOnce() -> ControlFlow<async_lsp::Result<()>>,
) -> ControlFlow<async_lsp::Result<()>> {
    // Asserting unwind safety accepts that the state may hold part of the
    // handler's work: ending the server would lose all of it, and a document's
    // text, the one part a client can't see is wrong, stays poisoned.
    match catch_unwind(AssertUnwindSafe(handle)) {
        Ok(flow) => flow,
        Err(payload) if is_cancellation(&*payload) => ControlFlow::Continue(()),
        Err(payload) => {
            crate::logging::record_panic(Some(name), None);
            crate::window::show_error(
                client,
                format!(
                    "the {name} handler panicked: {}",
                    crate::panic_message(&*payload)
                ),
            );
            ControlFlow::Continue(())
        }
    }
}

impl<S> Service<AnyRequest> for SalsaCancellation<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + Unpin + 'static,
{
    type Response = S::Response;
    type Error = ResponseError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, ResponseError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        let method = request.method.clone();
        let client = self.client.clone();
        // The handler's synchronous phase runs here, and can be cancelled
        // too, before any future exists.
        let future = match catch_unwind(AssertUnwindSafe(|| self.inner.call(request))) {
            Ok(future) => future,
            Err(payload) if is_cancellation(&*payload) => {
                let error = cancellation_error(&method, client.filter());
                return Box::pin(async move { Err(error) });
            }
            Err(payload) => log_and_resume(&client, &method, payload),
        };
        Box::pin(Guarded {
            future,
            method,
            client,
        })
    }
}

impl<S> LspService for SalsaCancellation<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + Unpin + 'static,
{
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        let method = notification.method.clone();
        let inner = &mut self.inner;
        isolated(&self.client, &method, || inner.notify(notification))
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        let name = event.type_name();
        let inner = &mut self.inner;
        isolated(&self.client, name, || inner.emit(event))
    }
}

/// A request future whose Salsa cancellation becomes its error code.
struct Guarded<F> {
    future: F,
    method: String,
    client: Client,
}

impl<F, T> Future for Guarded<F>
where
    F: Future<Output = Result<T, ResponseError>> + Unpin,
{
    type Output = Result<T, ResponseError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        match catch_unwind(AssertUnwindSafe(|| Pin::new(&mut this.future).poll(cx))) {
            Ok(poll) => poll,
            Err(payload) if is_cancellation(&*payload) => {
                Poll::Ready(Err(cancellation_error(&this.method, this.client.filter())))
            }
            Err(payload) => log_and_resume(&this.client, &this.method, payload),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        use crate::guard::tests::Wire;
        use gen_lsp_types::{
            DocumentDiagnosticRequest, HoverRequest, SemanticTokensDeltaRequest,
            SemanticTokensRangeRequest, SemanticTokensRequest, WorkspaceDiagnosticRequest,
        };

        async fn canceled<T>() -> Result<T, ResponseError> {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite));
        }

        for support in [false, true] {
            let mut wire = Wire::serve(|router| {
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
            const METHOD: LspRequestMethod<'static> =
                LspRequestMethod::Custom("test/snapshotPanic");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }

        let mut wire = crate::guard::tests::Wire::serve(|router| {
            router
                .request::<SyncPanic, _>(
                    |_, _| -> std::future::Ready<Result<Value, ResponseError>> {
                        panic!("sync handler exploded");
                    },
                )
                .request::<SnapshotPanic, _>(|state, _| {
                    crate::executor::request_snapshot::<SnapshotPanic, Value, _>(state, |_| {
                        panic!("snapshot worker exploded");
                    })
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
                "cancellation::tests::a_handler_panic_is_recorded_with_method_and_current_folders";
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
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
                if event.metadata().target() != crate::logging::RECORD_TARGET {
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
        tracing::subscriber::set_global_default(
            tracing_subscriber::registry().with(records.clone()),
        )
        .unwrap();
        crate::logging::log_panics();
        crate::logging::record_panics();
        crate::logging::set_process_origin("lsp", "/start".into());

        enum Panics {}
        impl Request for Panics {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/panics");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        let mut wire = crate::guard::tests::Wire::serve(|router| {
            router.request::<Panics, _>(
                |_, _| -> std::future::Ready<Result<Value, ResponseError>> {
                    panic!("SecretSource");
                },
            );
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
}
