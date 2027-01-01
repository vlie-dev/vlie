// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The priority layer: interactive requests never wait behind background
//! ones (REQ-1300, ADR-8790).
//!
//! Background requests, the workspace-wide searches and diagnostic pulls,
//! take a permit from a pool smaller than the worker count before they run.
//! Every other request runs at once. So however many background requests are
//! in flight, a worker stays free for completion, hover or go-to-definition,
//! which the user waits on. The pool also bounds the database handles
//! background work holds (`budget`).

mod budget;
mod scope;

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, LspService, ResponseError};
use tokio::sync::Semaphore;
use tower::{Layer, Service};

pub use self::budget::{Budget, Workers};
use self::scope::with_background_pool;
pub use self::scope::{carry_background, claim_background_pool};

/// Whether a request with `method` runs in the background pool.
pub fn is_background(method: &str) -> bool {
    matches!(
        method,
        "textDocument/diagnostic"
            | "workspace/diagnostic"
            | "workspace/symbol"
            | "workspaceSymbol/resolve"
            | "textDocument/references"
            | "callHierarchy/incomingCalls"
            | "callHierarchy/outgoingCalls"
            | "typeHierarchy/supertypes"
            | "typeHierarchy/subtypes"
            | "textDocument/codeLens"
            | "workspace/willRenameFiles"
            | "workspace/executeCommand"
            | "vlie/textSearch"
    )
}

/// Construct the analysis scheduler using the LSP snapshot budget for its
/// background lane. Daemon sessions share the returned scheduler.
///
/// # Errors
/// Returns the error from starting the analysis pool.
pub fn scheduler(jobs: vlie_analysis::Jobs) -> std::io::Result<vlie_runtime::scheduler::Scheduler> {
    vlie_runtime::scheduler::Scheduler::new(jobs.threads(), Budget::slots_for_jobs(jobs))
}

/// Builds [`Priority`] layers sharing one background pool.
#[derive(Clone)]
pub struct PriorityLayer {
    budget: Budget,
}

impl PriorityLayer {
    /// A test layer whose background pool holds `slots` permits.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn new(slots: usize) -> Self {
        PriorityLayer {
            budget: Budget::new(slots),
        }
    }

    /// A pool sized for `jobs`: one permit for each worker beside a batch's
    /// coordinator, `jobs - 1`, at most half the snapshot guard's limit of
    /// 16 live database snapshots, and at least one.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn for_jobs(jobs: vlie_analysis::Jobs) -> Self {
        PriorityLayer {
            budget: Budget::for_jobs(jobs),
        }
    }

    /// Share the background admission budget of the analysis scheduler.
    pub fn shared(scheduler: &vlie_runtime::scheduler::Scheduler) -> Self {
        Self {
            budget: Budget::shared(scheduler),
        }
    }

    /// The background budget, which the server's snapshot jobs and their
    /// batches' workers share with the requests this layer admits.
    pub fn budget(&self) -> Budget {
        self.budget.clone()
    }
}

impl<S> Layer<S> for PriorityLayer {
    type Service = Priority<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Priority {
            inner,
            background: self.budget.pool(),
        }
    }
}

/// The priority layer over service `S`.
pub struct Priority<S> {
    inner: S,
    background: Arc<Semaphore>,
}

impl<S> Service<AnyRequest> for Priority<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = ResponseError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, ResponseError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        if !is_background(&request.method) {
            return Box::pin(self.inner.call(request));
        }
        background_call(self.background.clone(), || self.inner.call(request))
    }
}

/// Dispatch an admitted background request with the executor's permit
/// scope, including a request whose handler waited for a file-operation
/// stage before it could run.
pub fn background_call<T, F>(
    pool: Arc<Semaphore>,
    dispatch: impl FnOnce() -> F,
) -> Pin<Box<dyn Future<Output = Result<T, ResponseError>> + Send>>
where
    F: Future<Output = Result<T, ResponseError>> + Send + 'static,
{
    let (future, claimed) = with_background_pool(pool.clone(), dispatch);
    if claimed {
        // The executor owns permit acquisition before taking a snapshot.
        return Box::pin(future);
    }
    Box::pin(async move {
        let _permit = pool.acquire_owned().await.ok();
        future.await
    })
}

impl<S> LspService for Priority<S>
where
    S: LspService<Error = ResponseError>,
    S::Future: Send + 'static,
{
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.notify(notification)
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        self.inner.emit(event)
    }
}

