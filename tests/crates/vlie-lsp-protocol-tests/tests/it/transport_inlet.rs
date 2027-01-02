// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the session takes from its client: which messages are refused, when each reaches the
//! handlers, and how far the session reads ahead.

use async_lsp::ErrorCode;
use futures::FutureExt as _;
use gen_lsp_types::{InitializeRequest, WorkspaceFoldersRequest};
use serde_json::{Value, json};
use vlie_lsp_protocol::transport::encode;

use crate::peer::{Echo, Peer, code};

// The limits SPC-0260 names.
const MAX_IN_FLIGHT: usize = 1024;
const MAX_READ_AHEAD: usize = 256;
const MAX_READ_AHEAD_BYTES: usize = 16 * 1024 * 1024;
const MAX_QUEUED: usize = 1024;

const CANCELLED: i64 = ErrorCode::REQUEST_CANCELLED.0 as i64;
const INVALID: i64 = ErrorCode::INVALID_REQUEST.0 as i64;

/// The IDs and the error codes of `responses`.
fn refusals(responses: &[Value]) -> Vec<(Value, i64)> {
    responses
        .iter()
        .map(|response| (response["id"].clone(), code(response)))
        .collect()
}

/// REQ-9810: a message that is framed well but can't be taken is answered, with the ID of the
/// request when that can be read, and the session goes on.
#[test]
fn a_message_that_cannot_be_taken_is_answered() {
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    let request = |id: &str, params: &str| {
        format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"test/echo","params":{params}}}"#)
    };
    let (parse, invalid) = (i64::from(ErrorCode::PARSE_ERROR.0), INVALID);
    for (body, id, expected) in [
        ("{".to_owned(), Value::Null, parse),
        (String::new(), Value::Null, parse),
        ("[]".to_owned(), Value::Null, invalid),
        ("1".to_owned(), Value::Null, invalid),
        ("{}".to_owned(), Value::Null, invalid),
        (
            r#"{"id":3,"method":"test/echo"}"#.to_owned(),
            json!(3),
            invalid,
        ),
        (
            r#"{"jsonrpc":"1.0","id":"a","method":"test/echo"}"#.to_owned(),
            json!("a"),
            invalid,
        ),
        (
            r#"{"jsonrpc":"2.0","id":4,"id":4,"method":"test/echo"}"#.to_owned(),
            Value::Null,
            invalid,
        ),
        (
            r#"{"jsonrpc":"2.0","id":5,"method":1}"#.to_owned(),
            json!(5),
            invalid,
        ),
        (request("true", "1"), Value::Null, invalid),
        (
            request("2147483648", "1"),
            json!(2_147_483_648_u32),
            invalid,
        ),
        // The envelope reads these, and only decoding the whole message shows the fault.
        (request("6", &deep), json!(6), invalid),
        (request("7", "1e999"), json!(7), invalid),
        (request("8", r#""\ud800""#), json!(8), invalid),
        (
            format!(r#"{{"jsonrpc":"2.0","method":"test/mark","params":{deep}}}"#),
            Value::Null,
            invalid,
        ),
    ] {
        let mut peer = Peer::start();
        peer.send_body(body.as_bytes());
        peer.request(100, "test/echo", "next");
        let responses = peer.received();
        assert_eq!(responses.len(), 2, "{body:.60}: {responses:?}");
        assert_eq!(
            refusals(&responses[..1]),
            [(id, expected)],
            "{body:.60}: {responses:?}"
        );
        assert_eq!(responses[1]["result"], "next", "{body:.60}");
    }
}

/// REQ-9810: UTF-8 is the protocol's only encoding, by the bytes and by what the header declares.
#[test]
fn a_message_in_another_encoding_is_answered() {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "test/echo", "params": "é"}).to_string();
    let typed = |charset: &str| {
        format!(
            "Content-Length: {}\r\nContent-Type: application/vscode-jsonrpc; charset={charset}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    };
    let mut peer = Peer::start();
    for (bytes, readable) in [
        (encode(b"\"\xff\""), false),
        (typed("latin1"), false),
        (typed("utf-8"), true),
        (typed("utf8"), true),
    ] {
        peer.send_bytes(bytes);
        let response = peer.one();
        if readable {
            assert_eq!(response["result"], "é");
        } else {
            let expected = i64::from(ErrorCode::PARSE_ERROR.0);
            assert_eq!(refusals(&[response]), [(Value::Null, expected)]);
        }
    }
}

/// A payload may nest and hold every kind of value, as long as it can be decoded.
#[test]
fn a_payload_reaches_its_handler_unchanged() {
    let mut nested = json!([null, true, false, -1, 1.5, u64::MAX, "é\n\"", {"a": {}}]);
    for _ in 0..100 {
        nested = json!([nested]);
    }
    let mut peer = Peer::start();
    peer.request(1, "test/echo", nested.clone());
    assert_eq!(peer.one()["result"], nested);
}

/// REQ-9810: an answer that is no valid response ends the server's request at once, and one to no
/// open request changes nothing.
#[test]
fn an_invalid_answer_ends_the_request_of_the_server() {
    for (answer, refused) in [
        (json!({"jsonrpc": "2.0"}), true),
        (
            json!({"jsonrpc": "2.0", "result": 1, "error": {"code": 1, "message": "m"}}),
            true,
        ),
        (json!({"result": null}), true),
        (
            json!({"jsonrpc": "2.0", "error": {"code": 1, "message": "m"}}),
            false,
        ),
    ] {
        let mut peer = Peer::start();
        peer.request(1, "test/ask", Value::Null);
        let asked = peer.one();
        peer.answer(&json!(77), Value::Null);
        peer.answer(&json!("0"), Value::Null);
        assert!(peer.received().is_empty(), "{answer}");
        let mut answer = answer;
        answer["id"] = asked["id"].clone();
        peer.send(&answer);
        let mut received = peer.received();
        assert_eq!(received.pop().unwrap()["id"], 1, "{answer}");
        let expected: &[_] = if refused {
            &[(Value::Null, INVALID)]
        } else {
            &[]
        };
        assert_eq!(refusals(&received), expected, "{answer}");
    }
}

/// A result or an error object whose payload can't be decoded is an invalid answer too. The caller
/// is told, and so is the client.
#[test]
fn an_undecodable_answer_fails_the_call_it_answers() {
    for outcome in [
        r#""result":1e999"#,
        r#""error":{"code":1,"message":"m","data":1e999}"#,
    ] {
        let mut peer = Peer::start();
        let client = peer.client.clone();
        let mut call = Box::pin(client.request::<WorkspaceFoldersRequest>(()));
        assert!((&mut call).now_or_never().is_none());
        let id = peer.one()["id"].clone();
        peer.send_body(format!(r#"{{"jsonrpc":"2.0","id":{id},{outcome}}}"#).as_bytes());
        assert_eq!(refusals(&peer.received()), [(Value::Null, INVALID)]);
        match call.now_or_never() {
            Some(Err(async_lsp::Error::Response(error))) => {
                assert_eq!(i64::from(error.code.0), INVALID, "{outcome}");
            }
            other => panic!("{outcome}: {other:?}"),
        }
    }
}

/// The first answer to a request counts. A second one is an answer to no open request, whether the
/// first has been handled or only read.
#[test]
fn only_the_first_answer_to_a_request_counts() {
    let mut peer = Peer::start();
    let client = peer.client.clone();
    let mut call = Box::pin(client.request::<WorkspaceFoldersRequest>(()));
    assert!((&mut call).now_or_never().is_none());
    let id = peer.one()["id"].clone();
    peer.answer(&id, json!([{"uri": "file:///first", "name": "first"}]));
    peer.answer(&id, Value::Null);
    assert!(peer.received().is_empty());
    let folders = call.now_or_never().unwrap().unwrap().unwrap();
    assert_eq!(folders[0].name, "first");
    peer.answer(&id, Value::Null);
    assert!(peer.received().is_empty());
    assert!(peer.ended.is_none());
}

/// REQ-9810: a report that a message couldn't be read gets no answer, also one that can't be
/// decoded as a whole, so two peers never report each other's reports.
#[test]
fn a_report_of_the_client_is_not_answered() {
    let mut peer = Peer::start();
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    for extra in ["1", "1e999", &deep] {
        let report = format!(
            r#"{{"jsonrpc":"2.0","id":null,"error":{{"code":1,"message":"m"}},"extra":{extra}}}"#
        );
        peer.send_body(report.as_bytes());
        peer.request(1, "test/text", 1);
        assert_eq!(peer.one()["id"], 1, "{extra:.20}");
    }
}

/// An invalid message that arrives while the client doesn't read is answered in its turn, once the
/// client reads again.
#[test]
fn a_refusal_waits_while_the_output_is_at_its_limit() {
    let mut peer = Peer::start();
    peer.block_output(MAX_QUEUED);
    peer.send_body(b"[]");
    peer.request(1, "test/echo", "behind");
    peer.settle();
    assert_eq!(peer.unread(), 0, "both are read");
    peer.resume_reading();
    let received = peer.received();
    assert_eq!(received.len(), MAX_QUEUED + 3);
    let tail = &received[MAX_QUEUED + 1..];
    assert_eq!(code(&tail[0]), INVALID);
    assert_eq!(tail[1]["result"], "behind");
}

/// SPC-0260: the session reads 256 messages ahead of its handlers and no further. When they can go
/// on, it reads the rest, and every message is handled in the order it came.
#[test]
fn the_session_reads_a_bounded_number_of_messages_ahead() {
    let mut peer = Peer::start();
    peer.block_output(MAX_QUEUED);
    let marks: Vec<i64> = (0..300).collect();
    for mark in &marks {
        peer.mark(*mark);
    }
    peer.settle();
    assert_eq!(peer.unread(), marks.len() - MAX_READ_AHEAD);
    assert!(peer.handled.marks.lock().is_empty());
    peer.resume_reading();
    peer.settle();
    assert_eq!(peer.unread(), 0);
    assert_eq!(*peer.handled.marks.lock(), marks);
}

/// SPC-0260: 16 MiB of waiting messages stop the reading too. One byte less lets one more message
/// in.
#[test]
fn the_session_reads_a_bounded_number_of_bytes_ahead() {
    const PARTS: usize = 4;
    let body = |size: usize| {
        let empty = json!({"jsonrpc": "2.0", "id": 1, "method": "test/missing", "params": [""]});
        let padding = "x".repeat(size - empty.to_string().len());
        let message =
            json!({"jsonrpc": "2.0", "id": 1, "method": "test/missing", "params": [padding]});
        message.to_string()
    };
    for (missing, taken) in [(0, PARTS), (1, PARTS + 1)] {
        let mut peer = Peer::start();
        peer.block_output(MAX_QUEUED);
        for part in 0..PARTS {
            let short = if part == 0 { missing } else { 0 };
            let body = body(MAX_READ_AHEAD_BYTES / PARTS - short);
            assert_eq!(body.len(), MAX_READ_AHEAD_BYTES / PARTS - short);
            peer.send_body(body.as_bytes());
        }
        peer.mark(1);
        peer.mark(2);
        peer.settle();
        let sent = PARTS + 2;
        assert_eq!(
            sent - peer.unread(),
            taken,
            "{missing} bytes below the limit"
        );
    }
}

/// REQ-1299, SPC-0260: at the limit of requests in flight the next one waits, and what is behind it
/// too. A cancellation passes them all: it ends a request that runs, which lets the next one run,
/// and one that waits.
#[test]
fn cancellation_passes_the_requests_that_wait() {
    let mut peer = Peer::start();
    for id in 0..=MAX_IN_FLIGHT {
        peer.request(id, "test/hold", Value::Null);
    }
    peer.mark(1);
    peer.request(5000, "test/text", 1);
    peer.cancel(5000);
    let cancelled = peer.received();
    assert_eq!(refusals(&cancelled), [(json!(5000), CANCELLED)]);
    assert_eq!(peer.handled.running(), MAX_IN_FLIGHT);
    assert!(
        peer.handled.marks.lock().is_empty(),
        "the mark passed a request before it"
    );

    peer.cancel(7);
    let cancelled = peer.received();
    assert_eq!(refusals(&cancelled), [(json!(7), CANCELLED)]);
    assert_eq!(*peer.handled.marks.lock(), [1]);
    assert_eq!(peer.handled.running(), MAX_IN_FLIGHT);

    peer.handled.release.notify_waiters();
    let answered = peer.received();
    assert!(answered.iter().all(|answer| answer["result"].is_null()));
    let mut ids: Vec<_> = answered
        .iter()
        .map(|answer| answer["id"].as_u64().unwrap())
        .collect();
    ids.sort_unstable();
    let expected: Vec<u64> = (0..=MAX_IN_FLIGHT as u64).filter(|id| *id != 7).collect();
    assert_eq!(ids, expected);
}

/// SPC-0260: notifications are no requests, so the limit of requests in flight doesn't hold one
/// back that comes before the request that waits.
#[test]
fn a_notification_is_handled_at_the_limit_of_requests() {
    let mut peer = Peer::start();
    for id in 0..MAX_IN_FLIGHT {
        peer.request(id, "test/hold", Value::Null);
    }
    peer.mark(1);
    peer.settle();
    assert_eq!(peer.handled.running(), MAX_IN_FLIGHT);
    assert_eq!(*peer.handled.marks.lock(), [1]);
}

/// REQ-1299: a client that doesn't read can still cancel what waits, and gets each answer once it
/// reads, in the place of the request it cancelled.
#[test]
fn cancellation_reaches_a_request_behind_blocked_output() {
    let mut peer = Peer::start();
    peer.request(1, "test/hold", Value::Null);
    peer.settle();
    peer.block_output(MAX_QUEUED);
    peer.request(4, "test/text", 1);
    peer.mark(1);
    peer.cancel(1);
    peer.cancel(4);
    peer.settle();
    assert_eq!(peer.handled.running(), 0);
    assert!(peer.handled.marks.lock().is_empty());
    peer.resume_reading();
    let answers = peer.received_past_filler();
    assert_eq!(
        refusals(&answers),
        [(json!(1), CANCELLED), (json!(4), CANCELLED)]
    );
    assert_eq!(*peer.handled.marks.lock(), [1]);
}

/// REQ-1299: only an object with a string or integer ID cancels, and only the request whose ID is
/// of that type and value.
#[test]
fn a_cancellation_names_one_request_exactly() {
    for (params, cancels) in [
        (json!({"id": 1}), true),
        (json!({"id": 1, "extra": true}), true),
        (json!({"id": "1"}), false),
        (json!({"id": 2}), false),
        (json!({"id": 1.0}), false),
        (json!({"id": null}), false),
        (json!({}), false),
        (json!([1]), false),
        (Value::Null, false),
    ] {
        for runs in [true, false] {
            let mut peer = Peer::start();
            peer.request(1, "test/hold", Value::Null);
            if runs {
                peer.settle();
            }
            peer.notify("$/cancelRequest", params.clone());
            peer.request(3, "test/echo", "next");
            let mut received = peer.received();
            assert_eq!(received.len(), 1 + usize::from(cancels), "{params}");
            received.retain(|answer| answer["id"] == 1);
            let expected: &[_] = if cancels {
                &[(json!(1), CANCELLED)]
            } else {
                &[]
            };
            assert_eq!(refusals(&received), expected, "{params}, runs: {runs}");
            let left = usize::from(!cancels);
            assert_eq!(peer.handled.running(), left, "{params}, runs: {runs}");
        }
    }
}

/// `initialize` and `shutdown` can't be cancelled, also while they wait (SPC-0260), because the
/// lifecycle depends on how they end.
#[test]
fn a_waiting_lifecycle_request_is_not_cancelled() {
    let mut peer = Peer::start();
    peer.block_output(MAX_QUEUED);
    for (id, method) in [(1, "initialize"), (2, "shutdown"), (3, "test/echo")] {
        peer.request(id, method, Value::Null);
        peer.cancel(id);
    }
    peer.settle();
    peer.resume_reading();
    let answers = peer.received_past_filler();
    // No handler is registered for the two, so reaching the router shows in the error.
    let missing = i64::from(ErrorCode::METHOD_NOT_FOUND.0);
    assert_eq!(
        refusals(&answers),
        [
            (json!(1), missing),
            (json!(2), missing),
            (json!(3), CANCELLED)
        ]
    );
}

/// A running `initialize` isn't cancelled either, and keeps its one answer.
#[test]
fn a_running_lifecycle_request_is_not_cancelled() {
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let released = release.clone();
    let mut peer = Peer::route(|_, router| {
        router.request::<InitializeRequest, _>(move |(), _| {
            let released = released.clone();
            async move {
                released.notified().await;
                Ok(gen_lsp_types::InitializeResult::default())
            }
        });
    });
    peer.request(
        1,
        "initialize",
        json!({"processId": null, "capabilities": {}}),
    );
    peer.cancel(1);
    assert!(peer.received().is_empty());
    release.notify_waiters();
    assert!(peer.one()["result"].is_object());
}

/// SPC-0260: a request that waits for the client's answer gets it although the requests before the
/// answer are past the limit, and after everything the client sent before it. A client that sends
/// only requests instead is refused, one request for each message it still has to say.
#[test]
fn a_client_answer_is_reached_past_the_limit_and_in_order() {
    let mut peer = Peer::start();
    peer.request(0, "test/ask", Value::Null);
    let asked = peer.one();
    assert_eq!(asked["method"], "workspace/workspaceFolders");
    // With the one that asks, the last of these fills the room to read ahead.
    for id in 1..MAX_IN_FLIGHT + MAX_READ_AHEAD - 1 {
        peer.request(id, "test/hold", Value::Null);
    }
    assert!(peer.received().is_empty(), "there is room for an answer");
    peer.request(2000, "test/hold", Value::Null);
    let failed = i64::from(ErrorCode::REQUEST_FAILED.0);
    assert_eq!(refusals(&peer.received()), [(json!(MAX_IN_FLIGHT), failed)]);

    peer.mark(1);
    peer.mark(2);
    peer.answer(&asked["id"], Value::Null);
    peer.mark(3);
    let mut received = peer.received();
    let place = received.iter().position(|answer| answer["id"] == 0);
    let answer = received.remove(place.expect("the call is answered"));
    assert!(
        received.iter().all(|refused| code(refused) == failed),
        "{received:?}"
    );
    let marks = answer["result"].as_array().unwrap();
    assert!(marks.starts_with(&[json!(1), json!(2)]), "{answer}");
}

/// SPC-0260: when no request of the server waits for the client, the requests past the limit only
/// wait. None is refused.
#[test]
fn requests_past_the_limit_are_not_refused_without_need() {
    let mut peer = Peer::start();
    // Nobody waits for this one any more.
    drop(
        peer.client
            .link()
            .request("test/ask", &Value::Null)
            .unwrap(),
    );
    assert_eq!(peer.one()["method"], "test/ask");
    for id in 0..MAX_IN_FLIGHT + MAX_READ_AHEAD + 10 {
        peer.request(id, "test/hold", Value::Null);
    }
    assert!(peer.received().is_empty());
    assert_eq!(peer.handled.running(), MAX_IN_FLIGHT);
    assert_eq!(peer.unread(), 10);
    peer.handled.release.notify_waiters();
    assert_eq!(peer.received().len(), MAX_IN_FLIGHT);
    assert_eq!(peer.unread(), 0);
}

/// SPC-0260: a client that sends without a pause messages that take no room, such as cancellations,
/// doesn't keep the session from its other work: after 256 steps of reading the answer leaves.
#[test]
fn an_answer_leaves_during_a_flood_of_cancellations() {
    let mut peer = Peer::route(|_, router| {
        router.request::<Echo, _>(|(), params| std::future::ready(Ok(params)));
    });
    peer.request(1, "test/echo", "answer");
    for _ in 0..MAX_READ_AHEAD * 16 {
        peer.cancel(2);
    }
    assert!(peer.step(), "the session goes on reading by itself");
    let received = peer.read();
    assert_eq!(received.len(), 1, "{received:?}");
    assert_eq!(received[0]["result"], "answer");
    assert!(peer.unread() >= MAX_READ_AHEAD * 15, "{}", peer.unread());
    peer.settle();
    assert_eq!(peer.unread(), 0);
}
