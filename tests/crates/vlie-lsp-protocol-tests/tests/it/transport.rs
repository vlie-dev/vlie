// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a session ends, and what its client still gets.

use std::future::ready;
use std::io::ErrorKind;
use std::ops::ControlFlow;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gen_lsp_types::{LogTraceNotification, LogTraceParams, WorkspaceFoldersRequest};
use parking_lot::Mutex;
use serde_json::json;
use vlie_lsp_protocol::ServerError;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::transport::{FrameError, encode};

use crate::peer::{Broken, Echo, Mark, Peer, code};

/// How long a session that ends waits for its client to take the rest (SPC-0260).
const DRAIN: Duration = Duration::from_secs(2);

fn log(client: &Client, message: &str) -> async_lsp::Result<()> {
    client.notify::<LogTraceNotification>(LogTraceParams {
        message: message.to_owned(),
        verbose: None,
    })
}

/// REQ-9959: `exit` ends the session without an error, and the client still gets the answer to what
/// it sent before. What it sends behind `exit` is not read.
#[tokio::test]
async fn exit_ends_the_session_after_the_messages_before_it() {
    for exit in [
        json!({"jsonrpc": "2.0", "method": "exit"}),
        json!({"jsonrpc": "2.0", "method": "exit", "params": null}),
    ] {
        let mut peer = Peer::start();
        peer.mark(1);
        peer.request(1, "test/echo", "before");
        peer.send(&exit);
        peer.mark(2);
        let received = peer.received();
        assert!(
            matches!(peer.ended, Some(Ok(()))),
            "{exit}: {:?}",
            peer.ended
        );
        assert_eq!(*peer.handled.marks.lock(), [1], "{exit}");
        assert_eq!(peer.unread(), 1, "{exit}");
        assert_eq!(received.len(), 1, "{exit}: {received:?}");
        assert_eq!(received[0]["result"], "before", "{exit}");
    }
}

/// An `exit` with parameters is malformed (SPC-0260), so the messages behind it are still read.
#[tokio::test]
async fn an_exit_with_parameters_does_not_end_the_input() {
    let mut peer = Peer::start();
    peer.notify("exit", json!({"code": 1}));
    peer.request(1, "test/echo", "after");
    assert_eq!(peer.one()["result"], "after");
    assert!(peer.ended.is_none());
}

/// REQ-9959: a client that closes its stream between two messages has left without `exit`, which is
/// an error. What it asked before is answered.
#[tokio::test]
async fn a_client_that_leaves_without_exit_ends_the_session_with_an_error() {
    let mut peer = Peer::start();
    peer.request(1, "test/echo", "last");
    assert_eq!(peer.one()["result"], "last");
    peer.close_input();
    peer.settle();
    assert!(
        matches!(
            peer.ended,
            Some(Err(ServerError::Transport(async_lsp::Error::Eof)))
        ),
        "{:?}",
        peer.ended
    );
}

/// REQ-9810: after broken framing nobody can find the next message, so the session answers what
/// came before and ends with the reason.
#[tokio::test]
async fn broken_framing_ends_the_session_and_names_the_reason() {
    let long = format!("X: {}\r\n\r\n", "x".repeat(8 * 1024));
    for (bytes, reason) in [
        ("no field\r\n\r\n", FrameError::MalformedHeader),
        ("Content-Type: a\r\n\r\n", FrameError::InvalidLength),
        ("Content-Length: -1\r\n\r\n{}", FrameError::InvalidLength),
        ("Content-Length: 67108865\r\n\r\n", FrameError::BodyTooLarge),
        (long.as_str(), FrameError::HeaderTooLarge),
        ("Content-Length: 5\r\n\r\n{", FrameError::Truncated),
        ("Content-Le", FrameError::Truncated),
    ] {
        let mut peer = Peer::start();
        peer.request(1, "test/echo", "before");
        peer.send_bytes(bytes.as_bytes().to_vec());
        peer.close_input();
        assert_eq!(peer.one()["result"], "before", "{bytes:.40}");
        match &peer.ended {
            Some(Err(ServerError::Framing(error))) => assert_eq!(*error, reason, "{bytes:.40}"),
            other => panic!("{bytes:.40}: {other:?}"),
        }
    }
}

