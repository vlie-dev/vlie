// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Notices, trace, telemetry, and what each client answer to a window
//! request leads to.

use std::collections::BTreeMap;

use gen_lsp_types::TraceValue;
use serde_json::{Value, json};
use vlie_lsp_delivery::window::{
    TelemetryEvent, Window, clear_condition, log_debug, prompt_sync, show_document, show_once,
    telemetry, trace,
};
use vlie_lsp_protocol::window_log::Trace;
use vlie_test_mocks::lsp::Wire;

use crate::support::{editor, gone, sent, uri};

/// The method and the parameters of each of `messages`.
fn notifications(messages: &[Value]) -> Vec<(&str, &Value)> {
    messages
        .iter()
        .map(|message| (message["method"].as_str().unwrap(), &message["params"]))
        .collect()
}

/// REQ-9821: the trace and the debug log go out at the level the client set
/// last, at `initialize` or later, and only the verbose level computes and
/// carries the detail.
#[tokio::test]
async fn tracing_follows_the_level_the_client_set() {
    let (client, mut wire) = Wire::capture();
    let mut window = Window::default();
    assert_eq!(window.trace(), Trace::Off);
    window.configure(Some(&TraceValue::Verbose), false, false);
    let shared = window.shared_trace();
    for (level, expected) in [
        (None, Trace::Verbose),
        (Some(TraceValue::Messages), Trace::Messages),
        (Some(TraceValue::Off), Trace::Off),
        (Some(TraceValue::Verbose), Trace::Verbose),
    ] {
        if let Some(level) = &level {
            window.set_trace(level);
        }
        assert_eq!(window.trace(), expected);
        assert_eq!(shared.get(), expected, "the log layer follows");
        let mut computed = false;
        trace(&window, &client, "indexed", || {
            computed = true;
            "in 3 ms".to_owned()
        });
        log_debug(&window, &client, "detail");
        assert_eq!(computed, expected == Trace::Verbose);
        let traced = match expected {
            Trace::Off => vec![],
            Trace::Messages => vec![json!({"message": "indexed"})],
            Trace::Verbose => vec![json!({"message": "indexed", "verbose": "in 3 ms"})],
        };
        let debug = json!({"type": 5, "message": "detail"});
        let messages = sent(&client, &mut wire).await;
        let expected: Vec<_> = traced
            .iter()
            .flat_map(|traced| [("$/logTrace", traced), ("window/logMessage", &debug)])
            .collect();
        assert_eq!(notifications(&messages), expected);
    }
    // A client that leaves the level out of `initialize` traces nothing.
    window.configure(None, false, false);
    assert_eq!(shared.get(), Trace::Off);
}

fn indexed() -> TelemetryEvent {
    TelemetryEvent {
        event: "indexed",
        version: "1.2.3",
        counts: BTreeMap::from([("files", 3)]),
        durations_ms: BTreeMap::from([("indexing", 12)]),
    }
}

/// REQ-9828, REQ-9829: telemetry goes out only while the user has it on,
/// and an event holds its name, counts, durations and the version alone.
#[tokio::test]
async fn telemetry_is_sent_only_while_it_is_on() {
    let (client, mut wire) = Wire::capture();
    let mut window = Window::default();
    let event = json!({
        "event": "indexed",
        "version": "1.2.3",
        "counts": {"files": 3},
        "durations_ms": {"indexing": 12},
    });
    let configured: fn(&mut Window, bool) = |window, on| window.configure(None, on, false);
    for (set, on) in [
        (None, false),
        (Some(configured), true),
        (Some(Window::set_telemetry), false),
        (Some(Window::set_telemetry), true),
        (Some(configured), false),
    ] {
        if let Some(set) = set {
            set(&mut window, on);
        }
        assert_eq!(window.telemetry_enabled(), on);
        telemetry(&window, &client, indexed());
        let messages = sent(&client, &mut wire).await;
        let expected: Vec<_> = on
            .then_some(("telemetry/event", &event))
            .into_iter()
            .collect();
        assert_eq!(notifications(&messages), expected);
    }
}

/// REQ-9823: a condition is shown once until it clears, apart from other
/// conditions, as a message where the client shows those and in its log
/// where it doesn't.
#[tokio::test]
async fn a_condition_is_shown_once_until_it_clears() {
    let warning = |message: &str| json!({"type": 2, "message": message});
    for shows in [true, false] {
        let (client, mut wire) = Wire::capture();
        let capabilities = if shows {
            json!({"window": {"showMessage": {}}})
        } else {
            json!({})
        };
        client.filter().set_client(capabilities);
        let mut window = Window::default();
        let mut show = async |clear: Option<&str>, key: &str, message: &str| {
            if let Some(key) = clear {
                clear_condition(&mut window, key);
            }
            show_once(&mut window, &client, key, message);
            let methods: Vec<_> = sent(&client, &mut wire)
                .await
                .iter()
                .map(|sent| {
                    assert_eq!(sent["params"], warning(message));
                    sent["method"].as_str().unwrap().to_owned()
                })
                .collect();
            methods
        };
        let expected: &[_] = if shows {
            // The client's log keeps what the user was shown.
            &["window/logMessage", "window/showMessage"]
        } else {
            &["window/logMessage"]
        };
        assert_eq!(show(None, "model:/a", "first").await, expected);
        assert_eq!(show(None, "model:/a", "again").await, [""; 0]);
        assert_eq!(show(None, "model:/b", "other").await, expected);
        assert_eq!(show(Some("model:/b"), "model:/a", "again").await, [""; 0]);
        assert_eq!(show(Some("model:/a"), "model:/a", "back").await, expected);
    }
}

