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
pub fn server_cancellable(method: &str, filter: &CapabilityFilter) -> bool {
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
pub fn superseded() -> ResponseError {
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
pub fn is_propagated(payload: &(dyn std::any::Any + Send)) -> bool {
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
pub fn revision_cancelled(db: &VlieDatabase) -> bool {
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
    crate::window_log::log_error(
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
            crate::window_log::show_error(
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

