// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::any::Any;
use std::future::{Ready, ready};
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use async_lsp::{ErrorCode, LspService, ResponseError};
use futures::FutureExt as _;
use parking_lot::Mutex;
use salsa::Cancelled;
use serde_json::{Value, json};
use tower::{Layer, Service};
use vlie_lsp_protocol::cancellation::{
    SERVER_CANCELLED, SalsaCancellation, SalsaCancellationLayer, cancellation_error,
    is_cancellation, is_propagated, revision_cancelled, server_cancellable, superseded,
};
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::logging::RECORD_TARGET;
use vlie_lsp_protocol::router::Router;
use vlie_salsa::TestDb;

use crate::log::heard;
use crate::peer::{Echo, Hold, Mark, Peer, any_notification, any_request};

/// How long one wait lasts before its test fails.
const PATIENCE: Duration = Duration::from_secs(30);

fn filter(server_cancel: bool) -> CapabilityFilter {
    let filter = CapabilityFilter::new();
    filter.set_client(
        json!({"textDocument": {"semanticTokens": {"serverCancelSupport": server_cancel}}}),
    );
    filter
}

/// How a handler unwinds.
#[derive(Copy, Clone, Debug)]
enum Unwind {
    PendingWrite,
    Local,
    Propagated,
    Panic,
}

impl Unwind {
    fn now(self) -> ! {
        resume_unwind(match self {
            Self::PendingWrite => Box::new(Cancelled::PendingWrite),
            Self::Local => Box::new(Cancelled::Local),
            Self::Propagated => Box::new(Cancelled::PropagatedPanic),
            Self::Panic => Box::new("exploded"),
        })
    }
}

/// A session whose bare client shows what the layer sends, and the layer over a router whose
/// [`Echo`] unwinds in its dispatch and [`Hold`] in its future.
fn serve(how: Unwind) -> (Peer, SalsaCancellation<Router<()>>) {
    let peer = Peer::start();
    let mut router = Router::new((), peer.client.filter().clone());
    router
        .request::<Echo, _>(move |(), _| -> Ready<Result<Value, ResponseError>> { how.now() })
        .request::<Hold, _>(move |(), _| async move { how.now() })
        .notification::<Mark>(move |(), mark| match mark {
            0 => how.now(),
            1 => ControlFlow::Continue(()),
            _ => ControlFlow::Break(Ok(())),
        });
    let service = SalsaCancellationLayer::new(peer.client.clone()).layer(router);
    (peer, service)
}

