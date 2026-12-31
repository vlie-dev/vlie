// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Protocol state and reconnect behavior at the bridge boundary.

use super::*;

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
    bridge.record_server_message(&mut json!({"method":"client/registerCapability","params":{
        "registrations":[{"id":"watchers","method":"workspace/didChangeWatchedFiles"}]
    }}));
    bridge.record_server_message(
        &mut json!({"method":"window/workDoneProgress/create","params":{"token":"vlie/1"}}),
    );
    bridge.record_server_message(
        &mut json!({"method":"$/progress","params":{"token":"vlie/1","value":{"kind":"begin"}}}),
    );
    bridge.record_server_message(
        &mut json!({"method":"window/workDoneProgress/create","params":{"token":"vlie/2"}}),
    );
    bridge.record_server_message(
        &mut json!({"method":"window/workDoneProgress/create","params":{"token":2}}),
    );
    bridge.record_server_message(
        &mut json!({"method":"window/workDoneProgress/create","params":{"token":"2"}}),
    );
    bridge.record_server_message(
        &mut json!({"method":"$/progress","params":{"token":"vlie/2","value":{"kind":"end"}}}),
    );
    bridge.record_server_message(
        &mut json!({"method":"$/progress","params":{"token":"vlie/2","value":{"kind":"begin"}}}),
    );
    let (output, mut messages) = mpsc::channel(8);
    bridge.retire_server(&output).await.unwrap();
    drop(output);
    let mut frames = Frames::default();
    while let Some((_, bytes)) = messages.recv().await {
        frames.extend(&bytes);
    }
    let unregister = frames.next().unwrap().unwrap().value().unwrap();
    assert_eq!(unregister["method"], "client/unregisterCapability");
    assert_eq!(
        unregister["params"]["unregisterations"][0]["id"],
        "watchers"
    );
    for token in [json!("vlie/1"), json!(2), json!("2"), json!("vlie/2")] {
        let progress = frames.next().unwrap().unwrap().value().unwrap();
        assert_eq!(progress["params"]["token"], token);
        assert_eq!(progress["params"]["value"]["kind"], "end");
    }
    assert!(frames.next().unwrap().is_none());
}
fn wire(message: &Value) -> WireMessage {
    let mut frames = Frames::default();
    frames.extend(&frame(message));
    frames.next().unwrap().unwrap()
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
    let forwarded = bridge
        .server_message(wire(&request), &mut connection)
        .unwrap()
        .unwrap();
    let mut frames = Frames::default();
    frames.extend(&forwarded);
    let external = frames.next().unwrap().unwrap().value().unwrap()["id"].clone();
    assert_ne!(external, 7);
    let response = json!({"jsonrpc":"2.0","id":external,"result":[{"sync":"ask"}]});
    let bytes = bridge
        .editor_message(wire(&response), &signals)
        .unwrap()
        .unwrap();
    assert_eq!(
        bytes,
        frame(&json!({"jsonrpc":"2.0","id":7,"result":[{"sync":"ask"}]}))
    );
    assert!(
        bridge
            .editor_message(wire(&response), &signals)
            .unwrap()
            .is_none()
    );
    bridge.failures.begin_attempt();
    assert!(
        bridge
            .server_message(wire(&request), &mut connection)
            .unwrap()
            .is_none()
    );
    frames.extend(&connection.outgoing.pop_front().unwrap());
    assert_eq!(
        frames.next().unwrap().unwrap().value().unwrap()["result"],
        response["result"]
    );
    let change = json!({"jsonrpc":"2.0","method":"workspace/didChangeConfiguration","params":{"settings":{}}});
    bridge.editor_message(wire(&change), &signals).unwrap();
    let old = bridge
        .server_message(wire(&request), &mut connection)
        .unwrap()
        .unwrap();
    frames.extend(&old);
    let old_id = frames.next().unwrap().unwrap().value().unwrap()["id"].clone();
    let (output, _read) = mpsc::channel(8);
    bridge.retire_server(&output).await.unwrap();
    let next = bridge
        .server_message(wire(&request), &mut connection)
        .unwrap()
        .unwrap();
    frames.extend(&next);
    let next_id = frames.next().unwrap().unwrap().value().unwrap()["id"].clone();
    assert_ne!(old_id, next_id);
    let late = json!({"jsonrpc":"2.0","id":old_id,"result":[]});
    assert!(
        bridge
            .editor_message(wire(&late), &signals)
            .unwrap()
            .is_none()
    );
    let answer = json!({"jsonrpc":"2.0","id":next_id,"result":[]});
    assert_eq!(
        bridge.editor_message(wire(&answer), &signals).unwrap(),
        Some(frame(&json!({"jsonrpc":"2.0","id":7,"result":[]})))
    );
}

#[tokio::test]
async fn in_flight_request_is_answered_to_the_editor_on_loss() {
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let request = json!({"jsonrpc":"2.0","id":"pending","method":"textDocument/hover","params":{}});
    assert_eq!(
        bridge.editor_message(wire(&request), &signals).unwrap(),
        Some(frame(&request))
    );
    let (output, mut responses) = mpsc::channel(2);
    bridge.reject_pending(&output).await.unwrap();
    let (_, bytes) = responses.recv().await.unwrap();
    let mut frames = Frames::default();
    frames.extend(&bytes);
    let response = frames.next().unwrap().unwrap().value().unwrap();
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
    let mut bridge = Bridge::default();
    let (input, receive) = mpsc::channel(1);
    drop(input);
    bridge.input = Some(receive);
    bridge.started = true;
    bridge.mirror.closing = true;
    let (output, _read) = mpsc::channel(4);
    let (_interrupt, requested) = watch::channel(false);
    let signals = Signals::new();
    let call = test_call();
    let mut context = RelayContext {
        engine: Path::new("vlied"),
        call: &call,
        forwarding: Forwarding::of_command(&vlie::cli::Commands::Lsp {
            settings_schema: false,
        })
        .unwrap(),
        output: &output,
        interrupt: requested,
        signals: &signals,
    };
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
    let mut bridge = Bridge::default();
    let (input, receive) = mpsc::channel(1);
    input.send(bytes.clone()).await.unwrap();
    bridge.input = Some(receive);
    let (output, mut responses) = mpsc::channel(4);
    let (_interrupt, requested) = watch::channel(false);
    let signals = Signals::new();
    let call = test_call();
    let mut context = RelayContext {
        engine: Path::new("vlied"),
        call: &call,
        forwarding: Forwarding::of_command(&vlie::cli::Commands::Lsp {
            settings_schema: false,
        })
        .unwrap(),
        output: &output,
        interrupt: requested,
        signals: &signals,
    };
    let (end, ()) = tokio::join!(bridge.converse(client, Method::Lsp, &mut context), serve);
    assert!(matches!(end, CallEnd::Lost(_)), "{end:?}");
    bridge.reject_pending(&output).await.unwrap();
    let (_, bytes) = responses.recv().await.unwrap();
    let mut frames = Frames::default();
    frames.extend(&bytes);
    let response = frames.next().unwrap().unwrap().value().unwrap();
    assert_eq!(response["id"], 19);
    assert_eq!(response["error"]["code"], -32801);
    drop(input);
}
