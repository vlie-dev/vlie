// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the session sends its client: the form and the order of the messages, and what gives way
//! when the client doesn't read.

use futures::FutureExt as _;
use gen_lsp_types::{
    ProgressNotification, ProgressParams, ProgressToken, PublishDiagnosticsNotification,
    PublishDiagnosticsParams, Uri,
};
use serde_json::{Value, json};
use vlie_lsp_protocol::transport::encode;

use crate::log::heard;
use crate::peer::Peer;

// The limits SPC-0260 names.
const MAX_QUEUED: usize = 1024;
const MAX_QUEUED_BYTES: usize = 16 * 1024 * 1024;

fn log(peer: &Peer, method: &str, message: &str) {
    peer.client
        .link()
        .notify(method, &json!({"type": 3, "message": message}))
        .unwrap();
}

/// The warning that counts `dropped` log messages.
fn is_drop_notice(message: &Value, dropped: usize) -> bool {
    message["method"] == "window/logMessage"
        && message["params"]["type"] == 2
        && message["params"]["message"]
            .as_str()
            .is_some_and(|text| text.split(' ').next() == Some(&dropped.to_string()))
}

/// JSON-RPC 2.0: a notification has no ID, each request has its own, and absent parameters are left
/// out, because `null` is no valid value of `params`.
#[test]
fn messages_have_the_form_of_json_rpc() {
    let mut peer = Peer::start();
    let link = peer.client.link().clone();
    link.notify("test/note", &json!({"a": 1})).unwrap();
    link.notify("test/note", &Value::Null).unwrap();
    let _first = link.request("test/ask", &json!([1])).unwrap();
    let _second = link.request("test/ask", &Value::Null).unwrap();
    let received = peer.received();
    let (first, second) = (received[2]["id"].clone(), received[3]["id"].clone());
    assert!(first.is_i64() && second.is_i64());
    assert_ne!(first, second);
    assert_eq!(
        received,
        [
            json!({"jsonrpc": "2.0", "method": "test/note", "params": {"a": 1}}),
            json!({"jsonrpc": "2.0", "method": "test/note"}),
            json!({"jsonrpc": "2.0", "id": first, "method": "test/ask", "params": [1]}),
            json!({"jsonrpc": "2.0", "id": second, "method": "test/ask"}),
        ]
    );
}

/// REQ-9827: messages leave in the order they were queued, whichever kind they are, so a response
/// follows what its request sent before it.
#[test]
fn messages_leave_in_the_order_they_were_queued() {
    let mut peer = Peer::route(|client, router| {
        let link = client.link().clone();
        router.request::<crate::peer::Echo, _>(move |(), params| {
            link.notify("test/first", &Value::Null).unwrap();
            let asked = link.request("test/second", &Value::Null).unwrap();
            link.notify("$/logTrace", &json!({"message": "third"}))
                .unwrap();
            async move {
                drop(asked);
                Ok(params)
            }
        });
    });
    peer.request(1, "test/echo", "fourth");
    let received = peer.received();
    let methods: Vec<_> = received.iter().map(|m| m["method"].as_str()).collect();
    assert_eq!(
        methods,
        [
            Some("test/first"),
            Some("test/second"),
            Some("$/logTrace"),
            None
        ]
    );
    assert_eq!(received[3]["result"], "fourth");
}

/// A client may take the bytes in any portions, and still gets whole frames.
#[test]
fn a_message_is_written_in_the_portions_the_client_takes() {
    let mut peer = Peer::start();
    peer.stop_reading();
    log(&peer, "$/logTrace", "one");
    log(&peer, "$/logTrace", "two");
    let mut received = Vec::new();
    for _ in 0..1000 {
        peer.take_only(7);
        received.extend(peer.received());
        if received.len() == 2 {
            break;
        }
    }
    let texts: Vec<_> = received.iter().map(|m| &m["params"]["message"]).collect();
    assert_eq!(texts, ["one", "two"]);
}

/// SPC-0260: at 1024 queued messages the handlers get no further message of the client, and below
/// they do. Once the client reads, they go on.
#[test]
fn a_queue_of_messages_at_its_limit_stops_the_handlers() {
    for (queued, handled) in [(MAX_QUEUED - 1, true), (MAX_QUEUED, false)] {
        let mut peer = Peer::start();
        peer.block_output(queued);
        peer.mark(1);
        peer.settle();
        assert_eq!(!peer.handled.marks.lock().is_empty(), handled, "{queued}");
        peer.resume_reading();
        peer.settle();
        assert_eq!(*peer.handled.marks.lock(), [1], "{queued}");
    }
}

