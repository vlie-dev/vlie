// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::{pending, ready};
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use async_lsp::{ErrorCode, LspService, RequestId, ResponseError};
use futures::FutureExt as _;
use futures::future::AbortHandle;
use gen_lsp_types::ShutdownRequest;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tower::{Layer, Service};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::concurrency::{
    Concurrency, ConcurrencyLayer, Ongoing, enter_request, is_cancellable, request_cancellation,
};
use vlie_lsp_protocol::router::Router;

use crate::peer::{Echo, Hold, Mark, any_notification, any_request};

/// The layer over a router with the handlers `register` adds, and the requests it tracks.
fn serve(register: impl FnOnce(&mut Router<()>)) -> (Concurrency<Router<()>>, Ongoing) {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let mut router = Router::new((), client.filter().clone());
    register(&mut router);
    let service = ConcurrencyLayer::new(&client).layer(router);
    (service, client.ongoing().clone())
}

/// A router's [`Hold`] that never ends, and [`Echo`].
fn hold_and_echo(router: &mut Router<()>) {
    router
        .request::<Hold, _>(|(), _| pending())
        .request::<Echo, _>(|(), params| ready(Ok(params)));
}

fn code(result: Option<Result<Value, ResponseError>>) -> Option<ErrorCode> {
    result.map(|result| result.unwrap_err().code)
}

/// The lifecycle depends on how these two end (SPC-0260), and every other request can be cancelled.
#[test]
fn only_the_lifecycle_requests_cannot_be_cancelled() {
    for (method, cancellable) in [
        ("initialize", false),
        ("shutdown", false),
        ("initialized", true),
        ("textDocument/hover", true),
        ("", true),
    ] {
        assert_eq!(is_cancellable(method), cancellable, "{method:?}");
    }
}

/// REQ-1299: a handler of the lifecycle runs for a request, which a client
/// can't cancel.
#[test]
fn a_lifecycle_request_is_dispatched_as_one_and_not_cancelled() {
    let seen = Arc::new(Mutex::new(false));
    let dispatched = seen.clone();
    let (mut service, ongoing) = serve(|router| {
        router.request::<ShutdownRequest, _>(move |(), ()| {
            *dispatched.lock() = request_cancellation().is_some();
            pending::<Result<(), ResponseError>>()
        });
    });
    let mut answer = service.call(any_request(1, "shutdown", Value::Null));
    assert!(*seen.lock());
    assert!(ongoing.cancel(&RequestId::Number(1)));
    assert!((&mut answer).now_or_never().is_none());
    assert!(request_cancellation().is_none());
}

/// REQ-1299: a cancelled request answers `RequestCancelled` and its work is dropped, while the
/// requests beside it go on.
#[test]
fn cancelling_a_request_drops_its_work_alone() {
    let work = Arc::new(());
    let held = work.clone();
    let (mut service, ongoing) = serve(|router| {
        router.request::<Hold, _>(move |(), _| {
            let held = held.clone();
            async move {
                let _held = held;
                pending().await
            }
        });
    });
    let mut first = service.call(any_request(1, "test/hold", Value::Null));
    let mut second = service.call(any_request("1", "test/hold", Value::Null));
    assert!((&mut first).now_or_never().is_none());
    assert!((&mut second).now_or_never().is_none());
    // The handler holds one, and so does each request.
    assert_eq!(Arc::strong_count(&work), 4);
    assert!(ongoing.cancel(&RequestId::Number(1)));
    assert_eq!(
        code(first.now_or_never()),
        Some(ErrorCode::REQUEST_CANCELLED)
    );
    assert_eq!(Arc::strong_count(&work), 3);
    assert!((&mut second).now_or_never().is_none());
}

/// A request that has finished, or was never there, can't be cancelled, and its ID is free again.
#[test]
fn a_finished_request_leaves_its_id_free() {
    let (mut service, ongoing) = serve(hold_and_echo);
    assert!(!ongoing.cancel(&RequestId::Number(1)));
    for round in [1, 2] {
        let answer = service.call(any_request(1, "test/echo", round));
        let answer = answer.now_or_never().expect("the handler is ready");
        assert_eq!(answer.unwrap(), round);
        assert!(!ongoing.cancel(&RequestId::Number(1)), "round {round}");
    }
    // A request without a handler ends with an error, which frees its ID the same way.
    let missing = service.call(any_request(1, "test/missing", Value::Null));
    assert_eq!(
        code(missing.now_or_never()),
        Some(ErrorCode::METHOD_NOT_FOUND)
    );
    assert!(!ongoing.cancel(&RequestId::Number(1)));
}

/// A cancelled request stays in flight until its future drops, so no other request takes its ID
/// while the first still has an answer to give.
#[test]
fn a_cancelled_request_keeps_its_id_until_it_is_answered() {
    let (mut service, ongoing) = serve(hold_and_echo);
    let id = RequestId::Number(1);
    let first = service.call(any_request(1, "test/hold", Value::Null));
    assert!(ongoing.cancel(&id));
    assert!(ongoing.cancel(&id));
    let early = service.call(any_request(1, "test/echo", Value::Null));
    assert_eq!(code(early.now_or_never()), Some(ErrorCode::INVALID_REQUEST));
    drop(first);
    assert!(!ongoing.cancel(&id));
    let late = service.call(any_request(1, "test/echo", "late"));
    assert_eq!(late.now_or_never().unwrap().unwrap(), "late");
}

