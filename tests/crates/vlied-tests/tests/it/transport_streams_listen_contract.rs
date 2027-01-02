// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_transport::{listen, path_stream, streams}`
//! covering `RootPolicy`, `Listen`, `Listeners`, `PendingHandshake`, LSP
//! `initialize`/`workspaceFolders`/`MarkupContent` translation, `DisplayStream`
//! UTF-8 state safety, early stdin close in `feed`, and `pump` display/silence paths.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{mpsc, watch};
use vlie::daemon::{CHUNK, Control, ControlReply, INPUT_WINDOW, from_payload, to_payload};
use vlie_ipc::jsonrpc::encode;
use vlie_ipc::{Endpoint, Message, StreamKind};
use vlie_sync_dispatch::path_map::{PathMap, SessionPaths};
use vlied_transport::listen::{Listen, Listeners, MAX_PENDING_HANDSHAKES, Origin, RootPolicy};
use vlied_transport::path_stream::{Direction, DisplayStream, LspStream, Translated};
use vlied_transport::streams::{ClientStream, OUTBOX, OutputTranslation, feed, pump};

fn mapped_paths(daemon_root: &Path, client_root: &Path) -> Arc<SessionPaths> {
    let canon = daemon_root.canonicalize().expect("canon");
    let map =
        PathMap::new(&[format!("{}:{}", client_root.display(), canon.display())]).expect("map");
    Arc::new(
        SessionPaths::attach(map, client_root.to_path_buf(), Path::new("."), &[], &[])
            .expect("attach"),
    )
}

#[tokio::test]
async fn listen_root_policy_canonicalize_to_args_bind_is_served_by_and_taken() {
    assert_eq!(MAX_PENDING_HANDSHAKES, 64);

    let dir = tempfile::tempdir().expect("tempdir");
    let allow_a = dir.path().join("allow-a");
    let token_b = dir.path().join("token-b");
    let lib_c = dir.path().join("lib-c");
    let not_a_dir = dir.path().join("plain.txt");
    let token_file = dir.path().join("auth.token");
    std::fs::create_dir_all(&allow_a).unwrap();
    std::fs::create_dir_all(&token_b).unwrap();
    std::fs::create_dir_all(&lib_c).unwrap();
    std::fs::write(&not_a_dir, "file").unwrap();
    std::fs::write(&token_file, "0123456789abcdef0123456789abcdef\n").unwrap();

    // 1. `RootPolicy::canonicalize` rejects non-directories and deduplicates repeated entries.
    let mut bad_policy = RootPolicy {
        allow: vec![not_a_dir.clone()],
        ..RootPolicy::default()
    };
    let err = bad_policy
        .canonicalize()
        .expect_err("non-directory must fail");
    assert!(err.to_string().contains("is not a directory"), "{err}");

    let mut dup_policy = RootPolicy {
        allow: vec![allow_a.clone(), allow_a.clone()],
        token: vec![token_b.clone(), token_b.clone()],
        libraries: vec![lib_c.clone()],
    };
    dup_policy.canonicalize().expect("canonicalize dedup");
    assert_eq!(dup_policy.allow.len(), 1);
    assert_eq!(dup_policy.token.len(), 1);
    assert_eq!(dup_policy.libraries.len(), 1);

    // 2. TCP listener without token fails cleanly; with `--token-file` succeeds and renders `to_args`.
    let no_token = Listen::new(
        Some(OsStr::new("tcp://127.0.0.1:0")),
        None,
        RootPolicy::default(),
    );
    if std::env::var_os(vlie_ipc::TOKEN_VAR).is_none() {
        assert!(no_token.is_err());
    }

    let listen = Listen::new(
        Some(OsStr::new("tcp://127.0.0.1:0")),
        Some(token_file.as_os_str()),
        dup_policy.clone(),
    )
    .expect("valid TCP listen");
    assert!(listen.address().is_some());
    assert_eq!(listen.roots(), &dup_policy);
    let args = listen.to_args();
    assert!(args.iter().any(|a| a == "--listen"));
    assert!(args.iter().any(|a| a == "--allow-root"));
    assert!(args.iter().any(|a| a == "--token-root"));
    assert!(args.iter().any(|a| a == "--allow-library-root"));
    assert!(args.iter().any(|a| a == "--token-file"));
    assert!(listen.taken().to_string().contains("vlie daemon stop"));

    // 3. `Listen::bind` with `address: None` returns `Ok(None)`.
    let local_only = Listen::new(None, None, RootPolicy::default()).expect("local only");
    assert!(local_only.bind().await.expect("bind none").is_none());

    // 4. `Listeners::new`, `accept` (Local & Address), `PendingHandshake::handshake`,
    //    `is_served_by` (true & false), and `Listeners::close`.
    #[cfg(unix)]
    let run_dir = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize().unwrap())
            .unwrap()
    };
    #[cfg(not(unix))]
    let run_dir = tempfile::tempdir().unwrap();

    let ep = Endpoint::in_directory("listen-test", &run_dir.path().canonicalize().unwrap())
        .expect("endpoint");
    ep.create_run_dir().expect("run dir");
    let local_listener = ep.bind().expect("bind local");
    let addr_listener = listen
        .bind()
        .await
        .expect("bind tcp")
        .expect("tcp listener");
    let listeners = Listeners::new(local_listener, Some(addr_listener));

    // Spawn accept loop serving two local requests (`Serves(true)` then `Serves(false)`).
    let accept_task = tokio::spawn(async move {
        for reply in [ControlReply::Serves(true), ControlReply::Serves(false)] {
            let (incoming, origin) = listeners.accept().await;
            assert_eq!(origin, Origin::Local);
            let mut ch = incoming
                .expect("accept")
                .handshake()
                .await
                .expect("handshake");
            if let Ok(Some(Message::Request { id, payload, .. })) = ch.receive().await {
                let req: Control = from_payload(&payload).expect("control");
                assert!(matches!(req, Control::Serves { .. }));
                ch.send(&Message::Response {
                    id,
                    payload: to_payload(&reply).unwrap(),
                })
                .await
                .expect("send reply");
            }
        }
        listeners.close().expect("close listeners");
    });

    assert!(local_only.is_served_by(&ep).await);
    assert!(!local_only.is_served_by(&ep).await);
    accept_task.await.expect("accept task");

    // Unserved endpoint returns `false`.
    assert!(!local_only.is_served_by(&ep).await);
}