/// A body of exactly 64 MiB is inside the limit, so its header doesn't end the session.
#[test]
fn the_longest_body_is_waited_for() {
    let mut peer = Peer::start();
    peer.send_bytes(b"Content-Length: 67108864\r\n\r\n".to_vec());
    peer.settle();
    assert!(peer.ended.is_none(), "{:?}", peer.ended);
}

/// A message may arrive in any pieces, and several in one.
#[test]
fn messages_are_found_however_the_stream_is_cut() {
    let message = |id: i32| {
        let body = json!({"jsonrpc": "2.0", "id": id, "method": "test/echo", "params": id});
        encode(body.to_string().as_bytes())
    };
    let mut peer = Peer::start();
    for byte in message(1) {
        peer.send_bytes(vec![byte]);
    }
    assert_eq!(peer.one()["result"], 1);
    peer.send_bytes([message(2), message(3)].concat());
    let results: Vec<_> = peer
        .received()
        .iter()
        .map(|response| response["result"].clone())
        .collect();
    assert_eq!(results, [2, 3]);
}

/// A stream that fails is reported as it failed, not as a client that left.
#[tokio::test]
async fn a_failing_input_ends_the_session_with_its_error() {
    let mut peer = Peer::start();
    peer.break_input(ErrorKind::ConnectionReset);
    peer.settle();
    match &peer.ended {
        Some(Err(ServerError::Transport(async_lsp::Error::Io(error)))) => {
            assert_eq!(error.kind(), ErrorKind::ConnectionReset);
        }
        other => panic!("{other:?}"),
    }
}

/// A client that can't be written to has gone. The session ends at once, without the time it gives
/// a client that only reads slowly, so this test needs no runtime.
#[test]
fn a_failing_output_ends_the_session_at_once() {
    for (broken, kind) in [
        (Broken::Write(ErrorKind::BrokenPipe), ErrorKind::BrokenPipe),
        (Broken::Flush(ErrorKind::TimedOut), ErrorKind::TimedOut),
        (Broken::Full, ErrorKind::WriteZero),
    ] {
        let mut peer = Peer::start();
        peer.break_output(broken);
        peer.settle();
        assert!(peer.ended.is_none(), "nothing was written: {kind:?}");
        peer.request(1, "test/echo", 1);
        peer.settle();
        match &peer.ended {
            Some(Err(ServerError::Transport(async_lsp::Error::Io(error)))) => {
                assert_eq!(error.kind(), kind);
            }
            other => panic!("{kind:?}: {other:?}"),
        }
        assert!(log(&peer.client, "late").is_err(), "{kind:?}");
    }
}

/// REQ-9959: a session ends although its client reads nothing, whether the client says `exit` or
/// closes its input, and no later than the time it gives the client. Nothing can be sent meanwhile.
#[tokio::test(start_paused = true)]
async fn a_session_ends_although_its_client_does_not_read() {
    for exits in [true, false] {
        let mut peer = Peer::start();
        peer.block_output(2000);
        if exits {
            peer.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
        } else {
            peer.close_input();
        }
        peer.settle();
        assert!(peer.ended.is_none(), "exits: {exits}");
        assert!(log(&peer.client, "late").is_err(), "exits: {exits}");
        tokio::time::advance(DRAIN - Duration::from_millis(5)).await;
        peer.settle();
        assert!(peer.ended.is_none(), "exits: {exits}");
        tokio::time::advance(Duration::from_millis(10)).await;
        peer.settle();
        let ended = peer.ended.as_ref().expect("it ends");
        assert_eq!(ended.is_ok(), exits, "{ended:?}");
    }
}

/// REQ-9959: a client that reads after all gets what was queued before the end, and the session
/// doesn't wait any longer.
#[tokio::test(start_paused = true)]
async fn a_client_gets_the_rest_when_it_reads_before_the_time_is_over() {
    let mut peer = Peer::start();
    peer.block_output(3);
    log(&peer.client, "last").unwrap();
    peer.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    peer.settle();
    assert!(peer.ended.is_none());
    peer.resume_reading();
    let received = peer.received();
    assert!(matches!(peer.ended, Some(Ok(()))), "{:?}", peer.ended);
    assert_eq!(received.len(), 5, "{received:?}");
    assert_eq!(received[4]["params"]["message"], "last");
}

