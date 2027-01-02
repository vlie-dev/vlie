// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Protocol state and reconnect behavior at the bridge boundary.

fn notification(method: &str, params: Value) -> Value {
    let mut message = json!({"jsonrpc": "2.0", "method": method});
    message["params"] = params;
    message
}
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use vlie::daemon::{self, CALL_ID, Call, Method, Outcome};
use vlie::editor_bridge::{
    ANSWERS, Bridge, CallEnd, Chunk, Connection, Conversation, Failures, MAX_UNSENT, Phase,
    REPLAY_ID, RETRY_WINDOW, Signals,
};
use vlie::editor_replay::frame;
use vlie_ipc::jsonrpc::{Envelope, Frame, FrameDecoder, encode};
use vlie_ipc::{Channel, Message, StreamKind};

#[test]
fn three_failed_reconnects_end_the_bridge() {
    let mut failures = Failures::default();
    let now = Instant::now();
    assert!(!failures.attempt_failed(now));
    for attempt in 1..=3 {
        failures.begin_attempt();
        assert_eq!(failures.attempt_failed(now), attempt == 3);
    }
}
#[test]
fn failed_reconnects_age_out_of_the_rolling_minute() {
    let mut failures = Failures::default();
    let now = Instant::now();
    failures.begin_attempt();
    assert!(!failures.attempt_failed(now));
    failures.replayed(now);
    assert!(!failures.attempt_failed(now + RETRY_WINDOW));
    failures.begin_attempt();
    assert!(!failures.attempt_failed(now + RETRY_WINDOW));
    failures.begin_attempt();
    assert!(!failures.attempt_failed(now + RETRY_WINDOW));
}
#[tokio::test]
async fn a_lost_connection_retires_its_registrations_and_progress() {
    let mut bridge = Bridge::default();
    let mut connection = Connection::new(Method::Lsp);
    for message in [
        notification(
            "client/registerCapability",
            json!({
                "registrations":[{"id":"watchers","method":"workspace/didChangeWatchedFiles"}]
            }),
        ),
        notification("window/workDoneProgress/create", json!({"token":"vlie/1"})),
        notification(
            "$/progress",
            json!({"token":"vlie/1","value":{"kind":"begin"}}),
        ),
        notification("window/workDoneProgress/create", json!({"token":"vlie/2"})),
        notification("window/workDoneProgress/create", json!({"token":2})),
        notification("window/workDoneProgress/create", json!({"token":"2"})),
        notification(
            "$/progress",
            json!({"token":"vlie/2","value":{"kind":"end"}}),
        ),
        notification(
            "$/progress",
            json!({"token":"vlie/2","value":{"kind":"begin"}}),
        ),
    ] {
        assert_eq!(
            from_server(&mut bridge, &message, &mut connection),
            Some(frame(&message))
        );
    }
    let (output, mut messages) = mpsc::channel(8);
    bridge.retire_server(&output).await.unwrap();
    drop(output);
    let mut frames = FrameDecoder::default();
    while let Some((_, bytes)) = messages.recv().await {
        frames.push(&bytes);
    }
    let unregister = next(&mut frames);
    assert_eq!(unregister["method"], "client/unregisterCapability");
    assert_eq!(
        unregister["params"]["unregisterations"][0]["id"],
        "watchers"
    );
    for token in [json!("vlie/1"), json!(2), json!("2"), json!("vlie/2")] {
        let progress = next(&mut frames);
        assert_eq!(progress["params"]["token"], token);
        assert_eq!(progress["params"]["value"]["kind"], "end");
    }
    assert_eq!(frames.next_frame(), Ok(None));
}
/// The next message in `frames`.
fn next(frames: &mut FrameDecoder) -> Value {
    serde_json::from_slice(&frames.next_frame().unwrap().unwrap().body).unwrap()
}

/// What the daemon gets of the editor's `message`.
fn from_editor(bridge: &mut Bridge, message: &Value, signals: &Signals) -> Option<Vec<u8>> {
    let message = Frame {
        body: message.to_string().into_bytes(),
        utf8: true,
    };
    bridge.editor_message(&message, Envelope::read(&message).unwrap(), signals)
}

/// What the editor gets of the server's `message`.
fn from_server(
    bridge: &mut Bridge,
    message: &Value,
    connection: &mut Connection,
) -> Option<Vec<u8>> {
    let message = Frame {
        body: message.to_string().into_bytes(),
        utf8: true,
    };
    let envelope = Envelope::read(&message).unwrap();
    bridge
        .server_message(&message, envelope, connection)
        .unwrap()
}

#[test]
fn three_short_lived_replacements_count_even_after_replay() {
    let mut failures = Failures::default();
    let now = Instant::now();
    for attempt in 1..=3 {
        failures.begin_attempt();
        failures.replayed(now);
        assert_eq!(
            failures.attempt_failed(now + Duration::from_secs(1)),
            attempt == 3
        );
    }
}

