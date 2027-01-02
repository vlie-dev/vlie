// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::Future;
use std::ops::ControlFlow;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use futures::{FutureExt as _, poll};
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};
use tower::{Layer as _, Service};
use vlie_analysis::Jobs;
use vlie_lsp_protocol::transport::Session;
use vlie_lsp_scheduling::priority::{Priority, PriorityLayer, claim_background_pool, scheduler};
use vlie_runtime::scheduler::Scheduler;

/// Every method the specification sends to the background pool: diagnostic
/// pulls, workspace-wide searches, hierarchies, code lenses, and commands.
const BACKGROUND: [&str; 13] = [
    "textDocument/diagnostic",
    "workspace/diagnostic",
    "workspace/symbol",
    "workspaceSymbol/resolve",
    "textDocument/references",
    "callHierarchy/incomingCalls",
    "callHierarchy/outgoingCalls",
    "typeHierarchy/supertypes",
    "typeHierarchy/subtypes",
    "textDocument/codeLens",
    "workspace/willRenameFiles",
    "workspace/executeCommand",
    "vlie/textSearch",
];

/// Requests a user waits on, with the near ones of background methods.
const INTERACTIVE: [&str; 8] = [
    "textDocument/completion",
    "textDocument/hover",
    "textDocument/definition",
    "textDocument/documentSymbol",
    "textDocument/prepareCallHierarchy",
    "codeLens/resolve",
    "textDocument/diagnostics",
    "WORKSPACE/SYMBOL",
];

pub(crate) type Response = Pin<Box<dyn Future<Output = Result<Value, ResponseError>> + Send>>;

/// A service below the layer, whose requests `handle` answers.
pub(crate) struct Handler<F> {
    handle: F,
    heard: mpsc::UnboundedSender<String>,
}

impl<F: FnMut() -> Response> Service<AnyRequest> for Handler<F> {
    type Response = Value;
    type Error = ResponseError;
    type Future = Response;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), ResponseError>> {
        Poll::Ready(Err(ResponseError::new(ErrorCode::REQUEST_FAILED, "busy")))
    }

    fn call(&mut self, _: AnyRequest) -> Response {
        (self.handle)()
    }
}

impl<F: FnMut() -> Response> LspService for Handler<F> {
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        let _ = self.heard.send(notification.method);
        ControlFlow::Break(Ok(()))
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        let _ = self.heard.send(event.type_name().to_owned());
        ControlFlow::Break(Ok(()))
    }
}

/// `layer` over a service whose requests `handle` answers.
pub(crate) fn service<F: FnMut() -> Response>(
    layer: &PriorityLayer,
    handle: F,
) -> Priority<Handler<F>> {
    let (heard, _) = mpsc::unbounded_channel();
    layer.layer(Handler { handle, heard })
}

/// A layer over a budget of `slots` permits.
pub(crate) fn layer_of(slots: usize) -> PriorityLayer {
    PriorityLayer::shared(&Scheduler::new(slots, slots).unwrap())
}

pub(crate) fn request(method: &str) -> AnyRequest {
    serde_json::from_value(json!({"id": 1, "method": method})).unwrap()
}

fn answered() -> Response {
    Box::pin(std::future::ready(Ok(json!("answered"))))
}

/// The shared pool holds two threads per job and at least four.
#[test]
fn the_analysis_thread_cap_follows_the_jobs() {
    for (jobs, threads) in [(1, 4), (2, 4), (6, 12)] {
        let scheduler = scheduler(Jobs::pool(jobs)).unwrap();
        assert_eq!(scheduler.threads(), threads, "jobs: {jobs}");
    }
}

/// REQ-1300: with the background budget spent, a search waits for a permit
/// and a request the user waits on answers at once.
#[tokio::test]
async fn only_background_methods_wait_for_a_spent_budget() {
    let layer = layer_of(1);
    let _spent = layer.budget().pool().try_acquire_owned().unwrap();
    let mut service = service(&layer, answered);
    for method in BACKGROUND {
        let waiting = poll!(service.call(request(method)));
        assert!(waiting.is_pending(), "{method}");
    }
    for method in INTERACTIVE {
        let answer = poll!(service.call(request(method)));
        assert!(matches!(answer, Poll::Ready(Ok(_))), "{method}");
    }
}

/// REQ-1300: a background request whose handler takes no permit itself
/// holds one from its first poll until it answers.
#[tokio::test]
async fn a_background_request_holds_a_permit_until_it_answers() {
    let layer = layer_of(2);
    let budget = layer.budget();
    let (answer, wait) = oneshot::channel::<Value>();
    let mut wait = Some(wait);
    let mut service = service(&layer, || {
        let wait = wait.take().expect("one request");
        Box::pin(async move { Ok(wait.await.unwrap()) })
    });
    let mut response = service.call(request("workspace/symbol"));
    assert_eq!(budget.taken(), 0, "nothing polled it yet");
    assert!(poll!(&mut response).is_pending());
    assert_eq!(budget.taken(), 1);
    answer.send(json!(7)).unwrap();
    assert_eq!(response.await.unwrap(), json!(7));
    assert_eq!(budget.taken(), 0);
}