/// A session that is dropped while it runs, as on a shared runtime, ends for everyone who holds its
/// client: a send fails, and a request that waits for its answer fails too.
#[test]
fn a_dropped_session_closes_its_client() {
    let mut peer = Peer::start();
    let client = peer.client.clone();
    let mut asked = Box::pin(client.request::<WorkspaceFoldersRequest>(()));
    assert!(futures::FutureExt::now_or_never(&mut asked).is_none());
    assert_eq!(peer.one()["method"], "workspace/workspaceFolders");
    assert!(log(&peer.client, "early").is_ok());
    peer.abandon();
    assert!(matches!(
        log(&peer.client, "late"),
        Err(async_lsp::Error::ServiceStopped)
    ));
    assert!(matches!(
        futures::FutureExt::now_or_never(asked),
        Some(Err(async_lsp::Error::ServiceStopped))
    ));
}

/// A session that never ran closes its client as one that did.
#[test]
fn a_session_that_never_ran_closes_its_client() {
    let (session, client) = vlie_lsp_protocol::transport::Session::new(|client| {
        vlie_lsp_protocol::router::Router::new((), client.filter().clone())
    });
    assert!(log(&client, "queued").is_ok());
    drop(session);
    assert!(log(&client, "late").is_err());
}

/// The server's own events reach their handler between the client's messages, and a handler can end
/// the session with an error.
#[tokio::test]
async fn an_event_is_handled_and_can_end_the_session() {
    struct Fail(bool);
    let mut peer = Peer::route(|client, router| {
        let client = client.clone();
        router.event::<Fail>(move |(), Fail(fails)| {
            log(&client, "handled").unwrap();
            if fails {
                ControlFlow::Break(Err(async_lsp::Error::Protocol("stop".to_owned())))
            } else {
                ControlFlow::Continue(())
            }
        });
    });
    peer.client.emit(Fail(false)).unwrap();
    assert_eq!(peer.one()["params"]["message"], "handled");
    assert!(peer.ended.is_none());
    peer.client.emit(Fail(true)).unwrap();
    assert_eq!(peer.one()["params"]["message"], "handled");
    assert!(
        matches!(
            peer.ended,
            Some(Err(ServerError::Transport(async_lsp::Error::Protocol(_))))
        ),
        "{:?}",
        peer.ended
    );
    assert!(peer.client.emit(Fail(false)).is_err());
}

/// SPC-0260: what a message causes is written before the next message is handled, so the client
/// sees the effects of its messages one by one.
#[test]
fn the_effects_of_a_message_are_written_before_the_next_is_handled() {
    type Count = Box<dyn Fn() -> usize + Send + Sync>;
    let written = Arc::new(Mutex::new(Vec::new()));
    let taken = Arc::new(OnceLock::<Count>::new());
    let (seen, count) = (written.clone(), taken.clone());
    let mut peer = Peer::route(|client, router| {
        let client = client.clone();
        router.notification::<Mark>(move |(), mark| {
            seen.lock().push(count.get().unwrap()());
            log(&client, &mark.to_string()).unwrap();
            ControlFlow::Continue(())
        });
    });
    assert!(taken.set(Box::new(peer.taken_counter())).is_ok());
    for mark in [1, 2, 3] {
        peer.mark(mark);
    }
    let messages = peer.received();
    let frame = encode(messages[0].to_string().as_bytes()).len();
    assert_eq!(*written.lock(), [0, frame, 2 * frame]);
}

/// REQ-9810: a request that waits for nothing is answered with the error its handler gives.
#[test]
fn an_error_of_a_handler_is_its_response() {
    let mut peer = Peer::route(|_, router| {
        router.request::<Echo, _>(|(), _| {
            ready(Err(async_lsp::ResponseError::new_with_data(
                async_lsp::ErrorCode::REQUEST_FAILED,
                "no",
                json!({"why": 1}),
            )))
        });
    });
    peer.request("a", "test/echo", 1);
    let response = peer.one();
    assert_eq!(code(&response), -32803);
    assert_eq!(
        response,
        json!({"jsonrpc": "2.0", "id": "a", "error": {
            "code": -32803, "message": "no", "data": {"why": 1}
        }})
    );
}