#[tokio::test]
async fn server_request_ids_configuration_and_late_responses() {
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let mut connection = Connection::new(Method::Lsp);
    let request = json!({"jsonrpc":"2.0","id":7,"method":"workspace/configuration","params":{"items":[{"section":"vlie"}]}});
    let forwarded = from_server(&mut bridge, &request, &mut connection).unwrap();
    let mut frames = FrameDecoder::default();
    frames.push(&forwarded);
    let external = next(&mut frames)["id"].clone();
    assert_ne!(external, 7);
    let response = json!({"jsonrpc":"2.0","id":external,"result":[{"sync":"ask"}]});
    let bytes = from_editor(&mut bridge, &response, &signals).unwrap();
    assert_eq!(
        bytes,
        frame(&json!({"jsonrpc":"2.0","id":7,"result":[{"sync":"ask"}]}))
    );
    assert!(from_editor(&mut bridge, &response, &signals).is_none());
    bridge.begin_attempt();
    assert!(from_server(&mut bridge, &request, &mut connection).is_none());
    connection.grant(daemon::INPUT_WINDOW).unwrap();
    frames.push(&daemon_input(&mut connection).concat());
    assert_eq!(next(&mut frames)["result"], response["result"]);
    let change = json!({"jsonrpc":"2.0","method":"workspace/didChangeConfiguration","params":{"settings":{}}});
    from_editor(&mut bridge, &change, &signals);
    let old = from_server(&mut bridge, &request, &mut connection).unwrap();
    frames.push(&old);
    let old_id = next(&mut frames)["id"].clone();
    let (output, _read) = mpsc::channel(8);
    bridge.retire_server(&output).await.unwrap();
    let renewed = from_server(&mut bridge, &request, &mut connection).unwrap();
    frames.push(&renewed);
    let next_id = next(&mut frames)["id"].clone();
    assert_ne!(old_id, next_id);
    let late = json!({"jsonrpc":"2.0","id":old_id,"result":[]});
    assert!(from_editor(&mut bridge, &late, &signals).is_none());
    let answer = json!({"jsonrpc":"2.0","id":next_id,"result":[]});
    assert_eq!(
        from_editor(&mut bridge, &answer, &signals),
        Some(frame(&json!({"jsonrpc":"2.0","id":7,"result":[]})))
    );
}

#[tokio::test]
async fn in_flight_request_is_answered_to_the_editor_on_loss() {
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let request = json!({"jsonrpc":"2.0","id":"pending","method":"textDocument/hover","params":{}});
    assert_eq!(
        from_editor(&mut bridge, &request, &signals),
        Some(frame(&request))
    );
    let (output, mut responses) = mpsc::channel(2);
    bridge.reject_pending(&output).await.unwrap();
    let (_, bytes) = responses.recv().await.unwrap();
    let mut frames = FrameDecoder::default();
    frames.push(&bytes);
    let response = next(&mut frames);
    assert_eq!(response["id"], "pending");
    assert_eq!(response["error"]["code"], -32801);
    bridge.reject_pending(&output).await.unwrap();
    assert!(responses.try_recv().is_err());
}

async fn channel_pair() -> (tempfile::TempDir, Channel, Channel) {
    let directory = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        directory.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let endpoint = vlie_ipc::Endpoint::in_directory("bridge-test", directory.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let listener = endpoint.bind().unwrap();
    let (client, server) = tokio::join!(endpoint.connect(), async {
        listener.accept().await.unwrap().handshake().await.unwrap()
    });
    (directory, client.unwrap(), server)
}

fn test_call() -> Call {
    Call {
        request_id: daemon::RequestId::generate(),
        client_pid: std::process::id(),
        engine: "vlied".into(),
        args: vec!["lsp".into()],
        path_map: Vec::new(),
        directory: ".".into(),
        environment: vec![],
        umask: None,
        stdout_terminal: false,
        stderr_terminal: false,
        one_stream: false,
        no_release_check: false,
    }
}

/// What a bridge gets from the process around it.
struct Surroundings {
    call: Call,
    output: mpsc::Sender<Chunk>,
    interrupt: watch::Sender<bool>,
    signals: Signals,
}

impl Surroundings {
    fn new(output: &mpsc::Sender<Chunk>) -> Self {
        Self {
            call: test_call(),
            output: output.clone(),
            interrupt: watch::channel(false).0,
            signals: Signals::new(),
        }
    }

    fn context(&self) -> Conversation<'_> {
        fn closed_input(_: Option<Signals>) -> mpsc::Receiver<Vec<u8>> {
            mpsc::channel(1).1
        }
        Conversation {
            call: &self.call,
            read_input: &closed_input,
            output: &self.output,
            interrupt: self.interrupt.subscribe(),
            signals: &self.signals,
        }
    }
}

