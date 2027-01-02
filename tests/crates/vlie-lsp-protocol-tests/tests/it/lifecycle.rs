// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::ready;
use std::ops::ControlFlow;
use std::sync::Arc;

use async_lsp::{ErrorCode, LspService, ResponseError};
use futures::FutureExt as _;
use gen_lsp_types::{InitializeRequest, InitializedNotification, ShutdownRequest};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tower::{Layer, Service};
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::lifecycle::{ExitStatus, Lifecycle, LifecycleLayer};
use vlie_lsp_protocol::router::Router;

use crate::peer::{Echo, Mark, any_notification, any_request};

/// The layer over a router that records what reaches it.
struct Server {
    service: Lifecycle<Router<()>>,
    exit: ExitStatus,
    reached: Arc<Mutex<Vec<String>>>,
}

/// Where a session is, as the client knows it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum At {
    Start,
    /// `initialize` was answered with an error.
    Failed,
    /// `initialize` was answered, `initialized` not sent.
    Answered,
    Running,
    ShutDown,
}

fn initialize_params() -> Value {
    json!({"processId": null, "rootUri": null, "capabilities": {}})
}

impl Server {
    fn new(fails: bool) -> Self {
        let reached = Arc::new(Mutex::new(Vec::new()));
        let record = |name: &'static str| {
            let reached = reached.clone();
            move || reached.lock().push(name.to_owned())
        };
        let (initialize, shutdown) = (record("initialize"), record("shutdown"));
        let (initialized, echo, mark) = (record("initialized"), record("echo"), record("mark"));
        let mut router = Router::new((), Arc::new(CapabilityFilter::new()));
        router
            .request::<InitializeRequest, _>(move |(), _| {
                initialize();
                ready(if fails {
                    Err(ResponseError::new_with_data(
                        ErrorCode::REQUEST_FAILED,
                        "no",
                        json!("own data"),
                    ))
                } else {
                    Ok(Default::default())
                })
            })
            .request::<ShutdownRequest, _>(move |(), ()| {
                shutdown();
                ready(Ok(()))
            })
            .request::<Echo, _>(move |(), params| {
                echo();
                ready(Ok(params))
            })
            .notification::<InitializedNotification>(move |(), _| {
                initialized();
                ControlFlow::Continue(())
            })
            .notification::<Mark>(move |(), _| {
                mark();
                ControlFlow::Continue(())
            });
        let exit = ExitStatus::default();
        Self {
            service: LifecycleLayer::new(exit.clone()).layer(router),
            exit,
            reached,
        }
    }

    /// A server in phase `at`, with what reached the router so far forgotten.
    fn at(at: At) -> Self {
        let mut server = Self::new(at == At::Failed);
        if at != At::Start {
            let answer = server.call("initialize", initialize_params());
            assert_eq!(answer.is_err(), at == At::Failed);
        }
        if matches!(at, At::Running | At::ShutDown) {
            assert!(server.notify("initialized", json!({})).is_continue());
        }
        if at == At::ShutDown {
            server.call("shutdown", Value::Null).unwrap();
        }
        server.reached.lock().clear();
        server
    }

    fn call(&mut self, method: &str, params: impl Into<Value>) -> Result<Value, ResponseError> {
        self.service
            .call(any_request(1, method, params))
            .now_or_never()
            .expect("the handlers are ready")
    }

    fn notify(
        &mut self,
        method: &str,
        params: impl Into<Value>,
    ) -> ControlFlow<async_lsp::Result<()>> {
        self.service.notify(any_notification(method, params))
    }

    fn reached(&self) -> Vec<String> {
        std::mem::take(&mut *self.reached.lock())
    }
}

/// REQ-1296: in each phase, which requests reach their handler and what the others are answered.
#[test]
fn each_phase_admits_its_requests_alone() {
    let (early, invalid) = (
        Err(ErrorCode::SERVER_NOT_INITIALIZED),
        Err(ErrorCode::INVALID_REQUEST),
    );
    for (at, initialize, shutdown, other) in [
        (At::Start, Ok(()), early, early),
        (At::Failed, invalid, early, early),
        (At::Answered, invalid, Ok(()), invalid),
        (At::Running, invalid, Ok(()), Ok(())),
        (At::ShutDown, invalid, invalid, invalid),
    ] {
        for (method, name, params, expected) in [
            ("initialize", "initialize", initialize_params(), initialize),
            ("shutdown", "shutdown", Value::Null, shutdown),
            ("test/echo", "echo", json!(1), other),
        ] {
            let mut server = Server::at(at);
            let answer = server.call(method, params).map(drop);
            assert_eq!(
                answer.map_err(|error| error.code),
                expected,
                "{at:?} {method}"
            );
            let reached: &[&str] = if expected.is_ok() { &[name] } else { &[] };
            assert_eq!(server.reached(), reached, "{at:?} {method}");
        }
    }
}

