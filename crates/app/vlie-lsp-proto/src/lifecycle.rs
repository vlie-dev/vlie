// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lifecycle layer: `initialize`, `shutdown` and `exit` (REQ-1296).
//!
//! Vlie's own, as ADR-1295 designs, because `async-lsp`'s has open lifecycle
//! defects. Before `initialize` a request gets `-32002 ServerNotInitialized`
//! and a notification is dropped, as the specification requires. A second
//! `initialize` and any request after `shutdown` get `-32600
//! InvalidRequest`. A valid `exit` stops the main loop whenever it comes,
//! and the process exits 0 only when a valid `shutdown` came first.

use std::future::{Future, ready};
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use futures::future::Either;
use gen_lsp_types::InitializeParams;
use parking_lot::Mutex;
use tower::{Layer, Service};

use crate::router::decode;

/// Where the session is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Phase {
    Uninitialized,
    Initializing,
    Failed,
    AwaitingInitialized,
    Running,
    ShutDown,
}

/// Whether `exit` followed `shutdown`, read after the main loop ends.
#[derive(Clone, Debug, Default)]
pub struct ExitStatus(Arc<AtomicBool>);

impl ExitStatus {
    /// The process exit code the specification asks for: 0 after a
    /// `shutdown`, 1 otherwise.
    pub fn code(&self) -> i32 {
        if self.0.load(Ordering::SeqCst) { 0 } else { 1 }
    }
}

/// The lifecycle layer over service `S`.
pub struct Lifecycle<S> {
    inner: S,
    phase: Arc<Mutex<Phase>>,
    exit: ExitStatus,
}

/// Builds [`Lifecycle`] layers that report through one [`ExitStatus`].
#[derive(Clone, Debug, Default)]
pub struct LifecycleLayer {
    exit: ExitStatus,
}

impl LifecycleLayer {
    /// A layer whose exit status `exit` reads.
    pub fn new(exit: ExitStatus) -> Self {
        LifecycleLayer { exit }
    }
}

impl<S> Layer<S> for LifecycleLayer {
    type Service = Lifecycle<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Lifecycle {
            inner,
            phase: Arc::new(Mutex::new(Phase::Uninitialized)),
            exit: self.exit.clone(),
        }
    }
}

type LifecycleResult<T> = Pin<Box<dyn Future<Output = Result<T, ResponseError>> + Send>>;

impl<S> Service<AnyRequest> for Lifecycle<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
    S::Response: Send + 'static,
{
    type Response = S::Response;
    type Error = ResponseError;
    type Future = Either<S::Future, LifecycleResult<S::Response>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        let refuse = |code: ErrorCode, message: &str| {
            Either::Right(
                Box::pin(ready(Err(ResponseError::new(code, message)))) as LifecycleResult<_>
            )
        };
        let phase = *self.phase.lock();
        match (phase, request.method.as_str()) {
            (Phase::Uninitialized, "initialize") => {
                if !request.params.is_object() {
                    return refuse(
                        ErrorCode::INVALID_PARAMS,
                        "initialize takes object parameters",
                    );
                }
                let params: InitializeParams = match decode(&request.params) {
                    Ok(params) => params,
                    Err(error) => {
                        return Either::Right(Box::pin(ready(Err(ResponseError::new(
                            ErrorCode::INVALID_PARAMS,
                            error,
                        )))));
                    }
                };
                if params.process_id.is_some_and(|id| id <= 0) {
                    return refuse(
                        ErrorCode::INVALID_PARAMS,
                        "processId must be positive or null",
                    );
                }
                *self.phase.lock() = Phase::Initializing;
                let response = self.inner.call(request);
                let phase = self.phase.clone();
                Either::Right(Box::pin(async move {
                    match response.await {
                        Ok(result) => {
                            *phase.lock() = Phase::AwaitingInitialized;
                            Ok(result)
                        }
                        Err(mut error) => {
                            *phase.lock() = Phase::Failed;
                            // Error data for a failed initialization tells
                            // the client whether this connection can retry.
                            error.data = Some(serde_json::json!({"retry": false}));
                            Err(error)
                        }
                    }
                }))
            }
            (
                Phase::Initializing | Phase::Failed | Phase::AwaitingInitialized | Phase::Running,
                "initialize",
            ) => refuse(
                ErrorCode::INVALID_REQUEST,
                "initialize has already been requested",
            ),
            (Phase::Uninitialized | Phase::Initializing | Phase::Failed, _) => refuse(
                ErrorCode::SERVER_NOT_INITIALIZED,
                "the server is not initialized",
            ),
            (Phase::AwaitingInitialized | Phase::Running, "shutdown") => {
                if !request.params.is_null() {
                    return refuse(ErrorCode::INVALID_PARAMS, "shutdown takes no parameters");
                }
                *self.phase.lock() = Phase::ShutDown;
                self.exit.0.store(true, Ordering::SeqCst);
                Either::Left(self.inner.call(request))
            }
            (Phase::AwaitingInitialized, _) => refuse(
                ErrorCode::INVALID_REQUEST,
                "the server is waiting for the initialized notification",
            ),
            (Phase::Running, _) => Either::Left(self.inner.call(request)),
            (Phase::ShutDown, _) => {
                refuse(ErrorCode::INVALID_REQUEST, "the server is shutting down")
            }
        }
    }
}

impl<S> LspService for Lifecycle<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
    S::Response: Send + 'static,
{
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        if notification.method == "exit" {
            if notification.params.is_null() {
                return ControlFlow::Break(Ok(()));
            }
            tracing::warn!("dropping an exit notification with parameters");
            return ControlFlow::Continue(());
        }
        let phase = *self.phase.lock();
        match (phase, notification.method.as_str()) {
            (Phase::AwaitingInitialized, "initialized") if notification.params.is_object() => {
                *self.phase.lock() = Phase::Running;
                self.inner.notify(notification)
            }
            (Phase::AwaitingInitialized | Phase::Running, "initialized") => {
                tracing::warn!("dropping a malformed or repeated initialized notification");
                ControlFlow::Continue(())
            }
            (Phase::Running, _) => self.inner.notify(notification),
            _ => ControlFlow::Continue(()),
        }
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.emit(event)
    }
}

