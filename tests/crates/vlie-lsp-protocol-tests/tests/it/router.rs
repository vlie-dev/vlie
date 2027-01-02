// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::future::{pending, ready};
use std::ops::ControlFlow;
use std::sync::Arc;

use async_lsp::{ErrorCode, LspService, ResponseError};
use futures::FutureExt as _;
use gen_lsp_types::{
    CompletionRequest, CompletionResponse, DidSaveTextDocumentNotification, HoverParams,
    HoverRequest, LspRequestMethod, MessageDirection, Request, Uri,
};
use serde_json::{Value, json};
use tower::Service;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::router::{Router, Undecodable, decode};

use crate::log::heard;
use crate::peer::{Echo, Mark, Peer, any_notification, any_request};

/// What the handlers of a test share.
#[derive(Debug, Default, PartialEq, Eq)]
struct State {
    handled: Vec<String>,
    /// Every method the activity hook was given.
    active: Vec<String>,
    /// The document that is refused.
    poisoned: Option<String>,
    /// Every document the refusal was asked about.
    asked: Vec<String>,
}

fn router() -> Router<State> {
    Router::new(State::default(), Arc::new(CapabilityFilter::new()))
}

fn call(
    router: &mut Router<State>,
    method: &str,
    params: impl Into<Value>,
) -> Result<Value, ResponseError> {
    router
        .call(any_request(1, method, params))
        .now_or_never()
        .expect("the handlers are ready")
}

fn code(answer: Result<Value, ResponseError>) -> Option<ErrorCode> {
    answer.err().map(|error| error.code)
}

fn position(character: u32) -> Value {
    json!({
        "textDocument": {"uri": "file:///A.java"},
        "position": {"line": 0, "character": character}
    })
}

/// A request reaches the handler of its exact method, with the state every handler shares.
#[test]
fn a_request_reaches_the_handler_of_its_method() {
    let mut router = router();
    router
        .request::<Echo, _>(|state, params| {
            state.handled.push("echo".to_owned());
            ready(Ok(params))
        })
        .request::<HoverRequest, _>(|state, params| {
            let at = params.text_document_position_params.position.character;
            state.handled.push(format!("hover {at}"));
            ready(Ok(None))
        });
    assert_eq!(
        call(&mut router, "test/echo", json!([1])).unwrap(),
        json!([1])
    );
    let hover = call(&mut router, "textDocument/hover", position(7));
    assert_eq!(hover.unwrap(), Value::Null);
    for unknown in ["test/Echo", "test/echo/", "textDocument/definition", ""] {
        let answer = call(&mut router, unknown, Value::Null);
        assert_eq!(
            code(answer),
            Some(ErrorCode::METHOD_NOT_FOUND),
            "{unknown:?}"
        );
    }
    assert_eq!(router.state().handled, ["echo", "hover 7"]);
}

/// A handler registered later for the same method takes the place of the one before.
#[test]
fn the_last_handler_of_a_method_counts() {
    let mut router = router();
    for answer in ["first", "last"] {
        router.request::<Echo, _>(move |_, _| ready(Ok(json!(answer))));
    }
    assert_eq!(call(&mut router, "test/echo", 1).unwrap(), "last");
    assert_eq!(router.handled_requests().collect::<Vec<_>>(), ["test/echo"]);
}