#[tokio::test]
async fn queued_outcome_survives_closed_daemon_input() {
    let (_directory, client, server) = channel_pair().await;
    let (mut to_client, from_client) = server.split();
    to_client
        .send(&Message::Response {
            id: CALL_ID,
            payload: daemon::to_payload(&Outcome::Exited(0)).unwrap(),
        })
        .await
        .unwrap();
    drop(from_client);
    drop(to_client);
    let (input, receive) = mpsc::channel(1);
    drop(input);
    let mut bridge = Bridge::with_input(receive);
    from_editor(
        &mut bridge,
        &notification("exit", Value::Null),
        &Signals::new(),
    );
    let (output, _read) = mpsc::channel(4);
    let surroundings = Surroundings::new(&output);
    let mut context = surroundings.context();
    bridge
        .credit(
            &mut Connection::new(Method::Lsp),
            &daemon::to_payload(&1usize).unwrap(),
            &context,
        )
        .unwrap();
    let end = bridge.converse(client, Method::Lsp, &mut context).await;
    assert!(
        matches!(end, CallEnd::Outcome(Outcome::Exited(0))),
        "{end:?}"
    );
}

/// The peer reads the complete request before losing its connection, so the
/// pending response is deterministic even when the daemon disappears.
#[tokio::test]
async fn daemon_loss_rejects_a_transmitted_request() {
    let (_directory, client, server) = channel_pair().await;
    let (mut to_client, mut from_client) = server.split();
    let request = json!({"jsonrpc":"2.0","id":19,"method":"textDocument/hover","params":{}});
    let bytes = frame(&request);
    let serve = async {
        assert!(matches!(
            from_client.receive().await.unwrap(),
            Some(Message::Request { .. })
        ));
        to_client
            .send(&daemon::input_credit(daemon::INPUT_WINDOW).unwrap())
            .await
            .unwrap();
        let Some(Message::Stream { bytes: sent, .. }) = from_client.receive().await.unwrap() else {
            panic!("the bridge did not transmit the request");
        };
        assert_eq!(sent, bytes);
        drop(to_client);
        drop(from_client);
    };
    let (input, receive) = mpsc::channel(1);
    input.send(bytes.clone()).await.unwrap();
    let mut bridge = Bridge::with_input(receive);
    let (output, mut responses) = mpsc::channel(4);
    let surroundings = Surroundings::new(&output);
    let mut context = surroundings.context();
    let (end, ()) = tokio::join!(bridge.converse(client, Method::Lsp, &mut context), serve);
    assert!(matches!(end, CallEnd::Lost(_)), "{end:?}");
    bridge.reject_pending(&output).await.unwrap();
    let (_, bytes) = responses.recv().await.unwrap();
    let mut frames = FrameDecoder::default();
    frames.push(&bytes);
    let response = next(&mut frames);
    assert_eq!(response["id"], 19);
    assert_eq!(response["error"]["code"], -32801);
    drop(input);
}

/// The connection and the signals of a bridge whose editor sent `messages`.
fn sent_by_editor(bridge: &mut Bridge, messages: &[&str]) -> Connection {
    let mut connection = Connection::new(Method::Lsp);
    let signals = Signals::new();
    for message in messages {
        bridge.feed_editor(&encode(message.as_bytes()));
    }
    while bridge.queue_editor(&mut connection, &signals).unwrap() {}
    connection.grant(daemon::INPUT_WINDOW).unwrap();
    connection
}

/// Receive the bytes the connection transmits and return credit as the daemon does.
fn daemon_input(connection: &mut Connection) -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    while let Some(message) = connection.next_input_chunk() {
        let Message::Stream { id, kind, bytes } = message else {
            panic!("expected daemon input, got {message:?}");
        };
        assert_eq!(id, CALL_ID);
        assert_eq!(kind, StreamKind::Stdin);
        chunks.push(bytes);
        connection.grant(1).unwrap();
    }
    chunks
}

/// Start a replacement and capture the initialization and state it receives.
fn replacement_input(bridge: &mut Bridge) -> Vec<Value> {
    let (output, _read) = mpsc::channel(16);
    let surroundings = Surroundings::new(&output);
    let context = surroundings.context();
    let mut connection = Connection::new(Method::LspReconnect);
    bridge.begin_attempt();
    bridge
        .credit(
            &mut connection,
            &daemon::to_payload(&daemon::INPUT_WINDOW).unwrap(),
            &context,
        )
        .unwrap();
    let mut frames = FrameDecoder::default();
    frames.push(&daemon_input(&mut connection).concat());
    let Some(initial) = frames.next_frame().unwrap() else {
        return Vec::new();
    };
    let initialize: Value = serde_json::from_slice(&initial.body).unwrap();
    assert_eq!(initialize["id"], REPLAY_ID);
    assert_eq!(initialize["method"], "initialize");
    assert_eq!(frames.next_frame(), Ok(None));
    connection.feed_stdout(&frame(
        &json!({"jsonrpc":"2.0","id":REPLAY_ID,"result":{"capabilities":{}}}),
    ));
    assert!(
        bridge
            .stdout_messages(&mut connection, &context)
            .unwrap()
            .is_none()
    );
    frames.push(&daemon_input(&mut connection).concat());
    let mut messages = vec![initialize];
    while let Some(message) = frames.next_frame().unwrap() {
        messages.push(serde_json::from_slice(&message.body).unwrap());
    }
    messages
}