/// An ID that is in flight is refused before its handler runs, and the first request with it can
/// still be cancelled.
#[test]
fn a_repeated_id_is_refused_without_dispatch() {
    let dispatched = Arc::new(Mutex::new(Vec::new()));
    let seen = dispatched.clone();
    let (mut service, ongoing) = serve(|router| {
        hold_and_echo(router);
        router.request::<Echo, _>(move |(), params| {
            seen.lock().push(params);
            ready(Ok(Value::Null))
        });
    });
    let first = service.call(any_request("a", "test/hold", Value::Null));
    let repeated = service.call(any_request("a", "test/echo", "repeated"));
    assert_eq!(
        code(repeated.now_or_never()),
        Some(ErrorCode::INVALID_REQUEST)
    );
    assert!(dispatched.lock().is_empty());
    assert!(ongoing.cancel(&RequestId::String("a".to_owned())));
    assert_eq!(
        code(first.now_or_never()),
        Some(ErrorCode::REQUEST_CANCELLED)
    );
}

/// A handler that panics before its future exists leaves no request behind: the ID is free, and no
/// other dispatch sees its cancellation.
#[test]
fn a_panicking_dispatch_leaves_nothing_behind() {
    let (mut service, ongoing) = serve(|router| {
        hold_and_echo(router);
        router.request::<Hold, _>(|(), _| -> std::future::Ready<Result<(), ResponseError>> {
            std::panic::resume_unwind(Box::new("dispatch"))
        });
    });
    let request = any_request(1, "test/hold", Value::Null);
    assert!(catch_unwind(AssertUnwindSafe(|| drop(service.call(request)))).is_err());
    assert!(!ongoing.cancel(&RequestId::Number(1)));
    assert!(request_cancellation().is_none());
    let next = service.call(any_request(1, "test/echo", "next"));
    assert_eq!(next.now_or_never().unwrap().unwrap(), "next");
}

/// The handle a handler is given is that of its own request, so work it hands on ends with the
/// request.
#[test]
fn a_handler_gets_the_cancellation_of_its_own_request() {
    let handles = Arc::new(Mutex::new(Vec::<AbortHandle>::new()));
    let given = handles.clone();
    let (mut service, ongoing) = serve(|router| {
        router.request::<Hold, _>(move |(), _| {
            given.lock().push(request_cancellation().unwrap());
            pending()
        });
    });
    let _first = service.call(any_request(1, "test/hold", Value::Null));
    let _second = service.call(any_request(2, "test/hold", Value::Null));
    assert!(ongoing.cancel(&RequestId::Number(2)));
    let aborted: Vec<_> = handles.lock().iter().map(AbortHandle::is_aborted).collect();
    assert_eq!(aborted, [false, true]);
}

/// A deferred dispatch enters the request it belongs to, and leaves the one around it as it was.
#[test]
fn an_entered_request_is_restored_when_its_scope_ends() {
    let (outer, _) = AbortHandle::new_pair();
    let (inner, _) = AbortHandle::new_pair();
    let aborted = || request_cancellation().map(|handle| handle.is_aborted());
    inner.abort();
    assert_eq!(aborted(), None);
    {
        let _outer = enter_request(Some(outer));
        assert_eq!(aborted(), Some(false));
        {
            let _inner = enter_request(Some(inner));
            assert_eq!(aborted(), Some(true));
        }
        {
            let _none = enter_request(None);
            assert_eq!(aborted(), None);
        }
        assert_eq!(aborted(), Some(false));
    }
    assert_eq!(aborted(), None);
}

/// A notification passes the layer, and is no request: nothing tracks it, and its handler sees no
/// cancellation.
#[test]
fn a_notification_passes_without_being_tracked() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handled = seen.clone();
    let (mut service, _) = serve(|router| {
        router.notification::<Mark>(move |(), mark| {
            handled
                .lock()
                .push((mark, request_cancellation().is_some()));
            ControlFlow::Break(Ok(()))
        });
    });
    let flow = service.notify(any_notification("test/mark", 4));
    assert!(matches!(flow, ControlFlow::Break(Ok(()))));
    assert_eq!(*seen.lock(), [(4, false)]);
}

/// An event passes the layer to its handler.
#[test]
fn an_event_passes_to_its_handler() {
    struct Event(i32);
    let mut peer = crate::peer::Peer::route(|client, router| {
        let client = client.clone();
        router.event::<Event>(move |(), Event(value)| {
            client.link().notify("test/seen", &json!([value])).unwrap();
            ControlFlow::Continue(())
        });
    });
    peer.client.emit(Event(5)).unwrap();
    assert_eq!(peer.one()["params"], json!([5]));
}
