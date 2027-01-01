// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incoming request cancellation and non-blocking concurrency (`REQ-1299`,
//! `REQ-1300`, `SPC-0260`).
//!
//! Vlie owns this layer rather than using `async-lsp`'s `ConcurrencyLayer`
//! because `async-lsp`'s `MainLoop::run` does not poll in-flight request
//! futures while awaiting `Service::poll_ready`: returning `Poll::Pending`
//! from `poll_ready` deadlocks the main loop once concurrent requests exceed
//! `max_concurrency`. Here `poll_ready` always forwards to the inner service
//! while `PriorityLayer`, `SnapshotGuard`, and per-document completion
//! superseding bound analysis work without blocking the main loop.

use std::cell::RefCell;
use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{
    AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, RequestId, ResponseError,
};
use futures::future::{AbortHandle, Abortable};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use tower::{Layer, Service};

use crate::bridge::Client;

/// Builds [`Concurrency`] layers for tracking in-flight requests.
#[derive(Clone)]
pub struct ConcurrencyLayer {
    ongoing: Ongoing,
}

impl ConcurrencyLayer {
    /// A layer that tracks the requests of `client`, whose transport cancels
    /// them.
    pub fn new(client: &Client) -> Self {
        Self {
            ongoing: client.ongoing().clone(),
        }
    }

    /// Builds a layer backed by an explicit [`Ongoing`] table.
    pub fn from_ongoing(ongoing: Ongoing) -> Self {
        Self { ongoing }
    }
}

thread_local! {
    static REQUEST: RefCell<Option<AbortHandle>> = const { RefCell::new(None) };
}

/// The originating request's cancellation, visible during handler dispatch.
pub fn request_cancellation() -> Option<AbortHandle> {
    REQUEST.with_borrow(Clone::clone)
}

/// Restores the previous request dispatch scope.
pub struct RequestScope(Option<AbortHandle>);

impl Drop for RequestScope {
    fn drop(&mut self) {
        REQUEST.set(self.0.take());
    }
}

/// Bind a request's cancellation during synchronous or deferred dispatch.
pub fn enter_request(handle: Option<AbortHandle>) -> RequestScope {
    RequestScope(REQUEST.replace(handle))
}

/// Whether a client can cancel a request for `method`. The lifecycle depends on
/// how these two end.
pub fn is_cancellable(method: &str) -> bool {
    !matches!(method, "initialize" | "shutdown")
}

impl<S> Layer<S> for ConcurrencyLayer {
    type Service = Concurrency<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Concurrency {
            inner,
            ongoing: self.ongoing.clone(),
        }
    }
}

/// Middleware that tracks in-flight requests by id, so that the transport can
/// count and abort them, without stalling `MainLoop` in `poll_ready`.
pub struct Concurrency<S> {
    inner: S,
    ongoing: Ongoing,
}

/// Abort handles for requests that are still in flight. A request future
/// owns its registration, so finishing or dropping it removes the handle.
#[derive(Clone, Default)]
pub struct Ongoing(Arc<Mutex<FxHashMap<RequestId, Option<AbortHandle>>>>);

impl Ongoing {
    /// How many requests are in flight.
    pub(crate) fn len(&self) -> usize {
        self.0.lock().len()
    }

    /// Whether a client already has a request in flight with this ID.
    fn contains(&self, id: &RequestId) -> bool {
        self.0.lock().contains_key(id)
    }

    /// Register a request with an unused ID until the returned guard drops.
    fn track(&self, id: RequestId, handle: Option<AbortHandle>) -> Registered {
        self.0.lock().insert(id.clone(), handle);
        Registered {
            ongoing: self.clone(),
            id,
        }
    }

    /// Abort a request if it is in flight, and return whether it is. Keep it
    /// registered until its future drops, so another request cannot replace
    /// its ID prematurely.
    pub fn cancel(&self, id: &RequestId) -> bool {
        let Some(handle) = self.0.lock().get(id).cloned() else {
            return false;
        };
        if let Some(handle) = handle {
            handle.abort();
        }
        true
    }
}

/// Removes exactly this request's entry when the request future completes
/// or drops, including on unwind.
struct Registered {
    ongoing: Ongoing,
    id: RequestId,
}

