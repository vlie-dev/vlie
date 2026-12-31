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
}

thread_local! {
    static REQUEST: RefCell<Option<AbortHandle>> = const { RefCell::new(None) };
}

/// The originating request's cancellation, visible during handler dispatch.
pub(crate) fn request_cancellation() -> Option<AbortHandle> {
    REQUEST.with_borrow(Clone::clone)
}

/// Restores the previous request dispatch scope.
pub(crate) struct RequestScope(Option<AbortHandle>);

impl Drop for RequestScope {
    fn drop(&mut self) {
        REQUEST.set(self.0.take());
    }
}

/// Bind a request's cancellation during synchronous or deferred dispatch.
pub(crate) fn enter_request(handle: Option<AbortHandle>) -> RequestScope {
    RequestScope(REQUEST.replace(handle))
}

/// Whether a client can cancel a request for `method`. The lifecycle depends on
/// how these two end.
pub(crate) fn is_cancellable(method: &str) -> bool {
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
pub(crate) struct Ongoing(Arc<Mutex<FxHashMap<RequestId, Option<AbortHandle>>>>);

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
    pub(crate) fn cancel(&self, id: &RequestId) -> bool {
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
    use std::time::Duration;

    use futures::future::AbortHandle;
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};
    use tokio::sync::Notify;

    use super::Ongoing;
    use crate::guard::tests::Wire;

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
}
