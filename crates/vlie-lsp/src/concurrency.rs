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

use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::task::{Context, Poll};

use async_lsp::{
    AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, RequestId, ResponseError,
};
use futures::future::{AbortHandle, Abortable};
use rustc_hash::FxHashMap;
use serde::Deserialize;
use tower::{Layer, Service};

/// The fewest tracked request handles at which finished entries are purged.
///
/// After each purge the next one waits until the map has doubled what the
/// purge kept, so however many requests stay in flight, each scan is paid
/// for by as many new requests as it scanned: amortized O(1) a request.
const MIN_PURGE_AT: usize = 64;

/// Parameters of a `$/cancelRequest` notification.
#[derive(Deserialize)]
struct CancelParams {
    id: RequestId,
}

/// Builds [`Concurrency`] layers for tracking in-flight requests and handling
/// `$/cancelRequest`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ConcurrencyLayer;

impl<S> Layer<S> for ConcurrencyLayer {
    type Service = Concurrency<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Concurrency {
            inner,
            ongoing: Ongoing::default(),
        }
    }
}

/// Middleware that tracks in-flight requests by id and aborts them on
/// `$/cancelRequest` without stalling `MainLoop` in `poll_ready`.
pub struct Concurrency<S> {
    inner: S,
    ongoing: Ongoing,
}

/// The abort handles of the requests in flight, by id, with finished ones
/// purged in amortized O(1) a request.
struct Ongoing {
    handles: FxHashMap<RequestId, AbortHandle>,
    /// The map size at which the next purge of finished entries runs.
    purge_at: usize,
}

impl Default for Ongoing {
    fn default() -> Self {
        Self {
            handles: FxHashMap::default(),
            purge_at: MIN_PURGE_AT,
        }
    }
}

impl Ongoing {
    /// Track request `id`'s `handle`, purging finished entries first when
    /// the map reached the purge size.
    fn track(&mut self, id: RequestId, handle: AbortHandle) {
        if self.handles.len() >= self.purge_at {
            self.handles.retain(|_, tracked| !tracked.is_aborted());
            self.purge_at = self.handles.len().saturating_mul(2).max(MIN_PURGE_AT);
        }
        self.handles.insert(id, handle);
    }

    /// Abort request `id`, if it is in flight.
    fn cancel(&mut self, id: &RequestId) {
        if let Some(handle) = self.handles.remove(id) {
            handle.abort();
        }
    }
}

/// Marks a request's [`AbortHandle`] finished when its future completes or is
/// dropped so completed entries are reclaimed during periodic purges.
struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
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
        // Dispatch before registering so a synchronous panic leaves no orphan
        // handle behind.
        let future = self.inner.call(request);
        let (handle, registration) = AbortHandle::new_pair();
        self.ongoing.track(id, handle.clone());
        let abort = AbortOnDrop(handle);
        Box::pin(async move {
            let _abort = abort;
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
        if notification.method == "$/cancelRequest" {
            if let Ok(params) = serde_json::from_value::<CancelParams>(notification.params) {
                self.ongoing.cancel(&params.id);
            }
            return ControlFlow::Continue(());
        }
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

    use super::{MIN_PURGE_AT, Ongoing};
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

    /// REQ-1300: with every tracked request still in flight, each purge
    /// doubles the size the next one waits for, so a burst of `n` requests
    /// scans O(n) entries in all, and a purge drops the finished ones.
    #[test]
    fn purges_wait_for_the_map_to_double_what_they_kept() {
        let mut ongoing = Ongoing::default();
        let mut live = Vec::new();
        let mut purges = 0;
        for id in 0..1_000 {
            let before = ongoing.purge_at;
            let (handle, registration) = AbortHandle::new_pair();
            live.push(registration);
            ongoing.track(async_lsp::RequestId::Number(id), handle);
            if ongoing.purge_at != before {
                purges += 1;
            }
        }
        assert!(purges <= 5, "{purges} purges for 1000 live requests");
        assert_eq!(ongoing.handles.len(), 1_000);

        for handle in ongoing.handles.values() {
            handle.abort();
        }
        let (handle, _registration) = AbortHandle::new_pair();
        ongoing.purge_at = ongoing.handles.len();
        ongoing.track(async_lsp::RequestId::Number(-1), handle);
        assert_eq!(ongoing.handles.len(), 1, "only the new request is left");
        assert_eq!(ongoing.purge_at, MIN_PURGE_AT);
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