#[test]
fn lsp_translate_message_covers_initialize_root_path_workspace_folders_and_markup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let daemon = dir.path().canonicalize().unwrap();
    let client = Path::new("/workspace");
    let paths = mapped_paths(&daemon, client);

    let client_uri = vlie_lsp_protocol::uri::from_path(&client.join("src")).0;
    let daemon_uri = vlie_lsp_protocol::uri::from_path(&daemon.join("src")).0;

    // 1. `initialize` resets `processId` to null, translates `rootPath` and `workspaceFolders`.
    let init_msg = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": 99999,
            "rootPath": "/workspace/src",
            "workspaceFolders": [{ "uri": client_uri, "name": "src" }]
        }
    });
    let mut incoming = LspStream::new(paths.clone(), Direction::Incoming);
    let frames = incoming
        .push(&encode(init_msg.to_string().as_bytes()))
        .expect("translate initialize");
    let [Translated::Forward(frame)] = frames.as_slice() else {
        panic!("expected single forwarded frame");
    };
    let (_, body) = std::str::from_utf8(frame)
        .unwrap()
        .split_once("\r\n\r\n")
        .unwrap();
    let decoded: Value = serde_json::from_str(body).unwrap();
    assert!(decoded["params"]["processId"].is_null());
    assert_eq!(
        decoded["params"]["rootPath"],
        daemon.join("src").to_string_lossy().as_ref()
    );
    assert_eq!(decoded["params"]["workspaceFolders"][0]["uri"], daemon_uri);

    // 2. `initialize` with `rootPath` outside workspace is refused.
    let bad_init = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "initialize",
        "params": { "rootPath": "/outside/root" }
    });
    assert!(
        incoming
            .push(&encode(bad_init.to_string().as_bytes()))
            .is_err()
    );

    // 3. Outgoing `MarkupContent` (`markdown`/`plaintext` `value`) and prose fields
    //    (`text`, `newText`, `insertText`, `message`, `documentation`, `detail`) are never rewritten.
    let raw_daemon_uri = vlie_lsp_protocol::uri::from_path(&daemon.join("A.java")).0;
    let outgoing_msg = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "result": {
            "contents": { "kind": "markdown", "value": raw_daemon_uri },
            "plain": { "kind": "plaintext", "value": raw_daemon_uri },
            "text": raw_daemon_uri,
            "newText": raw_daemon_uri,
            "insertText": raw_daemon_uri,
            "message": raw_daemon_uri,
            "documentation": { "uri": raw_daemon_uri },
            "detail": raw_daemon_uri,
            "uri": raw_daemon_uri
        }
    });
    let mut outgoing = LspStream::new(paths, Direction::Outgoing);
    let out_frames = outgoing
        .push(&encode(outgoing_msg.to_string().as_bytes()))
        .expect("translate outgoing");
    let [Translated::Forward(out_frame)] = out_frames.as_slice() else {
        panic!("expected single outgoing frame");
    };
    let (_, out_body) = std::str::from_utf8(out_frame)
        .unwrap()
        .split_once("\r\n\r\n")
        .unwrap();
    let out_decoded: Value = serde_json::from_str(out_body).unwrap();
    let expected_client_uri = vlie_lsp_protocol::uri::from_path(&client.join("A.java")).0;
    assert_eq!(out_decoded["result"]["uri"], expected_client_uri);
    assert_eq!(out_decoded["result"]["contents"]["value"], raw_daemon_uri);
    assert_eq!(out_decoded["result"]["plain"]["value"], raw_daemon_uri);
    assert_eq!(out_decoded["result"]["text"], raw_daemon_uri);
    assert_eq!(out_decoded["result"]["newText"], raw_daemon_uri);
    assert_eq!(out_decoded["result"]["insertText"], raw_daemon_uri);
    assert_eq!(out_decoded["result"]["message"], raw_daemon_uri);
    assert_eq!(
        out_decoded["result"]["documentation"]["uri"],
        raw_daemon_uri
    );
    assert_eq!(out_decoded["result"]["detail"], raw_daemon_uri);
}

