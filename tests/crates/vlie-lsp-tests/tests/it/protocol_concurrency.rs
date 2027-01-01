// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use std::sync::Arc;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::concurrency::{ConcurrencyLayer, Ongoing, request_cancellation};
use vlie_lsp_protocol::router::Router;

/// REQ-1299: a handler of the lifecycle runs for a request, which a client
/// can't cancel.
#[tokio::test]
async fn a_lifecycle_request_is_dispatched_as_one_and_not_cancelled() {
    use gen_lsp_types::ShutdownRequest;
    use tower::{Layer, Service};

    let seen = Arc::new(parking_lot::Mutex::new(false));
    let dispatched = seen.clone();
    let filter = Arc::new(CapabilityFilter::new());
    let mut router = Router::new((), filter);
    router.request::<ShutdownRequest, _>(move |_, ()| {
        *dispatched.lock() = request_cancellation().is_some();
        std::future::pending::<Result<(), async_lsp::ResponseError>>()
    });
    let ongoing = Ongoing::default();
    let mut service = ConcurrencyLayer::from_ongoing(ongoing.clone()).layer(router);
    let request = json!({"id": 1, "method": "shutdown", "params": null});
    let mut answer = service.call(serde_json::from_value(request).unwrap());
    assert!(*seen.lock());
    assert!(ongoing.cancel(&async_lsp::RequestId::Number(1)));
    assert!(futures::poll!(&mut answer).is_pending());
    assert!(request_cancellation().is_none());
}

/// REQ-1300: finished registrations and their allocation do not stay
/// behind after a burst of concurrent requests ends.
#[test]
fn finished_requests_release_their_registrations() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use tower::{Layer, Service};

    enum Hold {}
    impl Request for Hold {
        type Params = serde_json::Value;
        type Result = ();
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/hold");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let last = Arc::new(parking_lot::Mutex::new(None));
    let captured = last.clone();
    let mut router = Router::new((), Arc::new(CapabilityFilter::new()));
    router.request::<Hold, _>(move |(), _| {
        *captured.lock() = request_cancellation();
        std::future::pending::<Result<(), async_lsp::ResponseError>>()
    });
    let ongoing = Ongoing::default();
    let mut service = ConcurrencyLayer::from_ongoing(ongoing.clone()).layer(router);
    let request = |id| {
        serde_json::from_value(json!({"id": id, "method": "test/hold", "params": null})).unwrap()
    };

    drop(service.call(request(0)));
    let (_, capacity) = ongoing.registration_load();
    assert!(
        capacity > 0,
        "a completed request discarded its small allocation"
    );
    for id in 1..16 {
        drop(service.call(request(id)));
        assert_eq!(ongoing.registration_load().1, capacity, "request {id}");
    }
    let mut live = Vec::new();
    for id in 0..1_000 {
        live.push(service.call(request(id)));
    }
    assert_eq!(ongoing.registration_load().0, 1_000);
    let first = live.pop().unwrap();
    let registration = last
        .lock()
        .clone()
        .expect("the request has a cancellation handle");
    let id = async_lsp::RequestId::Number(999);
    assert!(ongoing.cancel(&id));
    assert!(registration.is_aborted());
    // Cancellation keeps the ID registered until the request future drops.
    assert!(ongoing.cancel(&id));
    drop(first);
    assert!(!ongoing.cancel(&id));
    drop(live);
    let (count, capacity) = ongoing.registration_load();
    assert_eq!(count, 0);
    assert!(capacity > 0 && capacity <= 64);
}