/// REQ-9823: each notice has an identity of its own, so an answer to one
/// that cleared isn't taken for the answer to the one shown after it.
#[test]
fn a_notice_shown_again_is_another_notice() {
    let mut window = Window::default();
    assert_eq!(window.shown("sync"), None);
    let first = window.show_once("sync").unwrap();
    let other = window.show_once("watch").unwrap();
    assert_eq!(window.show_once("sync"), None);
    assert_eq!(window.shown("sync"), Some(first));
    clear_condition(&mut window, "sync");
    assert_eq!(window.shown("sync"), None);
    let second = window.show_once("sync").unwrap();
    assert_eq!(window.shown("sync"), Some(second));
    assert_eq!(window.shown("watch"), Some(other));
    assert!(first != second && first != other && second != other);
}

/// What the client answers a request with.
enum Answer {
    Result(Value),
    Error,
}

/// Answer the next request on `wire`, which must be `method`, and return
/// its parameters.
async fn answer(wire: &mut Wire, method: &str, answer: &Answer) -> Value {
    let request = wire.next().await;
    assert_eq!(request["method"], method);
    let mut response = json!({"jsonrpc": "2.0", "id": request["id"]});
    match answer {
        Answer::Result(result) => response["result"] = result.clone(),
        Answer::Error => response["error"] = json!({"code": -32803, "message": "no window"}),
    }
    wire.send(response).await;
    request["params"].clone()
}

/// REQ-9825: a document a command yields opens with the focus, and one the
/// client can't or won't open is reported as a warning.
#[tokio::test]
async fn a_document_that_was_not_shown_is_a_warning() {
    for (case, given, warned) in [
        ("shown", Answer::Result(json!({"success": true})), false),
        ("not shown", Answer::Result(json!({"success": false})), true),
        ("no answer", Answer::Result(Value::Null), true),
        ("refused", Answer::Error, true),
    ] {
        let (client, mut wire) = Wire::capture();
        let pom = uri("/w/pom.xml");
        show_document(&client, pom.clone());
        let params = answer(&mut wire, "window/showDocument", &given).await;
        assert_eq!(params, json!({"uri": pom, "takeFocus": true}), "{case}");
        if warned {
            let message = wire.next().await;
            assert_eq!(message["method"], "window/logMessage", "{case}");
            assert_eq!(message["params"]["type"], 2, "{case}");
        } else {
            // A second document marks the end of the first one's answer.
            show_document(&client, pom);
            answer(&mut wire, "window/showDocument", &given).await;
            assert!(sent(&client, &mut wire).await.is_empty(), "{case}");
        }
    }
}

/// REQ-9953: only the action that accepts a sync starts it. Any other
/// answer, and none at all from a session that ended, leaves it alone.
#[tokio::test]
async fn only_the_sync_action_accepts_a_sync() {
    for (case, given, accepted) in [
        ("sync", Answer::Result(json!({"title": "Sync"})), true),
        (
            "not now",
            Answer::Result(json!({"title": "Not now"})),
            false,
        ),
        ("dismissed", Answer::Result(Value::Null), false),
        ("unknown", Answer::Result(json!({"title": "sync"})), false),
        ("malformed", Answer::Result(json!(["Sync"])), false),
        ("refused", Answer::Error, false),
    ] {
        let (client, mut wire, mut events) = editor::<&str>();
        prompt_sync(&client, "/w isn't synced.".to_owned(), "accepted");
        let params = answer(&mut wire, "window/showMessageRequest", &given).await;
        assert_eq!(
            params,
            json!({
                "type": 3,
                "message": "/w isn't synced.",
                "actions": [{"title": "Sync"}, {"title": "Not now"}],
            }),
            "{case}"
        );
        // A later accepted prompt marks the end of this one's answer.
        prompt_sync(&client, "/v isn't synced.".to_owned(), "marker");
        let sync = Answer::Result(json!({"title": "Sync"}));
        answer(&mut wire, "window/showMessageRequest", &sync).await;
        if accepted {
            assert_eq!(events.recv().await, Some("accepted"), "{case}");
        }
        assert_eq!(events.recv().await, Some("marker"), "{case}");
    }
}

/// REQ-9953: a session that ends while the user is asked starts no sync.
#[tokio::test]
async fn a_prompt_of_an_ended_session_is_dropped() {
    let (client, mut wire, mut events) = editor::<&str>();
    prompt_sync(&client, "/w isn't synced.".to_owned(), "accepted");
    assert_eq!(wire.next().await["method"], "window/showMessageRequest");
    drop(wire);
    assert_eq!(events.recv().await, None);
}

/// A window of an ended session takes every call without a fault, and what
/// it showed still counts, because the session doesn't come back.
#[tokio::test]
async fn an_ended_session_takes_every_call() {
    let client = gone();
    let mut window = Window::default();
    window.configure(Some(&TraceValue::Verbose), true, true);
    trace(&window, &client, "indexed", String::new);
    log_debug(&window, &client, "detail");
    telemetry(&window, &client, indexed());
    show_once(&mut window, &client, "sync", "failed");
    assert!(window.shown("sync").is_some());
}