#[test]
fn display_stream_invalid_utf8_preserves_scan_state_and_handles_quoted_json_newlines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let daemon = dir.path().canonicalize().unwrap();
    let paths = mapped_paths(&daemon, Path::new("/workspace"));

    // 1. Regression: invalid UTF-8 on a completed record leaves the stream's
    //    prior pending bytes and parser frame intact so a subsequent valid
    //    chunk completes the buffered prefix cleanly.
    let mut bad = DisplayStream::new(paths.clone());
    assert!(bad.push(b"{\"k\":\"abc").unwrap().is_empty());
    assert!(bad.push(b"\xff\"}\n").is_err());
    let recovered = bad
        .push(b"def\"}\n")
        .expect("valid continuation after error");
    assert_eq!(
        String::from_utf8(recovered.concat()).unwrap(),
        "{\"k\":\"abcdef\"}\n"
    );
    assert!(bad.finish().unwrap().is_empty());

    // 2. Quoted JSON string containing escaped quotes and a raw newline terminates cleanly.
    let mut stream = DisplayStream::new(paths);
    let raw_nl_in_str = b"  \"hello \\\"world\nnext line\n";
    let emitted = stream.push(raw_nl_in_str).expect("quoted raw newline");
    let joined = String::from_utf8(emitted.concat()).unwrap();
    assert_eq!(joined, "  \"hello \\\"world\nnext line\n");
    assert!(stream.finish().unwrap().is_empty());
}