impl Drop for Registered {
    fn drop(&mut self) {
        let mut handles = self.ongoing.0.lock();
        handles.remove(&self.id);
        // Retain a small allocation for ordinary sequential requests.
        // Reclaim the capacity of a burst with geometrically spaced
        // shrinks so the total work stays linear.
        if handles.capacity() > 64 && handles.len().saturating_mul(4) < handles.capacity() {
            handles.shrink_to_fit();
        }
    }
}

impl<S> Service<AnyRequest> for Concurrency<S>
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
        let id = request.id.clone();
        if self.ongoing.contains(&id) {
            return Box::pin(async {
                Err(ResponseError::new(
                    ErrorCode::INVALID_REQUEST,
                    "request ID is already in flight; use a unique ID",
                ))
            });
        }
        // Dispatch before registering so a synchronous panic leaves no orphan
        // handle behind.
        let (handle, registration) = AbortHandle::new_pair();
        let cancellable = is_cancellable(&request.method);
        let future = {
            let _scope = enter_request(Some(handle.clone()));
            self.inner.call(request)
        };
        let registered = self.ongoing.track(id, cancellable.then_some(handle));
        Box::pin(async move {
            let _registered = registered;
            match Abortable::new(future, registration).await {
                Ok(result) => result,
                Err(_) => Err(ResponseError::new(
                    ErrorCode::REQUEST_CANCELLED,
                    "client cancelled the request",
                )),
            }
        })
    }
}

impl<S> LspService for Concurrency<S>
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use futures::future::AbortHandle;
    use serde_json::json;

    use super::*;

    /// REQ-1300: finished registrations and their allocation do not stay
    /// behind after a burst of concurrent requests ends.
    #[test]
    fn finished_requests_release_their_registrations() {
        let ongoing = Ongoing::default();
        let (handle, _) = AbortHandle::new_pair();
        drop(ongoing.track(async_lsp::RequestId::Number(0), Some(handle)));
        let capacity = ongoing.0.lock().capacity();
        assert!(
            capacity > 0,
            "a completed request discarded its small allocation"
        );
        for id in 1..16 {
            let (handle, _) = AbortHandle::new_pair();
            drop(ongoing.track(async_lsp::RequestId::Number(id), Some(handle)));
            assert_eq!(ongoing.0.lock().capacity(), capacity, "request {id}");
        }
        let mut live = Vec::new();
        for id in 0..1_000 {
            let (handle, registration) = AbortHandle::new_pair();
            live.push((
                ongoing.track(async_lsp::RequestId::Number(id), Some(handle)),
                registration,
            ));
        }
        assert_eq!(ongoing.0.lock().len(), 1_000);
        let (first, registration) = live.pop().unwrap();
        let id = first.id.clone();
        assert!(ongoing.cancel(&id));
        assert!(registration.handle().is_aborted());
        assert!(ongoing.contains(&id));
        drop(first);
        assert!(!ongoing.contains(&id));
        assert!(!ongoing.cancel(&id));
        drop(live);
        let handles = ongoing.0.lock();
        assert!(handles.is_empty());
        assert!(handles.capacity() > 0 && handles.capacity() <= 64);
    }

    /// REQ-1299: a handler of the lifecycle runs for a request, which a client
    /// can't cancel.
    #[tokio::test]
    async fn a_lifecycle_request_is_dispatched_as_one_and_not_cancelled() {
        use gen_lsp_types::ShutdownRequest;
        use tower::{Layer, Service};

        let seen = Arc::new(parking_lot::Mutex::new(false));
        let dispatched = seen.clone();
        let filter = Arc::new(crate::capabilities::CapabilityFilter::new());
        let mut router = crate::router::Router::new((), filter);
        router.request::<ShutdownRequest, _>(move |_, ()| {
            *dispatched.lock() = super::request_cancellation().is_some();
            std::future::pending::<Result<(), async_lsp::ResponseError>>()
        });
        let ongoing = Ongoing::default();
        let mut service = super::ConcurrencyLayer {
            ongoing: ongoing.clone(),
        }
        .layer(router);
        let request = json!({"id": 1, "method": "shutdown", "params": null});
        let mut answer = service.call(serde_json::from_value(request).unwrap());
        assert!(*seen.lock());
        assert!(ongoing.cancel(&async_lsp::RequestId::Number(1)));
        assert!(futures::poll!(&mut answer).is_pending());
        assert!(super::request_cancellation().is_none());
    }
}