/// LSP 3.18, "initialize": notifications before the handshake ends are dropped, and the session
/// goes on. After `shutdown` only `exit` means anything.
#[test]
fn each_phase_admits_its_notifications_alone() {
    for (at, initialized, mark) in [
        (At::Start, false, false),
        (At::Failed, false, false),
        (At::Answered, true, false),
        (At::Running, false, true),
        (At::ShutDown, false, false),
    ] {
        for (method, params, name, passes) in [
            ("initialized", json!({}), "initialized", initialized),
            ("test/mark", json!(1), "mark", mark),
        ] {
            let mut server = Server::at(at);
            assert!(
                server.notify(method, params).is_continue(),
                "{at:?} {method}"
            );
            let reached: &[&str] = if passes { &[name] } else { &[] };
            assert_eq!(server.reached(), reached, "{at:?} {method}");
        }
    }
}

/// LSP 3.18, "exit": the process exits with 0 only after `shutdown`, and `exit` ends the session in
/// every phase.
#[test]
fn exit_ends_every_phase_and_reports_whether_shutdown_came_first() {
    for (at, status) in [
        (At::Start, 1),
        (At::Failed, 1),
        (At::Answered, 1),
        (At::Running, 1),
        (At::ShutDown, 0),
    ] {
        let mut server = Server::at(at);
        let malformed = server.notify("exit", json!({"code": 0}));
        assert!(malformed.is_continue(), "{at:?}");
        let flow = server.notify("exit", Value::Null);
        assert!(matches!(flow, ControlFlow::Break(Ok(()))), "{at:?}");
        assert_eq!(server.exit.code(), status, "{at:?}");
        assert!(server.reached().is_empty(), "{at:?}");
    }
}

/// A request or a notification of the lifecycle with parameters of another shape changes nothing,
/// so the client can still send the right one.
#[test]
fn malformed_lifecycle_messages_leave_the_phase_unchanged() {
    for malformed in [
        Value::Null,
        json!([]),
        json!({}),
        json!({"capabilities": 1}),
        json!({"processId": -1, "capabilities": {}}),
        json!({"processId": 0, "capabilities": {}}),
        json!({"processId": 2_147_483_648_u32, "capabilities": {}}),
    ] {
        let mut server = Server::at(At::Start);
        let error = server.call("initialize", malformed.clone()).unwrap_err();
        assert_eq!(error.code, ErrorCode::INVALID_PARAMS, "{malformed}");
        // Only a failed initialization tells whether it can be tried again.
        assert_eq!(error.data, None, "{malformed}");
        let early = server.call("shutdown", Value::Null).unwrap_err();
        assert_eq!(early.code, ErrorCode::SERVER_NOT_INITIALIZED, "{malformed}");
        assert!(server.reached().is_empty(), "{malformed}");
        server.call("initialize", initialize_params()).unwrap();
    }

    let mut server = Server::at(At::Answered);
    for malformed in [Value::Null, json!([]), json!(1)] {
        assert!(server.notify("initialized", malformed).is_continue());
    }
    assert!(server.reached().is_empty());
    assert!(server.notify("initialized", json!({})).is_continue());
    assert_eq!(server.reached(), ["initialized"]);

    for malformed in [json!({}), json!([]), json!(0)] {
        let error = server.call("shutdown", malformed.clone()).unwrap_err();
        assert_eq!(error.code, ErrorCode::INVALID_PARAMS, "{malformed}");
        assert_eq!(server.exit.code(), 1, "{malformed}");
    }
    server.call("test/echo", 1).unwrap();
    server.call("shutdown", Value::Null).unwrap();
    assert_eq!(server.exit.code(), 0);
}