/// The type and the text of each message the client was sent, by its method.
fn shown(peer: &mut Peer) -> Vec<(String, i64, String)> {
    peer.received()
        .iter()
        .map(|message| {
            (
                message["method"].as_str().unwrap().to_owned(),
                message["params"]["type"].as_i64().unwrap(),
                message["params"]["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// REQ-9816: a diagnostic pull can always be cancelled by the server, a semantic tokens request
/// only for a client that declares `serverCancelSupport`, and no other request ever.
#[test]
fn the_server_cancels_only_what_the_protocol_lets_it() {
    for (method, without, with) in [
        ("textDocument/diagnostic", true, true),
        ("workspace/diagnostic", true, true),
        ("textDocument/semanticTokens/full", false, true),
        ("textDocument/semanticTokens/full/delta", false, true),
        ("textDocument/semanticTokens/range", false, true),
        ("textDocument/semanticTokens", false, false),
        ("workspace/diagnostic/refresh", false, false),
        ("textDocument/hover", false, false),
        ("workspace/symbol", false, false),
    ] {
        for (support, cancellable) in [(false, without), (true, with)] {
            let filter = filter(support);
            assert_eq!(server_cancellable(method, &filter), cancellable, "{method}");
            let error = cancellation_error(method, &filter);
            let (code, data) = if cancellable {
                // A client reads `data.retriggerRequest`, and Neovim fails on a `null`.
                (SERVER_CANCELLED, Some(json!({"retriggerRequest": true})))
            } else {
                (ErrorCode::CONTENT_MODIFIED, None)
            };
            assert_eq!(error.code, code, "{method}, support: {support}");
            assert_eq!(error.data, data, "{method}, support: {support}");
        }
    }
    // LSP 3.18 gives the code this number.
    assert_eq!(SERVER_CANCELLED.0, -32802);
    // Before `initialize` nothing is declared.
    let silent = CapabilityFilter::new();
    assert!(!server_cancellable(
        "textDocument/semanticTokens/full",
        &silent
    ));
}

/// REQ-1355: a request that a newer one superseded ends as if its client had cancelled it.
#[test]
fn a_superseded_request_ends_as_a_cancelled_one() {
    assert_eq!(superseded().code, ErrorCode::REQUEST_CANCELLED);
    assert_eq!(superseded().data, None);
}

/// REQ-8309: a panic that another thread propagated is no cancellation, because a retry on the same
/// revision meets it again.
#[test]
fn a_propagated_panic_is_not_a_cancellation() {
    let payloads: [(Box<dyn Any + Send>, bool, bool); 5] = [
        (Box::new(Cancelled::PendingWrite), true, false),
        (Box::new(Cancelled::Local), true, false),
        (Box::new(Cancelled::PropagatedPanic), false, true),
        (Box::new("pending write"), false, false),
        (Box::new(String::new()), false, false),
    ];
    for (at, (payload, cancellation, propagated)) in payloads.iter().enumerate() {
        assert_eq!(is_cancellation(&**payload), *cancellation, "payload {at}");
        assert_eq!(is_propagated(&**payload), *propagated, "payload {at}");
    }
}

/// REQ-9817: a cancellation that unwinds a handler becomes the error of its request, whether it
/// strikes before the handler has a future or while that runs, and the user hears nothing of it.
#[test]
fn a_cancelled_handler_answers_with_an_error() {
    for how in [Unwind::PendingWrite, Unwind::Local] {
        for method in ["test/echo", "test/hold"] {
            let (mut peer, mut service) = serve(how);
            let answer = service.call(any_request(1, method, Value::Null));
            let error = answer.now_or_never().unwrap().unwrap_err();
            assert_eq!(error.code, ErrorCode::CONTENT_MODIFIED, "{how:?} {method}");
            assert!(shown(&mut peer).is_empty(), "{how:?} {method}");
        }
    }
}

/// REQ-9816: the error follows the method that was asked and what the client declared.
#[test]
fn a_cancelled_handler_answers_by_its_method() {
    for support in [false, true] {
        let peer = Peer::start();
        peer.client.filter().set_client(
            json!({"textDocument": {"semanticTokens": {"serverCancelSupport": support}}}),
        );
        let mut router = Router::new((), peer.client.filter().clone());
        router.request::<gen_lsp_types::SemanticTokensRequest, _>(|(), _| async {
            Unwind::PendingWrite.now()
        });
        let mut service = SalsaCancellationLayer::new(peer.client).layer(router);
        let params = json!({"textDocument": {"uri": "file:///A.java"}});
        let answer = service.call(any_request(1, "textDocument/semanticTokens/full", params));
        let error = answer.now_or_never().unwrap().unwrap_err();
        let expected = if support {
            SERVER_CANCELLED
        } else {
            ErrorCode::CONTENT_MODIFIED
        };
        assert_eq!(error.code, expected, "support: {support}");
    }
}

/// REQ-9822, REQ-8309: a panic of a request handler is logged as an error that names the method and
/// the cause, and goes on to the layer that answers it. A propagated panic is one too.
#[test]
fn a_panicking_request_handler_is_logged_and_passed_on() {
    for (how, cause) in [(Unwind::Panic, "exploded"), (Unwind::Propagated, "")] {
        for method in ["test/echo", "test/hold"] {
            let (mut peer, mut service) = serve(how);
            let mut payload = None;
            let events = heard(|| {
                payload = catch_unwind(AssertUnwindSafe(|| {
                    service
                        .call(any_request(1, method, Value::Null))
                        .now_or_never()
                }))
                .err();
            });
            let payload = payload.unwrap_or_else(|| panic!("{how:?} {method} was swallowed"));
            assert_eq!(is_propagated(&*payload), cause.is_empty(), "{method}");
            let shown = shown(&mut peer);
            assert_eq!(shown.len(), 1, "{shown:?}");
            let (sent, kind, text) = &shown[0];
            assert_eq!((sent.as_str(), *kind), ("window/logMessage", 1), "{text}");
            assert!(text.contains(method) && text.contains(cause), "{text}");
            // The record for the daemon's log names the method, and never quotes the panic.
            let record = events
                .iter()
                .find(|event| event.target == RECORD_TARGET)
                .expect("a record");
            assert!(record.fields.contains(&format!("request={method}")));
            assert!(!format!("{record:?}").contains("exploded"));
        }
    }
}

/// A handler that doesn't unwind is none of the layer's business.
#[test]
fn a_finished_request_passes_unchanged() {
    let mut peer = Peer::start();
    let mut router = Router::new((), peer.client.filter().clone());
    router.request::<Echo, _>(|(), params| {
        ready(if params.is_null() {
            Err(ResponseError::new(ErrorCode::REQUEST_FAILED, "no"))
        } else {
            Ok(params)
        })
    });
    let mut service = SalsaCancellationLayer::new(peer.client.clone()).layer(router);
    let mut answer = |params: Value| {
        let answer = service.call(any_request(1, "test/echo", params));
        answer.now_or_never().unwrap().map_err(|error| error.code)
    };
    assert_eq!(answer(json!([1])), Ok(json!([1])));
    assert_eq!(answer(Value::Null), Err(ErrorCode::REQUEST_FAILED));
    assert!(peer.received().is_empty());
}

/// REQ-9942: a panic in a notification handler leaves the session running. The user is told at once
/// and in the log, and the next notification is handled.
#[test]
fn a_panicking_notification_handler_is_reported_and_survived() {
    for how in [Unwind::Panic, Unwind::Propagated] {
        let (mut peer, mut service) = serve(how);
        let events = heard(|| {
            assert!(
                service
                    .notify(any_notification("test/mark", 0))
                    .is_continue()
            );
        });
        let shown = shown(&mut peer);
        let methods: Vec<_> = shown
            .iter()
            .map(|(method, kind, _)| (&**method, *kind))
            .collect();
        assert_eq!(
            methods,
            [("window/logMessage", 1), ("window/showMessage", 1)],
            "{how:?}"
        );
        for (_, _, text) in &shown {
            assert!(text.contains("test/mark"), "{how:?}: {text}");
        }
        assert!(
            events.iter().any(|event| event.target == RECORD_TARGET
                && event.fields.contains(&"request=test/mark".to_owned())),
            "{how:?}: {events:?}"
        );
        assert!(
            service
                .notify(any_notification("test/mark", 1))
                .is_continue()
        );
        let flow = service.notify(any_notification("test/mark", 2));
        assert!(matches!(flow, ControlFlow::Break(Ok(()))), "{how:?}");
    }
}

/// REQ-9942: a cancellation in a notification handler is not reported, because the next request
/// computes the answer again.
#[test]
fn a_cancelled_notification_handler_is_not_reported() {
    for how in [Unwind::PendingWrite, Unwind::Local] {
        let (mut peer, mut service) = serve(how);
        let events = heard(|| {
            assert!(
                service
                    .notify(any_notification("test/mark", 0))
                    .is_continue()
            );
        });
        assert!(shown(&mut peer).is_empty(), "{how:?}");
        assert!(events.is_empty(), "{how:?}: {events:?}");
    }
}

/// REQ-9942: a panic in the handler of the server's own event is reported with the event's name,
/// and the session goes on.
#[test]
fn a_panicking_event_handler_is_reported_and_survived() {
    struct Indexed(Option<Unwind>);
    let handled = Arc::new(Mutex::new(0));
    let count = handled.clone();
    let mut peer = Peer::serve(|client| {
        let mut router = Router::new((), client.filter().clone());
        router.event::<Indexed>(move |(), Indexed(how)| {
            if let Some(how) = how {
                how.now();
            }
            *count.lock() += 1;
            ControlFlow::Continue(())
        });
        SalsaCancellationLayer::new(client).layer(router)
    });
    for (how, reports) in [
        (Unwind::PendingWrite, 0),
        (Unwind::Panic, 2),
        (Unwind::Propagated, 2),
    ] {
        peer.client.emit(Indexed(Some(how))).unwrap();
        let shown = shown(&mut peer);
        assert_eq!(shown.len(), reports, "{how:?}: {shown:?}");
        assert!(
            shown.iter().all(|(_, _, text)| text.contains("Indexed")),
            "{how:?}: {shown:?}"
        );
    }
    peer.client.emit(Indexed(None)).unwrap();
    peer.settle();
    assert_eq!(*handled.lock(), 1);
    assert!(peer.ended.is_none());
}

/// A write that waits for the revision tells a propagated panic it caused from one that every run
/// on the revision meets again.
#[test]
fn a_waiting_write_cancels_its_revision() {
    let (mut db, file) = TestDb::single_java("class A {}");
    let snapshot = db.db().clone();
    assert!(!revision_cancelled(&snapshot));
    let (started, writing) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            started.send(()).unwrap();
            // Waits until the snapshot is gone.
            db.set_file_text(file, "class B {}");
        });
        writing.recv_timeout(PATIENCE).unwrap();
        let started = Instant::now();
        while !revision_cancelled(&snapshot) {
            assert!(started.elapsed() < PATIENCE, "the write never waited");
            std::thread::yield_now();
        }
        drop(snapshot);
    });
}

/// A source whose text changed on disk while the revision read it makes the revision stale, without
/// a write that waits.
#[test]
fn a_stale_read_cancels_its_revision() {
    use vlie_salsa::Db as _;
    let (mut db, file) = TestDb::single_java("class A {}");
    db.db().mark_stale_load();
    assert!(revision_cancelled(db.db()));
    db.set_file_text(file, "class B {}");
    assert!(!revision_cancelled(db.db()), "the next revision is fresh");
}