/// REQ-1299, REQ-1300: a background request gives its permit back when the
/// client cancels it, which drops its future, and when its handler panics or
/// fails.
#[tokio::test]
async fn a_background_request_gives_its_permit_back_however_it_ends() {
    let layer = layer_of(1);
    let budget = layer.budget();

    let mut hanging = service(&layer, || Box::pin(std::future::pending()));
    let mut response = hanging.call(request("workspace/symbol"));
    assert!(poll!(&mut response).is_pending());
    assert_eq!(budget.taken(), 1);
    drop(response);
    assert_eq!(budget.taken(), 0, "a dropped one");

    let mut panicking = service(&layer, || Box::pin(async { panic!("a handler bug") }));
    let response = panicking.call(request("workspace/symbol"));
    assert!(AssertUnwindSafe(response).catch_unwind().await.is_err());
    assert_eq!(budget.taken(), 0, "a panicking one");

    let mut failing = service(&layer, || {
        let error = ResponseError::new(ErrorCode::INVALID_PARAMS, "no query");
        Box::pin(std::future::ready(Err(error)))
    });
    let refused = failing.call(request("workspace/symbol")).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::INVALID_PARAMS);
    assert_eq!(budget.taken(), 0, "a failing one");
}

/// REQ-1299: a request the client cancels while it waits for a permit never
/// runs, and leaves the permit to the next one.
#[tokio::test]
async fn a_cancelled_waiting_request_never_runs() {
    let layer = layer_of(1);
    let spent = layer.budget().pool().try_acquire_owned().unwrap();
    let (polled, mut ran) = mpsc::unbounded_channel();
    let mut service = service(&layer, move || {
        let polled = polled.clone();
        Box::pin(async move {
            let _ = polled.send(());
            Ok(Value::Null)
        })
    });
    let mut cancelled = service.call(request("workspace/symbol"));
    let mut next = service.call(request("workspace/symbol"));
    assert!(poll!(&mut cancelled).is_pending());
    assert!(poll!(&mut next).is_pending());
    drop(cancelled);
    drop(spent);
    next.await.unwrap();
    assert_eq!(ran.recv().await, Some(()));
    assert!(ran.try_recv().is_err(), "the cancelled one ran");
}

/// REQ-1300: a handler that claims the pool owns the permit, which it takes
/// before its snapshot, so the layer takes none beside it: with one permit
/// in all the two would wait on each other.
#[tokio::test]
async fn a_handler_that_claims_the_pool_takes_the_only_permit() {
    let layer = layer_of(1);
    let pool = layer.budget().pool();
    let mut service = service(&layer, || {
        let claimed = claim_background_pool().expect("a background dispatch");
        Box::pin(async move {
            let _permit = claimed.try_acquire().expect("the permit is free");
            Ok(Value::Null)
        })
    });
    let response = poll!(service.call(request("textDocument/references")));
    assert!(matches!(response, Poll::Ready(Ok(_))));
    assert_eq!(pool.available_permits(), 1);
}

/// REQ-1305: the handler of a waiting request is dispatched in its turn,
/// before any later message changes the state it reads.
#[tokio::test]
async fn a_waiting_request_is_dispatched_before_it_gets_its_permit() {
    let layer = layer_of(1);
    let _spent = layer.budget().pool().try_acquire_owned().unwrap();
    let mut dispatched = 0;
    let mut service = service(&layer, || {
        dispatched += 1;
        answered()
    });
    let response = service.call(request("workspace/symbol"));
    assert!(poll!(response).is_pending());
    drop(service);
    assert_eq!(dispatched, 1);
}

/// The layer passes on what concerns no request's priority: whether the
/// service is ready, and what a notification does.
#[tokio::test]
async fn readiness_and_notifications_pass_through() {
    let (heard, mut hears) = mpsc::unbounded_channel();
    let mut service = layer_of(1).layer(Handler {
        handle: answered,
        heard,
    });
    let ready = std::future::poll_fn(|cx| Service::<AnyRequest>::poll_ready(&mut service, cx));
    assert_eq!(ready.await.unwrap_err().code, ErrorCode::REQUEST_FAILED);
    let notification = serde_json::from_value(json!({"method": "exit"})).unwrap();
    let flow = service.notify(notification);
    assert!(matches!(flow, ControlFlow::Break(Ok(()))));
    assert_eq!(hears.recv().await.as_deref(), Some("exit"));
}

/// An event of the server itself reaches the service below the layer, and
/// what its handler returns reaches the main loop.
#[tokio::test]
async fn events_pass_through() {
    struct Rerun;

    let (heard, mut hears) = mpsc::unbounded_channel();
    let (session, client) = Session::new(|_| {
        layer_of(1).layer(Handler {
            handle: answered,
            heard,
        })
    });
    let (_editor, server) = tokio::io::duplex(64);
    let (read, write) = tokio::io::split(server);
    client.emit(Rerun).unwrap();
    let input = futures::io::BufReader::new(read.compat());
    session.run(input, write.compat_write()).await.unwrap();
    let event = hears.recv().await.expect("the event arrived");
    assert!(event.ends_with("Rerun"), "{event}");
}

/// A closed pool, as a scheduler that ends leaves it, still lets the
/// request answer.
#[tokio::test]
async fn a_closed_pool_still_answers_the_request() {
    let pool = Arc::new(Semaphore::new(0));
    pool.close();
    let response = vlie_lsp_scheduling::priority::background_call(pool, answered);
    assert_eq!(response.await.unwrap(), json!("answered"));
}