/// The process ID of a real client is positive, and `null` stands for a client that has none.
#[test]
fn a_client_may_name_its_process_or_none() {
    for process in [json!(1), json!(i32::MAX), Value::Null] {
        let mut server = Server::at(At::Start);
        let params = json!({"processId": process, "capabilities": {}});
        assert!(server.call("initialize", params).is_ok(), "{process}");
    }
    let mut server = Server::at(At::Start);
    let params = json!({"capabilities": {}});
    assert!(server.call("initialize", params).is_ok(), "none is named");
}

/// REQ-1296, REQ-9810: an integer past the range of a `uinteger` is refused before the
/// handshake begins, so the client can still initialize the session.
#[test]
fn an_initialize_request_past_the_range_of_a_uinteger_can_be_repeated() {
    const LAST: u32 = i32::MAX.unsigned_abs();
    let params = |limit: u32| {
        json!({
            "processId": null, "rootUri": null,
            "capabilities": {"textDocument": {"foldingRange": {"rangeLimit": limit}}}
        })
    };
    let mut server = Server::at(At::Start);
    for limit in [LAST + 1, u32::MAX] {
        let error = server.call("initialize", params(limit)).unwrap_err();
        assert_eq!(error.code, ErrorCode::INVALID_PARAMS, "{error}");
        assert_eq!(error.data, None);
    }
    server.call("initialize", params(LAST)).unwrap();
}

/// REQ-1296: until the handshake is answered nothing else is admitted, not even `shutdown` or a
/// second `initialize`.
#[test]
fn a_running_initialization_admits_nothing() {
    let (answer, answered) = tokio::sync::oneshot::channel::<()>();
    let answered = Mutex::new(Some(answered));
    let mut router = Router::new((), Arc::new(CapabilityFilter::new()));
    router
        .request::<InitializeRequest, _>(move |(), _| {
            let answered = answered.lock().take().expect("it is asked once");
            async move {
                answered.await.unwrap();
                Ok(Default::default())
            }
        })
        .request::<ShutdownRequest, _>(|(), ()| ready(Ok(())));
    let exit = ExitStatus::default();
    let mut service = LifecycleLayer::new(exit.clone()).layer(router);
    let mut first = service.call(any_request(1, "initialize", initialize_params()));
    assert!((&mut first).now_or_never().is_none());
    for (method, params, code) in [
        (
            "initialize",
            initialize_params(),
            ErrorCode::INVALID_REQUEST,
        ),
        ("shutdown", Value::Null, ErrorCode::SERVER_NOT_INITIALIZED),
        ("test/echo", json!(1), ErrorCode::SERVER_NOT_INITIALIZED),
    ] {
        let refused = service.call(any_request(2, method, params));
        let error = refused.now_or_never().unwrap().unwrap_err();
        assert_eq!(error.code, code, "{method}");
    }
    answer.send(()).unwrap();
    assert!(first.now_or_never().unwrap().is_ok());
    let shutdown = service.call(any_request(3, "shutdown", Value::Null));
    assert!(shutdown.now_or_never().unwrap().is_ok());
    assert_eq!(exit.code(), 0);
}

/// LSP 3.18, `InitializeError`: a failed initialization tells the client whether to try again. This
/// connection can't, so it says no, in place of whatever data the handler gave.
#[test]
fn a_failed_initialization_says_that_it_cannot_be_retried() {
    let mut server = Server::new(true);
    let error = server.call("initialize", initialize_params()).unwrap_err();
    assert_eq!(error.code, ErrorCode::REQUEST_FAILED);
    assert_eq!(error.data, Some(json!({"retry": false})));
}

/// Two sessions of one process each have their own phase and exit status.
#[test]
fn every_service_of_a_layer_has_its_own_phase() {
    let layer = LifecycleLayer::new(ExitStatus::default());
    let router = || {
        let mut router = Router::new((), Arc::new(CapabilityFilter::new()));
        router.request::<InitializeRequest, _>(|(), _| ready(Ok(Default::default())));
        router
    };
    let (mut one, mut other) = (layer.layer(router()), layer.layer(router()));
    for service in [&mut one, &mut other] {
        let answer = service.call(any_request(1, "initialize", initialize_params()));
        assert!(answer.now_or_never().unwrap().is_ok());
    }
}