/// LSP 3.18, "$ notifications and requests": a request whose method starts with `$/` is answered
/// with `MethodNotFound`, also when there is a handler by that name.
#[test]
fn an_implementation_dependent_request_is_not_found() {
    enum Dollar {}
    impl Request for Dollar {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("$/test");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let mut router = router();
    router.request::<Dollar, _>(|_, params| ready(Ok(params)));
    for method in ["$/test", "$/unknown"] {
        let answer = call(&mut router, method, Value::Null);
        assert_eq!(code(answer), Some(ErrorCode::METHOD_NOT_FOUND), "{method}");
    }
}

/// LSP 3.18 names the parameters of its requests. A request of Vlie's own may take any JSON.
#[test]
fn a_standard_request_takes_named_parameters() {
    let mut router = router();
    router
        .request::<Echo, _>(|_, params| ready(Ok(params)))
        .request::<HoverRequest, _>(|state, _| {
            state.handled.push("hover".to_owned());
            ready(Ok(None))
        });
    let named = position(0);
    for malformed in [
        json!([named["textDocument"], named["position"]]),
        json!("file:///A.java"),
        json!({}),
        json!({"textDocument": {"uri": 1}, "position": {"line": 0, "character": 0}}),
        // The last valid character is 2^31 - 1.
        position(2_147_483_648),
        Value::Null,
    ] {
        let answer = call(&mut router, "textDocument/hover", malformed.clone());
        assert_eq!(code(answer), Some(ErrorCode::INVALID_PARAMS), "{malformed}");
    }
    assert!(router.state().handled.is_empty());
    let mut extended = position(2_147_483_647);
    extended["unknown"] = json!("ignored");
    assert!(call(&mut router, "textDocument/hover", extended).is_ok());
    for any in [json!([1]), json!("text"), Value::Null] {
        assert_eq!(call(&mut router, "test/echo", any.clone()).unwrap(), any);
    }
}

/// REQ-9819: the result of a handler passes the capability filter under its own method.
#[test]
fn a_result_passes_the_capability_filter() {
    let mut router = router();
    router.request::<CompletionRequest, _>(|_, _| {
        let items = json!([{"label": "f", "preselect": true}]);
        ready(Ok(serde_json::from_value::<Option<CompletionResponse>>(
            items,
        )
        .unwrap()))
    });
    router.request::<Echo, _>(|_, params| ready(Ok(params)));
    let item = json!([{"label": "f", "preselect": true}]);
    let completion = call(&mut router, "textDocument/completion", position(0)).unwrap();
    // This client didn't declare `preselectSupport`.
    assert_eq!(completion, json!([{"label": "f"}]));
    assert_eq!(call(&mut router, "test/echo", item.clone()).unwrap(), item);
}

/// A result that JSON can't hold is an error of the server, not of the client.
#[test]
fn a_result_that_cannot_be_written_is_an_internal_error() {
    enum Keys {}
    impl Request for Keys {
        type Params = Value;
        type Result = std::collections::BTreeMap<Vec<i32>, i32>;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/keys");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let mut router = router();
    router.request::<Keys, _>(|_, _| ready(Ok([(vec![1], 1)].into())));
    let answer = call(&mut router, "test/keys", Value::Null);
    assert_eq!(code(answer), Some(ErrorCode::INTERNAL_ERROR));
}

/// The handler of a request runs when it is called, in the order of the messages, and only
/// its future is left for later.
#[test]
fn a_request_is_dispatched_before_the_next_message() {
    let mut router = router();
    router
        .request::<Echo, _>(|state, _| {
            state.handled.push("request".to_owned());
            pending()
        })
        .notification::<Mark>(|state, mark| {
            state.handled.push(format!("mark {mark}"));
            ControlFlow::Continue(())
        });
    let _unpolled = router.call(any_request(1, "test/echo", Value::Null));
    assert!(
        router
            .notify(any_notification("test/mark", 1))
            .is_continue()
    );
    assert_eq!(router.state().handled, ["request", "mark 1"]);
}

/// A notification has no answer, so one that can't be handled is dropped with a warning and the
/// session goes on. An unknown `$/` notification may be ignored (LSP 3.18), and is no warning.
#[test]
fn a_notification_that_cannot_be_handled_is_dropped() {
    let mut router = router();
    router
        .notification::<Mark>(|state, mark| {
            state.handled.push(mark.to_string());
            ControlFlow::Break(Ok(()))
        })
        .notification::<DidSaveTextDocumentNotification>(|state, params| {
            state.handled.push(params.text_document.uri.0);
            ControlFlow::Continue(())
        });
    let saved = json!({"textDocument": {"uri": "file:///A.java"}});
    for (method, params, warnings) in [
        ("textDocument/didSave", json!([saved["textDocument"]]), 1),
        ("textDocument/didSave", json!({}), 1),
        ("textDocument/didSave", Value::Null, 1),
        ("test/mark", json!("text"), 1),
        ("test/unknown", json!({}), 1),
        ("$/unknown", json!({}), 0),
    ] {
        let events = heard(|| {
            let flow = router.notify(any_notification(method, params.clone()));
            assert!(flow.is_continue(), "{method} {params}");
        });
        assert_eq!(events.len(), warnings, "{method} {params}: {events:?}");
        assert!(
            events
                .iter()
                .all(|event| event.level == tracing::Level::WARN),
            "{events:?}"
        );
    }
    assert!(router.state().handled.is_empty());
    assert!(
        router
            .notify(any_notification("textDocument/didSave", saved))
            .is_continue()
    );
    let flow = router.notify(any_notification("test/mark", 3));
    assert!(matches!(flow, ControlFlow::Break(Ok(()))));
    assert_eq!(router.state().handled, ["file:///A.java", "3"]);
}

/// The activity hook hears of each message of the client before it is handled, known or not.
#[test]
fn the_activity_hook_hears_of_every_message() {
    let mut router = router();
    router
        .on_activity(|state, method| {
            assert_eq!(state.handled.len(), state.active.len());
            state.active.push(method.to_owned());
        })
        .request::<Echo, _>(|state, _| {
            state.handled.push("echo".to_owned());
            ready(Ok(Value::Null))
        })
        .notification::<Mark>(|state, _| {
            state.handled.push("mark".to_owned());
            ControlFlow::Continue(())
        });
    call(&mut router, "test/echo", 1).unwrap();
    assert!(
        router
            .notify(any_notification("test/mark", 1))
            .is_continue()
    );
    assert!(call(&mut router, "$/request", 1).is_err());
    router.state_mut().handled.push("none".to_owned());
    assert!(router.notify(any_notification("$/note", 1)).is_continue());
    assert_eq!(
        router.state().active,
        ["test/echo", "test/mark", "$/request", "$/note"]
    );
}

/// The server's own events are no activity of the client, and one without a handler is ignored.
#[test]
fn an_event_reaches_its_handler_and_is_no_activity() {
    struct Known(i32);
    struct Unknown;
    let mut peer = Peer::serve(|client| {
        let link = client.link().clone();
        let mut router = Router::new(Vec::<String>::new(), client.filter().clone());
        router
            .on_activity(|active, method| active.push(method.to_owned()))
            .event::<Known>(move |active, Known(value)| {
                link.notify("test/seen", &json!({"value": value, "active": active}))
                    .unwrap();
                ControlFlow::Continue(())
            });
        router
    });
    peer.client.emit(Unknown).unwrap();
    peer.client.emit(Known(1)).unwrap();
    assert_eq!(peer.one()["params"], json!({"value": 1, "active": []}));
    peer.notify("$/note", 1);
    peer.settle();
    peer.client.emit(Known(2)).unwrap();
    assert_eq!(
        peer.one()["params"],
        json!({"value": 2, "active": ["$/note"]})
    );
}

/// A router that refuses the document the state names as poisoned.
fn refusing(poisoned: &str) -> Router<State> {
    let mut router = router();
    router.state_mut().poisoned = Some(poisoned.to_owned());
    router.refuse_requests(|state, Uri(uri)| {
        state.asked.push(uri.clone());
        (state.poisoned.as_ref() == Some(uri))
            .then(|| ResponseError::new(ErrorCode::CONTENT_MODIFIED, "poisoned"))
    });
    router
}

macro_rules! raw_request {
    ($($name:ident: $method:literal),* $(,)?) => {
        $(
            enum $name {}
            impl Request for $name {
                type Params = Value;
                type Result = Value;
                const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom($method);
                const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
            }
        )*
    };
}

raw_request! {
    SyntaxTree: "vlie/syntaxTree",
    ItemTree: "vlie/itemTree",
    Metrics: "vlie/metrics",
    Execute: "workspace/executeCommand",
    WorkspaceSymbols: "workspace/symbol",
    Completion: "textDocument/completion",
    ResolveLens: "codeLens/resolve",
    ResolveSymbol: "workspaceSymbol/resolve",
    Incoming: "callHierarchy/incomingCalls",
    Supertypes: "typeHierarchy/supertypes",
}

/// REQ-9942: a request for a refused document is refused without its handler, wherever its method
/// puts the document. A URI anywhere else is an unknown field and names nothing.
#[test]
fn a_request_for_a_refused_document_is_refused() {
    let places = |uri: &str| {
        [
            json!({"textDocument": {"uri": uri}}),
            json!({"arguments": [{"uri": uri}]}),
            json!({"data": {"uri": uri}}),
            json!({"item": {"uri": uri}}),
        ]
    };
    for (method, read) in [
        ("vlie/syntaxTree", Some(0)),
        ("vlie/itemTree", Some(0)),
        ("vlie/metrics", None),
        ("textDocument/completion", Some(0)),
        ("workspace/executeCommand", Some(1)),
        ("workspace/symbol", None),
        ("codeLens/resolve", Some(2)),
        ("workspaceSymbol/resolve", Some(2)),
        ("callHierarchy/incomingCalls", Some(3)),
        ("typeHierarchy/supertypes", Some(3)),
    ] {
        for (place, params) in places("file:///bad").into_iter().enumerate() {
            let mut router = refusing("file:///bad");
            macro_rules! handle {
                ($($name:ident)*) => {
                    $(router.request::<$name, _>(|_, _| ready(Ok(json!("handled"))));)*
                };
            }
            handle! {
                SyntaxTree ItemTree Metrics Execute WorkspaceSymbols Completion ResolveLens
                ResolveSymbol Incoming Supertypes
            }
            let answer = call(&mut router, method, params.clone());
            if read == Some(place) {
                assert_eq!(
                    code(answer),
                    Some(ErrorCode::CONTENT_MODIFIED),
                    "{method} {params}"
                );
            } else {
                assert_eq!(answer.unwrap(), "handled", "{method} {params}");
                assert!(router.state().asked.is_empty(), "{method} {params}");
            }
        }
    }
}

/// The refusal is asked about the URI as the client wrote it, and decides for that document alone.
/// A field that holds no text names no document.
#[test]
fn another_document_is_not_refused() {
    let mut router = refusing("file:///bad");
    router.request::<Completion, _>(|state, _| {
        state.handled.push("completion".to_owned());
        ready(Ok(Value::Null))
    });
    for uri in [
        json!("file:///good"),
        json!("file:///BAD"),
        json!(1),
        Value::Null,
    ] {
        let params = json!({"textDocument": {"uri": uri}});
        let answer = call(&mut router, "textDocument/completion", params);
        assert!(answer.is_ok(), "{uri}");
    }
    assert_eq!(router.state().handled.len(), 4);
    assert_eq!(router.state().asked, ["file:///good", "file:///BAD"]);
}

/// A request that isn't well formed is answered as such, also for a refused document, and the
/// refusal isn't asked.
#[test]
fn a_malformed_request_is_invalid_before_it_is_refused() {
    let mut router = refusing("file:///A.java");
    router.request::<HoverRequest, _>(|_, _| ready(Ok(None)));
    let malformed = json!({"textDocument": {"uri": "file:///A.java"}});
    let answer = call(&mut router, "textDocument/hover", malformed);
    assert_eq!(code(answer), Some(ErrorCode::INVALID_PARAMS));
    assert!(router.state().asked.is_empty());
    let answer = call(&mut router, "textDocument/hover", position(0));
    assert_eq!(code(answer), Some(ErrorCode::CONTENT_MODIFIED));
}

/// The router lists what it handles, each kind apart.
#[test]
fn the_router_lists_its_handlers() {
    let mut router = router();
    router
        .request::<Echo, _>(|_, params| ready(Ok(params)))
        .request::<HoverRequest, _>(|_, _| ready(Ok(None)))
        .notification::<Mark>(|_, _| ControlFlow::Continue(()))
        .event::<State>(|_, _| ControlFlow::Continue(()));
    let mut requests: Vec<_> = router.handled_requests().collect();
    requests.sort_unstable();
    assert_eq!(requests, ["test/echo", "textDocument/hover"]);
    let notifications: Vec<_> = router.handled_notifications().collect();
    assert_eq!(notifications, ["test/mark"]);
}

/// REQ-9810: parameters have their shape and keep their numbers in range, and the error tells which
/// of the two is broken.
#[test]
fn decoding_tells_a_wrong_shape_from_a_number_out_of_range() {
    let decoded = |params: &Value| decode::<HoverParams>(params);
    let params = decoded(&position(2_147_483_647)).unwrap();
    assert_eq!(
        params.text_document_position_params.position.character,
        2_147_483_647
    );
    for malformed in [json!({}), position(0)["position"].clone(), Value::Null] {
        assert!(
            matches!(decoded(&malformed), Err(Undecodable::Shape(_))),
            "{malformed}"
        );
    }
    let mut negative = position(0);
    negative["position"]["line"] = json!(-1);
    assert!(matches!(decoded(&negative), Err(Undecodable::Shape(_))));
    let past = position(2_147_483_648);
    assert!(matches!(decoded(&past), Err(Undecodable::Range(_))));
}
