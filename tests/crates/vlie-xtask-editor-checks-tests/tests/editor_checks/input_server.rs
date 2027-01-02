// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_xtask_core::rpc::read_lsp_frame as read_message;
use vlie_xtask_editor_checks::editor_test::input_server::serve;

fn frame(message: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(message).unwrap();
    let mut framed = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    framed.extend(body);
    framed
}

/// The server's replies to `messages`, and what it reported.
fn converse(messages: &[Value]) -> (Vec<Value>, Option<Value>) {
    let mut seen = None;
    let input: Vec<u8> = messages.iter().flat_map(frame).collect();
    let mut output = Vec::new();
    serve(input.as_slice(), &mut output, |report| {
        seen = Some(report.clone());
        Ok(())
    })
    .unwrap();
    let mut replies = Vec::new();
    let mut rest = output.as_slice();
    while !rest.is_empty() {
        replies.push(read_message(&mut rest).unwrap().unwrap());
    }
    (replies, seen)
}

fn initialize(experimental: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
           "params": {"capabilities": {"experimental": experimental}}})
}

fn initialized() -> Value {
    json!({"jsonrpc": "2.0", "method": "initialized", "params": {}})
}

#[test]
fn asks_both_questions_and_reports_what_the_client_declared_and_answered() {
    let (replies, seen) = converse(&[
        initialize(&json!({"vlieInputRequest": true})),
        initialized(),
        json!({"jsonrpc": "2.0", "id": "input-0", "result": "Old"}),
        json!({"jsonrpc": "2.0", "id": "input-1", "result": null}),
    ]);
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(
        replies[0]["result"]["capabilities"]["experimental"]["vlie"]["protocol"],
        5
    );
    assert_eq!(replies[1]["method"], "vlie/inputRequest");
    assert_eq!(replies[1]["id"], "input-0");
    assert_eq!(replies[1]["params"]["default"], "Old");
    assert_eq!(replies[2]["id"], "input-1");
    assert_eq!(replies[2]["params"]["default"], "Dismissed");
    assert_eq!(replies.len(), 3);
    assert_eq!(
        seen.unwrap(),
        json!({"declared": true, "answers": ["Old", null]})
    );
}

#[test]
fn a_client_that_declares_nothing_is_reported_as_such() {
    let (_, seen) = converse(&[
        initialize(&Value::Null),
        initialized(),
        json!({"jsonrpc": "2.0", "id": "input-0", "result": "x"}),
    ]);
    assert_eq!(seen.unwrap()["declared"], Value::Null);
}

#[test]
fn an_error_reply_is_kept_whole_unlike_a_dismissal() {
    let error = json!({"jsonrpc": "2.0", "id": "input-0",
                       "error": {"code": -32601, "message": "no"}});
    let (_, seen) = converse(&[initialize(&json!({})), initialized(), error.clone()]);
    assert_eq!(seen.unwrap()["answers"], json!([error]));
}

#[test]
fn invalid_or_truncated_frames_fail_and_empty_input_ends_the_stream() {
    assert_eq!(read_message(&mut b"".as_slice()).unwrap(), None);
    for input in [
        "Content-Length: 2\r\n",
        "Content-Length: bad\r\n\r\n{}",
        "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
        "Content-Type: json\r\n\r\n{}",
        "Content-Length: 10\r\n\r\n{}",
        "Content-Length: 1\r\n\r\nx",
    ] {
        assert!(read_message(&mut input.as_bytes()).is_err(), "{input:?}");
    }
    assert_eq!(
        read_message(&mut b"content-length: 2\r\n\r\n{}".as_slice()).unwrap(),
        Some(json!({}))
    );
}

#[test]
fn only_the_outstanding_question_accepts_an_answer() {
    let answer = |id| json!({"id": id, "result": "answer"});
    let (replies, seen) = converse(&[
        answer("input-0"),
        initialize(&json!({"vlieInputRequest": true})),
        initialized(),
        initialized(),
        answer("input-1"),
        answer("input-0"),
        answer("input-0"),
        answer("input-1"),
        answer("input-2"),
        initialized(),
    ]);
    assert_eq!(replies.len(), 3);
    assert_eq!(seen.unwrap()["answers"], json!(["answer", "answer"]));
}

#[test]
fn report_sink_failure_is_returned() {
    let input: Vec<u8> = [
        initialize(&json!({})),
        initialized(),
        json!({"id": "input-0", "result": null}),
    ]
    .iter()
    .flat_map(frame)
    .collect();
    let failure = serve(input.as_slice(), Vec::new(), |_| {
        anyhow::bail!("report full")
    });
    assert_eq!(failure.unwrap_err().to_string(), "report full");
}

#[test]
fn questions_wait_for_the_handshake_and_malformed_replies_do_not_advance_it() {
    let answer = |id, result| json!({"id": id, "result": result});
    let (replies, seen) = converse(&[
        initialized(),
        answer("input-0", "unsolicited"),
        initialize(&json!({"vlieInputRequest": true})),
        initialize(&json!({"vlieInputRequest": false})),
        initialized(),
        json!({"id": "input-0"}),
        json!({"id": "input-0", "result": null, "error": {"code": -1}}),
        answer("input-0", "accepted"),
        answer("input-1", "done"),
    ]);
    assert_eq!(replies.len(), 3);
    assert_eq!(
        seen.unwrap(),
        json!({"declared": true, "answers": ["accepted", "done"]})
    );
}

#[test]
fn framing_and_output_failures_stop_the_conversation() {
    use std::io::{self, Write};
    struct BrokenWriter;
    impl Write for BrokenWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let malformed = b"Content-Length: 9000000000000\r\n\r\n{}";
    assert!(serve(malformed.as_slice(), Vec::new(), |_| Ok(())).is_err());
    let input = frame(&initialize(&json!({})));
    assert!(
        serve(input.as_slice(), BrokenWriter, |_| panic!(
            "initialization has no report"
        ))
        .is_err()
    );
}

#[test]
fn other_requests_are_answered_with_null_and_notifications_ignored() {
    let (replies, seen) = converse(&[
        json!({"jsonrpc": "2.0", "id": 9, "method": "workspace/configuration"}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
        json!({"jsonrpc": "2.0", "id": 10, "method": "never/read"}),
    ]);
    assert_eq!(
        replies,
        [json!({"jsonrpc": "2.0", "id": 9, "result": null})]
    );
    assert!(seen.is_none());
}
