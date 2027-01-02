// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::{
    Exit, InFlight, Response, ServerProcess, WaitError, file_uri,
};

use super::pipe::{client, client_with};

const SOON: Duration = Duration::from_secs(5);

fn why(error: &anyhow::Error) -> Option<WaitError> {
    error.downcast_ref::<WaitError>().copied()
}

#[test]
fn a_request_carries_the_next_id_and_its_params() {
    let (mut client, server) = client();
    for id in [1, 2] {
        assert_eq!(client.send_request("m", json!({"a": id})).unwrap(), id);
        assert_eq!(
            server.heard(),
            json!({"jsonrpc": "2.0", "id": id, "method": "m", "params": {"a": id}})
        );
    }
    client.notify("n", json!([])).unwrap();
    assert_eq!(
        server.heard(),
        json!({"jsonrpc": "2.0", "method": "n", "params": []})
    );
}

#[test]
fn a_response_is_its_error_object_else_its_result_else_null() {
    for (reply, expected) in [
        (json!({"result": 3}), Ok(json!(3))),
        (json!({}), Ok(Value::Null)),
        (
            json!({"error": {"code": 1}, "result": 3}),
            Err(json!({"code": 1})),
        ),
    ] {
        let (mut client, server) = client();
        let id = client.send_request("m", Value::Null).unwrap();
        let mut message = reply.clone();
        message["id"] = json!(id);
        server.say(&message);
        let response = client.wait_response(id, SOON).unwrap();
        assert_eq!(response.result, expected, "reply: {reply}");
        assert!(response.sent <= response.first, "reply: {reply}");
    }
}

#[test]
fn latency_runs_to_the_first_byte_and_never_below_zero() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    for (sent, first, last, latency, whole) in [(0, 3, 9, 3, 9), (2, 2, 2, 0, 0), (9, 3, 5, 0, 0)] {
        let response = Response {
            result: Ok(Value::Null),
            sent: at(sent),
            first: at(first),
            last: at(last),
        };
        let took = (response.latency(), response.to_last_byte());
        let expected = (Duration::from_millis(latency), Duration::from_millis(whole));
        assert_eq!(took, expected, "sent {sent}, first {first}, last {last}");
    }
}

#[test]
fn a_wait_ends_as_a_timeout_while_the_server_says_nothing() {
    let (mut client, _server) = client();
    let id = client.send_request("m", Value::Null).unwrap();
    let error = client.wait_response(id, Duration::ZERO).unwrap_err();
    assert_eq!(why(&error), Some(WaitError::Timeout));
    assert_eq!(client.ended(), None);
}

#[test]
fn a_response_to_a_request_never_sent_is_an_error() {
    let (mut client, server) = client();
    server.say(&json!({"id": 9, "result": 1}));
    let error = client.wait_response(9, SOON).unwrap_err();
    assert_eq!(why(&error), None);
}

#[test]
fn an_answer_that_arrived_before_the_server_left_is_still_returned() {
    let (mut client, server) = client();
    let id = client.send_request("m", Value::Null).unwrap();
    server.say(&json!({"id": id, "result": "kept"}));
    server.say(&json!({"method": "last"}));
    drop(server);
    let error = client.wait_notification(SOON, |_| false).unwrap_err();
    assert_eq!(why(&error), Some(WaitError::Exited));
    assert_eq!(client.ended(), Some(WaitError::Exited));
    let response = client.wait_response(id, SOON).unwrap();
    assert_eq!(response.result, Ok(json!("kept")));
    let after = client.notify("n", Value::Null).unwrap_err();
    assert_eq!(why(&after), Some(WaitError::Exited));
}

#[test]
fn a_notification_passed_over_is_found_later_and_taken_once() {
    let (mut client, server) = client();
    for n in [1, 2, 3] {
        server.say(&json!({"method": "p", "params": n}));
    }
    let take = |client: &mut vlie_bench_harness::lsp_client::Client, n: u64| {
        client.wait_notification(SOON, |m| m["params"] == n)
    };
    assert_eq!(take(&mut client, 3).unwrap().value["params"], 3);
    assert_eq!(take(&mut client, 1).unwrap().value["params"], 1);
    let left: Vec<Value> = client
        .notifications()
        .iter()
        .map(|m| m.value["params"].clone())
        .collect();
    assert_eq!(left, [json!(2)]);
    assert_eq!(client.notifications().len(), 1, "reading removes nothing");
    client.clear_notifications();
    assert!(client.notifications().is_empty());
}