/// Drain the bridge's real output queue through an editor-owned channel.
fn editor_output(bridge: &mut Bridge) -> Vec<(StreamKind, Vec<u8>)> {
    let (output, mut editor) = mpsc::channel(16);
    bridge.offer(&output).unwrap();
    assert!(!bridge.has_pending_output());
    let mut messages = Vec::new();
    while let Ok(message) = editor.try_recv() {
        messages.push(message);
    }
    messages
}

/// REQ-9810: the bridge answers an invalid message itself, passes the next one
/// on, and ends the server's request that an invalid response names.
#[test]
fn an_invalid_message_of_the_editor_is_answered_and_not_passed_on() {
    let mut bridge = Bridge::default();
    let request = json!({"jsonrpc":"2.0","id":7,"method":"workspace/applyEdit","params":{}});
    let forwarded = from_server(&mut bridge, &request, &mut Connection::new(Method::Lsp)).unwrap();
    let mut frames = FrameDecoder::default();
    frames.push(&forwarded);
    let id = next(&mut frames)["id"].clone();
    let valid = r#"{"jsonrpc":"2.0","id":4,"method":"m"}"#;
    let response = json!({"jsonrpc":"2.0","id":id}).to_string();
    let mut connection = sent_by_editor(
        &mut bridge,
        &["{", r#"{"id":3,"method":"m"}"#, &response, valid],
    );
    for (_, bytes) in editor_output(&mut bridge) {
        frames.push(&bytes);
    }
    for (code, id) in [
        (-32700, Value::Null),
        (-32600, json!(3)),
        (-32600, Value::Null),
    ] {
        let answer = next(&mut frames);
        assert_eq!(
            (&answer["error"]["code"], &answer["id"]),
            (&json!(code), &id)
        );
    }
    assert_eq!(frames.next_frame(), Ok(None));
    frames.push(&daemon_input(&mut connection).concat());
    let failure = next(&mut frames);
    assert_eq!(failure["id"], 7);
    assert_eq!(failure["error"]["code"], -32600);
    assert_eq!(next(&mut frames)["id"], 4);
    let repeated = json!({"jsonrpc":"2.0","id":id,"result":null});
    assert!(from_editor(&mut bridge, &repeated, &Signals::new()).is_none());
}

/// REQ-9810: an invalid message of the server is logged, and the editor's
/// request that it names gets one answer.
#[test]
fn an_invalid_message_of_the_server_ends_the_request_it_answers() {
    let mut bridge = Bridge::default();
    sent_by_editor(&mut bridge, &[r#"{"jsonrpc":"2.0","id":4,"method":"m"}"#]);
    let (output, _read) = mpsc::channel(1);
    let surroundings = Surroundings::new(&output);
    let mut connection = Connection::new(Method::Lsp);
    for body in ["{", r#"{"jsonrpc":"2.0","id":4}"#] {
        connection.feed_stdout(&encode(body.as_bytes()));
        assert!(
            bridge
                .stdout_messages(&mut connection, &surroundings.context())
                .unwrap()
                .is_none()
        );
    }
    let mut frames = FrameDecoder::default();
    let mut logged = 0;
    for (kind, bytes) in editor_output(&mut bridge) {
        if kind == StreamKind::Stderr {
            logged += 1;
        } else {
            frames.push(&bytes);
        }
    }
    assert_eq!(logged, 2);
    let failure = next(&mut frames);
    assert_eq!(
        (&failure["id"], &failure["error"]["code"]),
        (&json!(4), &json!(-32603))
    );
    assert_eq!(frames.next_frame(), Ok(None));
    assert!(bridge.cancel_pending().is_empty());
}

/// REQ-9812: each of two requests with one ID is answered when the daemon is
/// lost before it answers the second.
#[test]
fn a_repeated_request_id_leaves_the_other_request_pending() {
    let mut bridge = Bridge::default();
    let request = r#"{"jsonrpc":"2.0","id":4,"method":"m"}"#;
    let mut connection = sent_by_editor(&mut bridge, &[request, request]);
    let answer = json!({"jsonrpc":"2.0","id":4,"result":null});
    assert!(from_server(&mut bridge, &answer, &mut connection).is_some());
    let cancelled = bridge.cancel_pending();
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0]["id"], 4);
}

/// REQ-9812: output goes to a slow editor in order, no more than it takes.
#[tokio::test]
async fn output_waits_for_an_editor_that_does_not_read() {
    let mut bridge = Bridge::default();
    for id in 0..4 {
        bridge.send_editor(&json!(id));
    }
    let (output, mut editor) = mpsc::channel(1);
    let mut read = Vec::new();
    while bridge.has_pending_output() {
        bridge.offer(&output).unwrap();
        read.push(editor.recv().await.unwrap().1);
    }
    assert_eq!(read, [0, 1, 2, 3].map(|id| frame(&json!(id))));
    assert!(editor_output(&mut bridge).is_empty());
}

/// REQ-0767: the server refuses a message that can't be decoded, so it changes
/// nothing of what a replacement gets. Its answer is still awaited.
#[test]
fn an_undecodable_message_is_not_mirrored() {
    const MIRRORED: [&str; 8] = [
        "initialize",
        "initialized",
        "$/setTrace",
        "textDocument/didOpen",
        "textDocument/didChange",
        "textDocument/didClose",
        "workspace/didChangeConfiguration",
        "workspace/didChangeWorkspaceFolders",
    ];
    let undecodable = |method: &str| {
        let (open, close) = ("[".repeat(200), "]".repeat(200));
        let params = format!(
            r#"{{"textDocument":{{"uri":"file:///A.java"}},"value":"off","deep":{open}{close}}}"#
        );
        format!(r#"{{"jsonrpc":"2.0","id":"{method}","method":"{method}","params":{params}}}"#)
    };
    let mut bridge = Bridge::default();
    sent_by_editor(&mut bridge, &[&undecodable("initialize")]);
    assert!(replacement_input(&mut bridge).is_empty());
    bridge.cancel_pending();

    let valid = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"trace":"verbose"}}),
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
        notification("workspace/didChangeConfiguration", json!({"settings":1})),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
            "uri":"file:///A.java","languageId":"java","version":1,"text":"class A {}"
        }}}),
    ]
    .map(|message| message.to_string());
    sent_by_editor(&mut bridge, &valid.each_ref().map(String::as_str));
    bridge.cancel_pending();
    let replay = replacement_input(&mut bridge);
    assert_eq!(replay.len(), 5);
    assert_eq!(replay[0]["params"]["trace"], "verbose");
    assert_eq!(replay[1]["method"], "initialized");
    assert_eq!(replay[2]["method"], "workspace/didChangeConfiguration");
    assert_eq!(replay[3]["method"], "textDocument/didOpen");
    assert_eq!(replay[4]["method"], "vlie/metrics");
    let request = json!({"jsonrpc":"2.0","id":7,"method":"workspace/configuration","params":{"items":[{"section":"vlie"}]}});
    let mut configuration = Connection::new(Method::Lsp);
    configuration.grant(daemon::INPUT_WINDOW).unwrap();
    let forwarded = from_server(&mut bridge, &request, &mut configuration).unwrap();
    let mut frames = FrameDecoder::default();
    frames.push(&forwarded);
    let external = next(&mut frames)["id"].clone();
    let answer = json!({"jsonrpc":"2.0","id":external,"result":[{}]});
    from_editor(&mut bridge, &answer, &Signals::new()).unwrap();
    for method in MIRRORED {
        let message = undecodable(method);
        let mut connection = sent_by_editor(&mut bridge, &[&message]);
        assert_eq!(
            daemon_input(&mut connection).concat(),
            encode(message.as_bytes())
        );
        assert_eq!(replacement_input(&mut bridge), replay, "{method}");
        assert!(
            from_server(&mut bridge, &request, &mut configuration).is_none(),
            "{method}"
        );
        frames.push(&daemon_input(&mut configuration).concat());
        assert_eq!(
            next(&mut frames),
            json!({"jsonrpc":"2.0","id":7,"result":[{}]})
        );
        assert_eq!(frames.next_frame(), Ok(None));
        let awaited = bridge.cancel_pending();
        assert_eq!(awaited.len(), 1);
        assert_eq!(awaited[0]["id"], method);
    }
}