#[tokio::test]
async fn streams_feed_early_stdin_close_and_pump_display_and_silence_deadline() {
    let dir = tempfile::tempdir().expect("tempdir");
    let daemon = dir.path().canonicalize().unwrap();
    let paths = mapped_paths(&daemon, Path::new("/workspace"));

    // 1. Regression: worker closes stdin early while `feed` has an `LspStream` translator.
    //    Subsequent truncated chunk must not cause `feed` to fail on `translator.finish()`.
    let (messages, _outbox) = mpsc::channel(OUTBOX);
    let (chunks, queue) = mpsc::channel(INPUT_WINDOW);
    let (input, call_read) = tokio::io::duplex(CHUNK);
    drop(call_read); // Worker closed stdin immediately.
    let (answers_tx, _answers_rx) = mpsc::channel(4);
    let incoming = LspStream::new(paths.clone(), Direction::Incoming);
    let feed_task = tokio::spawn(feed(
        Box::new(input),
        queue,
        messages,
        Some((incoming, answers_tx)),
    ));
    let frame1 = encode(br#"{"jsonrpc":"2.0","method":"m"}"#);
    chunks.send(frame1).await.unwrap();
    // Send a partial frame after stdin is already closed.
    chunks
        .send(b"Content-Length: 99\r\n\r\n{".to_vec())
        .await
        .unwrap();
    drop(chunks);
    feed_task
        .await
        .expect("feed join")
        .expect("early stdin close must not fail translator finish");

    // 2. `pump` with `OutputTranslation::Display` translates paths and flushes final record at EOF.
    let (messages2, mut outbox2) = mpsc::channel(OUTBOX);
    let (_ended_tx, ended_rx) = watch::channel(false);
    let (output, mut writer) = tokio::io::duplex(CHUNK);
    let display = OutputTranslation::Display(DisplayStream::new(paths.clone()));
    let pump_task = tokio::spawn(pump(
        Box::new(output),
        ClientStream {
            messages: messages2,
            id: 7,
            kind: StreamKind::Stdout,
        },
        ended_rx,
        Some(display),
        None,
    ));
    let daemon_file = daemon.join("A.java").to_string_lossy().replace('\\', "/");
    writer
        .write_all(format!("line {daemon_file}\ntail {daemon_file}").as_bytes())
        .await
        .unwrap();
    drop(writer);
    pump_task.await.unwrap().unwrap();
    let mut combined = Vec::new();
    while let Some(msg) = outbox2.recv().await {
        if let Message::Stream { id, kind, bytes } = msg {
            assert_eq!(id, 7);
            assert_eq!(kind, StreamKind::Stdout);
            combined.extend(bytes);
        }
    }
    assert_eq!(
        String::from_utf8(combined).unwrap(),
        "line /workspace/A.java\ntail /workspace/A.java"
    );

    // 3. `pump` stops cleanly when client drops (`Gone`) and when `ended` fires silence cutoff.
    let (messages3, outbox3) = mpsc::channel(1);
    drop(outbox3);
    let (_ended_tx3, ended_rx3) = watch::channel(false);
    let (output3, mut writer3) = tokio::io::duplex(CHUNK);
    writer3.write_all(b"dropped client\n").await.unwrap();
    pump(
        Box::new(output3),
        ClientStream {
            messages: messages3,
            id: 8,
            kind: StreamKind::Stderr,
        },
        ended_rx3,
        None,
        None,
    )
    .await
    .expect("client gone returns Ok");

    // 4. `ended` flips to true while writer stays open (silent grandchild): `SILENCE` breaks loop.
    let (messages4, _outbox4) = mpsc::channel(OUTBOX);
    let (ended_tx4, ended_rx4) = watch::channel(false);
    let (output4, _kept_open) = tokio::io::duplex(CHUNK);
    ended_tx4.send(true).unwrap();
    pump(
        Box::new(output4),
        ClientStream {
            messages: messages4,
            id: 9,
            kind: StreamKind::Stdout,
        },
        ended_rx4,
        None,
        None,
    )
    .await
    .expect("silence deadline ends pump cleanly");
}