#[test]
fn a_server_request_gets_the_responders_result_under_its_own_id() {
    for id in [json!(7), json!("seven")] {
        let (mut client, server) = client_with(Box::new(|request| json!(request["method"])));
        server.say(&json!({"id": id, "method": "workspace/configuration"}));
        client
            .wait_notification(SOON, |m| m["method"] == "workspace/configuration")
            .unwrap();
        assert_eq!(
            server.heard(),
            json!({"jsonrpc": "2.0", "id": id, "result": "workspace/configuration"}),
            "id: {id}"
        );
    }
}

#[test]
fn a_notification_is_kept_and_not_replied_to() {
    let (mut client, server) = client();
    server.say(&json!({"method": "window/logMessage"}));
    client.wait_notification(SOON, |_| true).unwrap();
    client.notify("after", Value::Null).unwrap();
    assert_eq!(server.heard()["method"], "after");
    assert!(server.heard_nothing());
}

#[test]
fn cancelling_names_the_request() {
    let (mut client, server) = client();
    client.cancel(41).unwrap();
    assert_eq!(
        server.heard(),
        json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 41}})
    );
}

#[test]
fn document_versions_start_at_one_advance_by_change_and_end_at_close() {
    let (mut client, server) = client();
    assert_eq!(client.version("file:///a"), None);
    client.open("file:///a", "java", "x").unwrap();
    client.open("file:///b", "kotlin", "y").unwrap();
    assert_eq!(
        server.heard()["params"]["textDocument"]["languageId"],
        "java"
    );
    server.heard();
    client.change("file:///a", json!([{"text": "z"}])).unwrap();
    assert_eq!(
        server.heard()["params"],
        json!({"textDocument": {"uri": "file:///a", "version": 2},
            "contentChanges": [{"text": "z"}]})
    );
    assert_eq!(client.version("file:///a"), Some(2));
    assert_eq!(client.version("file:///b"), Some(1));
    client.close("file:///a").unwrap();
    assert_eq!(server.heard()["method"], "textDocument/didClose");
    assert_eq!(client.open_documents(), ["file:///b"]);
    assert!(client.change("file:///a", json!([])).is_err());
}

#[test]
fn a_client_over_streams_has_no_process() {
    let (mut client, _server) = client();
    assert_eq!((client.pid(), client.started()), (None, None));
    assert!(!client.exited());
}

#[test]
fn a_trace_holds_every_message_with_its_direction_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.jsonl");
    let (mut client, server) = client();
    client.notify("before", Value::Null).unwrap();
    client.trace_to(&path).unwrap();
    server.say(&json!({"id": 1, "method": "ask"}));
    client.wait_notification(SOON, |_| true).unwrap();
    client.notify("after", Value::Null).unwrap();
    drop(client);
    let lines: Vec<(String, String)> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| {
            let line: Value = serde_json::from_str(line).unwrap();
            (
                line["dir"].as_str().unwrap().to_owned(),
                line["message"]["method"]
                    .as_str()
                    .unwrap_or("reply")
                    .to_owned(),
            )
        })
        .collect();
    let expected = [("in", "ask"), ("out", "reply"), ("out", "after")];
    let expected = expected.map(|(d, m)| (d.to_owned(), m.to_owned()));
    assert_eq!(lines, expected);
}

#[test]
fn a_harvest_keeps_what_is_unanswered_and_drain_waits_for_it() {
    let (mut client, server) = client();
    let mut flight = InFlight::new(SOON);
    flight.send(&mut client, "a", Value::Null, "a").unwrap();
    flight.send(&mut client, "b", Value::Null, "b").unwrap();
    assert!(flight.harvest(&mut client).is_empty());
    server.say(&json!({"id": 2, "result": 2}));
    server.say(&json!({"id": 1, "result": 1}));
    let done = flight.drain(&mut client);
    let done: Vec<(&str, Value)> = done
        .into_iter()
        .map(|(tag, answer)| (tag, answer.unwrap().result.unwrap()))
        .collect();
    assert_eq!(done, [("a", json!(1)), ("b", json!(2))]);
    assert!(flight.drain(&mut client).is_empty());
}

#[test]
fn a_drain_gives_each_request_past_its_deadline_a_timeout() {
    let (mut client, _server) = client();
    let mut flight = InFlight::new(Duration::ZERO);
    flight.send(&mut client, "a", Value::Null, 1).unwrap();
    let (tag, answer) = flight.drain(&mut client).pop().unwrap();
    assert_eq!(tag, 1);
    assert_eq!(why(&answer.unwrap_err()), Some(WaitError::Timeout));
}

