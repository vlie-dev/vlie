// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lifecycle layer: `initialize`, `shutdown` and `exit` (REQ-1296).
//!
//! Vlie's own, as ADR-1295 designs, because `async-lsp`'s has open lifecycle
//! defects. Before `initialize` a request gets `-32002 ServerNotInitialized`
//! and a notification is dropped, as the specification requires. A second
//! `initialize` and any request after `shutdown` get `-32600
//! InvalidRequest`. `exit` stops the main loop whenever it comes, and the
//! process exits 0 only when `shutdown` came first.

use std::future::ready;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use futures::future::Either;
use tower::{Layer, Service};

/// Where the session is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Phase {
    Uninitialized,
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
    phase: Phase,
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
            phase: Phase::Uninitialized,
            exit: self.exit.clone(),
        }
    }
}

impl<S> Service<AnyRequest> for Lifecycle<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = ResponseError;
    type Future = Either<S::Future, std::future::Ready<Result<S::Response, ResponseError>>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        let refuse = |code: ErrorCode, message: &str| {
            Either::Right(ready(Err(ResponseError::new(code, message))))
        };
        match (self.phase, request.method.as_str()) {
            (Phase::Uninitialized, "initialize") => {
                self.phase = Phase::Running;
                Either::Left(self.inner.call(request))
            }
            (Phase::Uninitialized, _) => refuse(
                ErrorCode::SERVER_NOT_INITIALIZED,
                "the server is not initialized",
            ),
            (Phase::Running, "initialize") => refuse(
                ErrorCode::INVALID_REQUEST,
                "the server is already initialized",
            ),
            (Phase::Running, "shutdown") => {
                self.phase = Phase::ShutDown;
                self.exit.0.store(true, Ordering::SeqCst);
                Either::Left(self.inner.call(request))
            }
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
{
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        if notification.method == "exit" {
            return ControlFlow::Break(Ok(()));
        }
        match self.phase {
            Phase::Running => self.inner.notify(notification),
            Phase::Uninitialized | Phase::ShutDown => ControlFlow::Continue(()),
        }
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.emit(event)
    }
}