/// REQ-0767: a configuration response that the server refuses isn't kept for a
/// replacement, which asks the editor again.
#[test]
fn an_undecodable_configuration_is_not_kept() {
    let request = json!({"jsonrpc":"2.0","id":7,"method":"workspace/configuration","params":{
        "items":[{"section":"vlie"}]
    }});
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    for (result, kept) in [(deep.as_str(), false), ("[{}]", true)] {
        let mut bridge = Bridge::default();
        let mut connection = Connection::new(Method::Lsp);
        let mut frames = FrameDecoder::default();
        frames.push(&from_server(&mut bridge, &request, &mut connection).unwrap());
        let id = &next(&mut frames)["id"];
        let response = format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#);
        assert_eq!(
            daemon_input(&mut sent_by_editor(&mut bridge, &[&response])).concat(),
            encode(format!(r#"{{"jsonrpc":"2.0","id":7,"result":{result}}}"#).as_bytes())
        );
        bridge.begin_attempt();
        assert_eq!(
            from_server(&mut bridge, &request, &mut connection).is_none(),
            kept,
            "{result}"
        );
    }
}

/// REQ-0767: an editor can initialize again after the server refused it, and
/// a replacement then gets the request that was accepted.
#[test]
fn a_refused_initialize_request_is_not_replayed() {
    let mut bridge = Bridge::default();
    let mut connection = Connection::new(Method::Lsp);
    let request = |id: i32| {
        json!({"jsonrpc":"2.0","id":id,"method":"initialize","params":{
            "workspaceFolders":[{"uri":format!("file:///{id}"),"name":"w"}]
        }})
    };
    sent_by_editor(&mut bridge, &[&request(1).to_string()]);
    let refusal = json!({"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"m"}});
    from_server(&mut bridge, &refusal, &mut connection).unwrap();
    sent_by_editor(&mut bridge, &[&request(2).to_string()]);
    let result = json!({"jsonrpc":"2.0","id":2,"result":{"capabilities":{}}});
    from_server(&mut bridge, &result, &mut connection).unwrap();
    let mut expected = request(2);
    expected["id"] = json!(REPLAY_ID);
    assert_eq!(replacement_input(&mut bridge), vec![expected]);
}

/// REQ-9812: a long message of the server that crosses the limit of what waits
/// for the editor doesn't stop the editor's input.
#[tokio::test]
async fn a_long_message_past_the_output_limit_lets_a_cancellation_pass() {
    let (_directory, client, server) = channel_pair().await;
    let (_to_client, mut from_client) = server.split();
    let (output, mut unread) = mpsc::channel(1);
    output.try_send((StreamKind::Stdout, Vec::new())).unwrap();
    let surroundings = Surroundings::new(&output);
    let mut context = surroundings.context();
    let mut connection = Connection::new(Method::Lsp);
    connection.grant(1).unwrap();
    let (input, receive) = mpsc::channel(1);
    let mut bridge = Bridge::with_input(receive);
    bridge.queue_output(StreamKind::Stdout, vec![b' '; MAX_UNSENT - 1]);
    let long = json!({"jsonrpc":"2.0","method":"m","params":["x".repeat(2 * ANSWERS)]});
    connection.feed_stdout(&frame(&long));
    assert!(
        bridge
            .stdout_messages(&mut connection, &context)
            .unwrap()
            .is_none()
    );
    assert!(MAX_UNSENT - 1 + frame(&long).len() > MAX_UNSENT + ANSWERS);

    let cancel = frame(&json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":4}}));
    input.send(cancel.clone()).await.unwrap();
    let passed = async {
        loop {
            match from_client.receive().await.unwrap().unwrap() {
                Message::Stream { bytes, .. } => return bytes,
                message => assert!(matches!(message, Message::Request { .. })),
            }
        }
    };
    tokio::select! {
        end = bridge.exchange(client, Method::Lsp, &mut connection, &mut context) => {
            panic!("{end:?}");
        }
        passed = passed => assert_eq!(passed, cancel),
        () = tokio::time::sleep(Duration::from_secs(30)) => panic!("the cancellation waits"),
    }
    assert!(unread.recv().await.unwrap().1.is_empty());
    bridge.offer(&output).unwrap();
    assert_eq!(unread.recv().await.unwrap().1.len(), MAX_UNSENT - 1);
    bridge.offer(&output).unwrap();
    assert_eq!(unread.recv().await.unwrap().1, frame(&long));
    assert!(!bridge.has_pending_output());
}

/// REQ-9812: an editor that reads none of the bridge's answers to its invalid
/// messages is held back.
#[tokio::test]
async fn unread_answers_of_the_bridge_hold_the_editor_back() {
    let (_directory, client, server) = channel_pair().await;
    let (mut to_client, _from_client) = server.split();
    let outcome = daemon::to_payload(&Outcome::Exited(0)).unwrap();
    let response = Message::Response {
        id: CALL_ID,
        payload: outcome,
    };
    to_client.send(&response).await.unwrap();
    let (output, _unread) = mpsc::channel(1);
    output.try_send((StreamKind::Stdout, Vec::new())).unwrap();
    let surroundings = Surroundings::new(&output);
    let (input, receive) = mpsc::channel(1);
    input.send(b"more".to_vec()).await.unwrap();
    let mut bridge = Bridge::with_input(receive);
    bridge.queue_answer(vec![b' '; ANSWERS]);
    let end = bridge
        .converse(client, Method::Lsp, &mut surroundings.context())
        .await;
    assert!(
        matches!(end, CallEnd::Outcome(Outcome::Exited(0))),
        "{end:?}"
    );
    // The channel held exactly one chunk and no other sender could have
    // replaced it. A full single-slot channel proves the bridge left it unread.
    assert!(matches!(
        input.try_send(Vec::new()),
        Err(mpsc::error::TrySendError::Full(_))
    ));
}

/// REQ-0767: a replacement that answers the replay with an invalid response is
/// lost at once, and the editor learns nothing of the bridge's request.
#[test]
fn an_invalid_answer_to_the_replay_loses_the_replacement() {
    let (output, _unread) = mpsc::channel(1);
    let surroundings = Surroundings::new(&output);
    for phase in [Phase::Initializing, Phase::Replaying] {
        let mut bridge = Bridge::default();
        let mut connection = Connection::new(Method::LspReconnect);
        connection.set_phase(phase);
        connection.feed_stdout(&frame(&json!({"jsonrpc":"2.0","id":REPLAY_ID})));
        let end = bridge
            .stdout_messages(&mut connection, &surroundings.context())
            .unwrap();
        assert!(matches!(end, Some(CallEnd::Lost(_))), "{end:?}");
        assert!(!bridge.has_pending_output());
    }
}

/// REQ-0767: input that ends during a replay ends the bridge. The whole
/// messages held back until then aren't reported as broken.
#[tokio::test]
async fn input_that_ends_during_a_replay_is_not_reported_as_broken() {
    let (_directory, client, _server) = channel_pair().await;
    let (output, _unread) = mpsc::channel(1);
    let surroundings = Surroundings::new(&output);
    let mut connection = Connection::new(Method::LspReconnect);
    connection.set_phase(Phase::Initializing);
    let mut bridge = Bridge::with_input(mpsc::channel(1).1);
    bridge.feed_editor(&frame(&json!({"jsonrpc":"2.0","method":"m"})));
    let end = bridge
        .exchange(
            client,
            Method::LspReconnect,
            &mut connection,
            &mut surroundings.context(),
        )
        .await
        .unwrap();
    assert!(matches!(end, CallEnd::Editor(_)), "{end:?}");
    assert!(!bridge.has_pending_output());
}

/// REQ-9810: a server that ends inside a message counts as lost, unless the
/// editor asked it to end.
#[tokio::test]
async fn a_server_that_ends_inside_a_message_is_lost() {
    for closing in [false, true] {
        let (_directory, client, server) = channel_pair().await;
        let (mut to_client, _from_client) = server.split();
        let unfinished = Message::Stream {
            id: CALL_ID,
            kind: StreamKind::Stdout,
            bytes: b"Content-Length: 100\r\n\r\n{".to_vec(),
        };
        to_client.send(&unfinished).await.unwrap();
        let outcome = daemon::to_payload(&Outcome::Exited(0)).unwrap();
        let response = Message::Response {
            id: CALL_ID,
            payload: outcome,
        };
        to_client.send(&response).await.unwrap();
        let (output, _unread) = mpsc::channel(1);
        let surroundings = Surroundings::new(&output);
        let mut bridge = Bridge::default();
        if closing {
            from_editor(
                &mut bridge,
                &notification("exit", Value::Null),
                &Signals::new(),
            );
        }
        let end = bridge
            .converse(client, Method::Lsp, &mut surroundings.context())
            .await;
        assert_eq!(
            matches!(end, CallEnd::Outcome(Outcome::Exited(0))),
            closing,
            "{end:?}"
        );
        assert_eq!(matches!(end, CallEnd::Lost(_)), !closing, "{end:?}");
    }
}

#[test]
fn excessive_input_credit_is_rejected_before_starting_editor_input() {
    let (output, _read) = mpsc::channel(1);
    let surroundings = Surroundings::new(&output);
    let mut bridge = Bridge::default();
    let mut connection = Connection::new(Method::Lsp);
    let mut invalid_context = surroundings.context();
    invalid_context.read_input = &|_| panic!("invalid credit starts editor input");
    for grant in [0, daemon::INPUT_WINDOW + 1, usize::MAX] {
        let payload = daemon::to_payload(&grant).unwrap();
        assert!(matches!(
            bridge.credit(&mut connection, &payload, &invalid_context),
            Err(vlie_ipc::Error::InvalidFrame)
        ));
    }
    assert!(
        bridge
            .credit(
                &mut connection,
                &daemon::to_payload(&daemon::INPUT_WINDOW).unwrap(),
                &surroundings.context()
            )
            .is_ok()
    );
    assert!(matches!(
        bridge.credit(
            &mut connection,
            &daemon::to_payload(&1usize).unwrap(),
            &surroundings.context()
        ),
        Err(vlie_ipc::Error::InvalidFrame)
    ));
}

#[tokio::test]
async fn cancellation_ids_remap_among_many_outstanding_requests_and_retire_on_response() {
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let mut connection = Connection::new(Method::Lsp);
    let mut frames = FrameDecoder::default();
    let mut outstanding = Vec::new();
    for id in (0..256)
        .map(|id| json!(id))
        .chain((0..256).map(|id| json!(id.to_string())))
    {
        let request =
            json!({"jsonrpc":"2.0","id":id,"method":"window/showMessageRequest","params":{}});
        frames.push(&from_server(&mut bridge, &request, &mut connection).unwrap());
        outstanding.push((id, next(&mut frames)["id"].clone()));
    }
    let cancel = |bridge: &mut Bridge,
                  connection: &mut Connection,
                  frames: &mut FrameDecoder,
                  id: &Value| {
        let cancellation = notification("$/cancelRequest", json!({"id":id}));
        frames.push(&from_server(bridge, &cancellation, connection).unwrap());
        next(frames)["params"]["id"].clone()
    };
    for (original, external) in [
        &outstanding[0],
        &outstanding[255],
        &outstanding[256],
        &outstanding[511],
    ] {
        assert_eq!(
            cancel(&mut bridge, &mut connection, &mut frames, original),
            *external
        );
        let response = json!({"jsonrpc":"2.0","id":external,"result":null});
        frames.push(&from_editor(&mut bridge, &response, &signals).unwrap());
        assert_eq!(next(&mut frames)["id"], *original);
        assert_eq!(
            cancel(&mut bridge, &mut connection, &mut frames, original),
            *original
        );
    }
    let (output, mut editor) = mpsc::channel(outstanding.len());
    bridge.retire_server(&output).await.unwrap();
    let mut retired = 0;
    while editor.try_recv().is_ok() {
        retired += 1;
    }
    assert_eq!(retired, outstanding.len() - 4);
    let id = &outstanding[128].0;
    assert_eq!(cancel(&mut bridge, &mut connection, &mut frames, id), *id);
}

#[test]
fn a_repeated_server_id_keeps_its_other_external_request_cancellable() {
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let mut connection = Connection::new(Method::Lsp);
    let mut frames = FrameDecoder::default();
    let request = json!({"jsonrpc":"2.0","id":1,"method":"window/showMessageRequest","params":{}});
    frames.push(&from_server(&mut bridge, &request, &mut connection).unwrap());
    let first = next(&mut frames)["id"].clone();
    frames.push(&from_server(&mut bridge, &request, &mut connection).unwrap());
    let second = next(&mut frames)["id"].clone();
    assert_ne!(first, second);
    let cancel = notification("$/cancelRequest", json!({"id":1}));
    frames.push(&from_server(&mut bridge, &cancel, &mut connection).unwrap());
    assert_eq!(next(&mut frames)["params"]["id"], first);
    let response = json!({"jsonrpc":"2.0","id":first,"result":null});
    assert!(from_editor(&mut bridge, &response, &signals).is_some());
    frames.push(&from_server(&mut bridge, &cancel, &mut connection).unwrap());
    assert_eq!(next(&mut frames)["params"]["id"], second);
}

#[tokio::test(start_paused = true)]
async fn editor_lifetime_ends_on_death_recovery_eof_or_elapsed_deadline() {
    async fn assert_waits(signals: &Signals) {
        tokio::select! {
            biased;
            () = signals.editor_gone() => panic!("the editor should still be attached"),
            () = std::future::ready(()) => {},
        }
    }
    async fn assert_ends(signals: &Signals) {
        tokio::time::timeout(Duration::from_secs(1), signals.editor_gone())
            .await
            .unwrap();
    }
    let signals = Signals::new();
    assert_waits(&signals).await;
    signals.process_gone();
    assert_ends(&signals).await;
    let signals = Signals::new();
    signals.input_closed(Instant::now());
    assert_waits(&signals).await;
    signals.recovery_started();
    assert_ends(&signals).await;
    signals.recovery_completed();
    assert_waits(&signals).await;
    tokio::time::advance(Duration::from_millis(4_999)).await;
    assert_waits(&signals).await;
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_ends(&signals).await;
    signals.exiting();
    signals.process_gone();
    assert_waits(&signals).await;
}

#[tokio::test]
async fn local_editor_relay_preserves_outcome_and_unstarted_reason() {
    use std::path::Path;
    use vlie::client::{
        Forwarding,
        relay::{End, relay_lsp},
    };
    for (outcome, completed) in [
        (Outcome::Exited(7), true),
        (Outcome::Unstarted("not ready".to_owned()), false),
    ] {
        let (_directory, client, mut server) = channel_pair().await;
        let call = test_call();
        let peer = async {
            let request = server.receive().await.unwrap().unwrap();
            assert!(matches!(request, Message::Request { id: CALL_ID, .. }));
            // No input credit is granted. The editor relay cannot consume process stdin.
            server
                .send(&Message::Response {
                    id: CALL_ID,
                    payload: daemon::to_payload(&outcome).unwrap(),
                })
                .await
                .unwrap();
        };
        let forwarding = Forwarding::new(Method::Lsp, true, false, false);
        let (end, ()) = tokio::join!(
            relay_lsp(client, Path::new("no-engine-needed"), &call, forwarding),
            peer
        );
        if completed {
            assert!(matches!(end, End::Exited(7)));
        } else {
            assert!(matches!(end, End::Unstarted(reason) if reason == "not ready"));
        }
    }
}