/// SPC-0260: 16 MiB of queued messages stop the handlers too.
#[test]
fn a_queue_of_bytes_at_its_limit_stops_the_handlers() {
    let params = |padding: usize| json!(["x".repeat(padding)]);
    let message = json!({"jsonrpc": "2.0", "method": "test/note", "params": params(100)});
    // The header gives the length in three digits here, and in eight at the limit.
    let around = encode(message.to_string().as_bytes()).len() - 100 + 5;
    for (missing, handled) in [(1, true), (0, false)] {
        let mut peer = Peer::start();
        peer.block_output(0);
        let params = params(MAX_QUEUED_BYTES - missing - around);
        peer.client.link().notify("test/note", &params).unwrap();
        peer.mark(1);
        peer.settle();
        assert_eq!(
            !peer.handled.marks.lock().is_empty(),
            handled,
            "{missing} bytes below the limit"
        );
    }
}

/// SPC-0260: a client that sends without reading fills the queue to its limit and no further. Once
/// it reads, every request has its response.
#[test]
fn a_client_that_does_not_read_stops_the_session() {
    const SIZE: usize = 1024 * 1024;
    const SENT: usize = 18;
    let mut peer = Peer::start();
    peer.block_output(0);
    for id in 0..SENT {
        peer.request(id, "test/text", SIZE);
    }
    peer.mark(1);
    peer.settle();
    assert!(peer.handled.marks.lock().is_empty());
    peer.resume_reading();
    let responses = peer.received_past_filler();
    let ids: Vec<_> = responses
        .iter()
        .map(|response| {
            assert_eq!(response["result"].as_str().unwrap().len(), SIZE);
            response["id"].as_u64().unwrap()
        })
        .collect();
    assert_eq!(ids, (0..SENT as u64).collect::<Vec<_>>());
    assert_eq!(*peer.handled.marks.lock(), [1]);
}

/// SPC-0260: the requests in flight still finish at the limit, and none of their responses is
/// dropped.
#[test]
fn a_running_request_is_answered_at_the_limit() {
    let mut peer = Peer::start();
    peer.request(1, "test/hold", Value::Null);
    peer.settle();
    peer.block_output(MAX_QUEUED + 5);
    peer.handled.release.notify_waiters();
    peer.settle();
    assert_eq!(peer.handled.running(), 0);
    peer.resume_reading();
    let received = peer.received_past_filler();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0]["id"], 1);
}

/// SPC-0260: what the server sends by itself gives way at the limit. The newest report of a
/// document or a progress token replaces the one that waits, the log is dropped and counted, and
/// the rest stays in order.
#[test]
fn reports_and_logs_give_way_at_the_limit() {
    let mut peer = Peer::start();
    let client = peer.client.clone();
    client.filter().set_client(json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}}
    }));
    peer.block_output(MAX_QUEUED);
    let publish = |name: &str, version| {
        client
            .notify::<PublishDiagnosticsNotification>(PublishDiagnosticsParams {
                uri: Uri(format!("file:///{name}.java")),
                version: Some(version),
                diagnostics: Vec::new(),
            })
            .unwrap();
    };
    let progress = |token: i32, value: Value| {
        let token = ProgressToken::Int(token);
        client
            .notify::<ProgressNotification>(ProgressParams { token, value })
            .unwrap();
    };
    progress(1, json!({"kind": "begin", "title": "t"}));
    publish("A", 1);
    publish("B", 1);
    for step in 0..50 {
        progress(1, json!({"kind": "report", "percentage": step}));
        progress(2, json!({"kind": "report", "percentage": step}));
        publish("A", step + 2);
        log(&peer, "$/logTrace", "dropped");
    }
    progress(1, json!({"kind": "end"}));
    progress(3, json!([1]));
    progress(3, json!([2]));
    peer.resume_reading();
    let mut received = peer.received_past_filler();
    assert!(is_drop_notice(&received.pop().unwrap(), 50));
    let seen: Vec<Value> = received
        .iter_mut()
        .map(|message| message["params"].take())
        .collect();
    assert_eq!(
        seen,
        [
            json!({"token": 1, "value": {"kind": "begin", "title": "t"}}),
            json!({"uri": "file:///B.java", "version": 1, "diagnostics": []}),
            json!({"token": 1, "value": {"kind": "report", "percentage": 49}}),
            json!({"token": 2, "value": {"kind": "report", "percentage": 49}}),
            json!({"uri": "file:///A.java", "version": 51, "diagnostics": []}),
            json!({"token": 1, "value": {"kind": "end"}}),
            json!({"token": 3, "value": [1]}),
            json!({"token": 3, "value": [2]}),
        ]
    );
    log(&peer, "$/logTrace", "kept");
    assert_eq!(peer.one()["params"]["message"], "kept");
}