/// A server process that answers `exit` from a script, then keeps running.
struct Process {
    answers: Vec<(Duration, Option<Exit>)>,
    started: Instant,
}

impl Process {
    fn new(answers: Vec<(Duration, Option<Exit>)>) -> Self {
        Self {
            answers,
            started: Instant::now(),
        }
    }
}

impl ServerProcess for Process {
    fn id(&self) -> u32 {
        4242
    }

    fn started(&self) -> Instant {
        self.started
    }

    fn exit(&mut self) -> io::Result<Option<Exit>> {
        if self.answers.is_empty() {
            return Ok(None);
        }
        let (delay, exit) = self.answers.remove(0);
        std::thread::sleep(delay);
        Ok(exit)
    }
}

fn exit(success: bool) -> Option<Exit> {
    Some(Exit {
        success,
        status: "exit status: 7".to_owned(),
    })
}

#[test]
fn a_client_with_a_server_has_its_id_start_and_exit() {
    let process = Process::new(vec![(Duration::ZERO, None), (Duration::ZERO, exit(true))]);
    let started = process.started;
    let mut client = client().0.with_server(process);
    assert_eq!(client.pid(), Some(4242));
    assert_eq!(client.started(), Some(started));
    assert!(!client.exited());
    assert!(client.exited());
}

/// A client whose server answers `shutdown` and whose process is `process`.
fn shut_down(process: Process, timeout: Duration) -> anyhow::Result<()> {
    let (client, server) = client();
    server.say(&json!({"id": 1, "result": null}));
    let result = client.with_server(process).finish_checked(timeout);
    assert_eq!(server.heard()["method"], "shutdown");
    assert_eq!(server.heard()["method"], "exit");
    result
}

#[test]
fn a_checked_finish_needs_a_successful_exit() {
    shut_down(Process::new(vec![(Duration::ZERO, exit(true))]), SOON).unwrap();
    let error = shut_down(Process::new(vec![(Duration::ZERO, exit(false))]), SOON).unwrap_err();
    assert!(error.to_string().contains("exit status: 7"), "{error}");
    let running = shut_down(Process::new(Vec::new()), Duration::from_millis(30));
    assert!(running.unwrap_err().to_string().contains("did not exit"));
}

/// The process is looked at once more after the limit has passed, so one that
/// exits during the last pause isn't reported as still running.
#[test]
fn a_server_that_exits_during_the_last_pause_counts_as_exited() {
    let slow = Duration::from_millis(150);
    let process = Process::new(vec![(slow, None), (Duration::ZERO, exit(true))]);
    shut_down(process, Duration::from_millis(100)).unwrap();
}

#[test]
fn a_connection_wait_ends_by_the_connection_the_exit_the_limit_or_an_error() {
    let would_block = || Err::<u8, _>(io::Error::from(io::ErrorKind::WouldBlock));
    let mut running = Process::new(Vec::new());
    let mut tries = 0;
    let connected = running.await_connection(SOON, || {
        tries += 1;
        if tries < 3 { would_block() } else { Ok(tries) }
    });
    assert_eq!(connected.unwrap(), 3);

    let mut gone = Process::new(vec![(Duration::ZERO, exit(true))]);
    let error = gone.await_connection(SOON, would_block).unwrap_err();
    assert_eq!(why(&error), Some(WaitError::Exited));

    let limit = Duration::from_millis(1);
    let error = running.await_connection(limit, would_block).unwrap_err();
    assert_eq!(why(&error), Some(WaitError::Timeout));

    let refused = || Err::<u8, _>(io::Error::from(io::ErrorKind::PermissionDenied));
    let error = running.await_connection(SOON, refused).unwrap_err();
    let kind = error.downcast_ref::<io::Error>().map(io::Error::kind);
    assert_eq!(kind, Some(io::ErrorKind::PermissionDenied));
}

#[test]
fn a_file_uri_percent_escapes_what_a_path_may_not_hold() {
    for (path, uri) in [
        ("/nowhere/A.java", "file:///nowhere/A.java"),
        ("/nowhere/a b/#.kt", "file:///nowhere/a%20b/%23.kt"),
        ("/nowhere/caf\u{e9}", "file:///nowhere/caf%C3%A9"),
        ("/nowhere/a-_.~:%", "file:///nowhere/a-_.~:%25"),
        ("nowhere/rel", "file:///nowhere/rel"),
        (r"\\?\C:\nowhere", "file:///C:/nowhere"),
        (r"\\?\UNC\host\share", "file:////host/share"),
    ] {
        assert_eq!(file_uri(std::path::Path::new(path)), uri, "path: {path}");
    }
}
