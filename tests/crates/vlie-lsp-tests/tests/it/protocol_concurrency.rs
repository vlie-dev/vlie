// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use serde_json::json;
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