/// Below the limit the client gets every report and every line of the log.
#[test]
fn nothing_gives_way_below_the_limit() {
    let mut peer = Peer::start();
    peer.block_output(MAX_QUEUED - 6);
    let link = peer.client.link().clone();
    for version in [1, 2, 3] {
        let params = json!({"uri": "file:///A.java", "version": version, "diagnostics": []});
        link.notify("textDocument/publishDiagnostics", &params)
            .unwrap();
        log(&peer, "$/logTrace", "line");
    }
    peer.resume_reading();
    let received = peer.received_past_filler();
    let versions: Vec<_> = received
        .iter()
        .filter_map(|message| message["params"]["version"].as_i64())
        .collect();
    assert_eq!(versions, [1, 2, 3]);
    assert_eq!(received.len(), 6, "{received:?}");
}

/// Log messages, traces and telemetry are dropped at the limit, each run of them counted in one
/// warning that comes after everything else. The next run starts from nothing.
#[test]
fn each_run_of_dropped_messages_is_counted_once() {
    let mut peer = Peer::start();
    for methods in [
        &["window/logMessage", "$/logTrace", "telemetry/event"][..],
        &["$/logTrace"],
    ] {
        peer.block_output(MAX_QUEUED);
        for method in methods {
            log(&peer, method, "dropped");
        }
        // A message the user has to see is none of them.
        log(&peer, "window/showMessage", "shown");
        peer.resume_reading();
        let received = peer.received_past_filler();
        assert_eq!(received.len(), 2, "{received:?}");
        assert_eq!(received[0]["method"], "window/showMessage");
        assert!(is_drop_notice(&received[1], methods.len()), "{received:?}");
    }
}

/// A token that is the number 1 and one that is the text "1" name two progresses, and neither
/// replaces the other's report.
#[test]
fn a_report_replaces_only_one_of_the_same_subject() {
    let mut peer = Peer::start();
    peer.block_output(MAX_QUEUED);
    let link = peer.client.link().clone();
    let report = |token: &Value, step: i32| json!({"token": token, "value": {"kind": "report", "percentage": step}});
    for step in [1, 2] {
        for token in [json!(1), json!("1")] {
            link.notify("$/progress", &report(&token, step)).unwrap();
        }
    }
    peer.resume_reading();
    let received = peer.received_past_filler();
    let params: Vec<_> = received.iter().map(|message| &message["params"]).collect();
    assert_eq!(params, [&report(&json!(1), 2), &report(&json!("1"), 2)]);
}

/// A report that has left can't be replaced: the next one is queued behind what waits by then, and
/// takes nothing else away.
#[test]
fn a_report_that_has_left_is_not_replaced() {
    let mut peer = Peer::start();
    let link = peer.client.link().clone();
    let publish = |version: i32| {
        let params = json!({"uri": "file:///A.java", "version": version, "diagnostics": []});
        link.notify("textDocument/publishDiagnostics", &params)
            .unwrap();
    };
    publish(1);
    assert_eq!(peer.one()["params"]["version"], 1);
    peer.block_output(MAX_QUEUED);
    publish(2);
    peer.resume_reading();
    let received = peer.received();
    assert_eq!(received.len(), MAX_QUEUED + 2);
    assert_eq!(received[MAX_QUEUED + 1]["params"]["version"], 2);
}

/// SPC-0260: a request whose caller stopped waiting is forgotten with the next one, so an answer to
/// it is one to no open request. The live request still gets its own.
#[test]
fn abandoned_requests_are_forgotten() {
    let mut peer = Peer::start();
    let link = peer.client.link().clone();
    let ask = || link.request("test/ask", &Value::Null).unwrap();
    drop(ask());
    let live = ask();
    let received = peer.received();
    let (abandoned, kept) = (received[0]["id"].clone(), received[1]["id"].clone());
    for (id, ignored) in [(abandoned, true), (kept, false)] {
        peer.answer(&id, true);
        let warnings = heard(|| peer.settle())
            .into_iter()
            .filter(|event| event.level == tracing::Level::WARN)
            .count();
        assert_eq!(warnings, usize::from(ignored), "{id}");
    }
    assert!(peer.read().is_empty());
    assert!(matches!(
        live.now_or_never(),
        Some(Ok(Ok(Value::Bool(true))))
    ));
}

/// A closed link takes nothing more, and everyone who waits for an answer learns that none comes.
/// What was queued can still be written.
#[test]
fn a_closed_link_refuses_everything() {
    let mut peer = Peer::start();
    let link = peer.client.link().clone();
    let asked = link.request("test/ask", &Value::Null).unwrap();
    link.close();
    assert!(matches!(asked.now_or_never(), Some(Err(_))));
    for method in ["test/note", "$/logTrace"] {
        assert!(
            matches!(
                link.notify(method, &Value::Null),
                Err(async_lsp::Error::ServiceStopped)
            ),
            "{method}"
        );
    }
    assert!(matches!(
        link.request("test/ask", &Value::Null),
        Err(async_lsp::Error::ServiceStopped)
    ));
    assert_eq!(peer.one()["method"], "test/ask");
}
