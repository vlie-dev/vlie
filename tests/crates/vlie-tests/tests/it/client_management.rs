// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie::cli::{DaemonCommand, LogFormat, OutputFormat};
use vlie::client::management::{
    ask, check_local_administration, manage, record_trace, render, write_sessions,
};
use vlie::daemon::{self, Control, ControlReply};
use vlie_ipc::{Channel, Message};

#[test]
fn write_sessions_handles_non_ascii_repo_group_without_panicking() {
    let session = daemon::SessionInfo {
        root: "/work".to_owned(),
        kind: daemon::SessionKind::Check,
        busy: false,
        hibernated: false,
        files: Some(12),
        memory_bytes: None,
        repo_group: Some("ééééé".to_owned()),
        shared_entries: None,
        delta_files: None,
    };
    let mut out = Vec::new();
    write_sessions(&mut out, &[session]).unwrap();
    let rendered = String::from_utf8(out).unwrap();
    assert!(rendered.contains("group éééé\t"), "{rendered}");
}

async fn channel_pair() -> (tempfile::TempDir, Channel, Channel) {
    let directory = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        directory.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let endpoint = vlie_ipc::Endpoint::in_directory("mgmt-test", directory.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let listener = endpoint.bind().unwrap();
    let (client, server) = tokio::join!(endpoint.connect(), async {
        listener.accept().await.unwrap().handshake().await.unwrap()
    });
    (directory, client.unwrap(), server)
}

#[test]
fn remote_daemon_administration_is_refused() {
    assert_eq!(
        check_local_administration(true).unwrap_err(),
        "remote daemon administration is unavailable"
    );
    assert!(check_local_administration(false).is_ok());
    assert_eq!(
        manage(
            DaemonCommand::Status,
            OutputFormat::Text,
            true,
            None,
            false,
            LogFormat::Human
        ),
        2
    );
}

#[tokio::test]
async fn ask_and_record_trace_report_missing_daemon_replies() {
    // `ask` fails when the daemon closes without answering.
    let (_dir, mut client, server) = channel_pair().await;
    let ((), err) = tokio::join!(
        async {
            let mut server = server;
            let _ = server.receive().await;
            drop(server);
        },
        ask(&mut client, &Control::Status)
    );
    assert_eq!(
        err.unwrap_err(),
        "daemon did not answer the administration request"
    );

    // `record_trace` fails when the daemon closes before confirming start.
    let (_dir, client, server) = channel_pair().await;
    let ((), err) = tokio::join!(
        async {
            let mut server = server;
            let _ = server.receive().await;
            drop(server);
        },
        record_trace(
            client,
            PathBuf::from("trace.json"),
            Some(1),
            OutputFormat::Text
        )
    );
    assert_eq!(err.unwrap_err(), "daemon did not start trace recording");

    // `record_trace` fails when the daemon closes mid-recording.
    let (_dir, client, server) = channel_pair().await;
    let ((), err) = tokio::join!(
        async {
            let mut server = server;
            let _ = server.receive().await;
            server
                .send(&Message::Progress {
                    id: daemon::CALL_ID,
                    payload: Vec::new(),
                })
                .await
                .unwrap();
            drop(server);
        },
        record_trace(
            client,
            PathBuf::from("trace.json"),
            None,
            OutputFormat::Text
        )
    );
    assert_eq!(
        err.unwrap_err(),
        "daemon closed before finishing trace recording"
    );

    // `record_trace` fails when the daemon does not confirm completion after Cancel.
    let (_dir, client, server) = channel_pair().await;
    let ((), err) = tokio::join!(
        async {
            let mut server = server;
            let _ = server.receive().await;
            server
                .send(&Message::Progress {
                    id: daemon::CALL_ID,
                    payload: Vec::new(),
                })
                .await
                .unwrap();
            let _ = server.receive().await; // Cancel
            drop(server);
        },
        record_trace(
            client,
            PathBuf::from("trace.json"),
            Some(0),
            OutputFormat::Text
        )
    );
    assert_eq!(err.unwrap_err(), "daemon did not confirm trace completion");
}

#[test]
fn render_reports_unexpected_buffer_and_error_replies() {
    let err = render(ControlReply::BufferPaths(Vec::new()), OutputFormat::Text)
        .expect_err("buffer reply is unexpected for CLI administration");
    assert!(
        err.to_string().contains("unexpected editor buffers"),
        "{err}"
    );

    let err = render(ControlReply::Error("cannot gc".into()), OutputFormat::Text)
        .expect_err("daemon error reply must fail");
    assert!(err.to_string().contains("cannot gc"), "{err}");
}

#[tokio::test]
async fn administration_sends_the_requested_control_and_validates_replies() {
    for (reply, valid) in [
        (daemon::to_payload(&ControlReply::Done).unwrap(), true),
        (vec![255], false),
    ] {
        let (_dir, mut client, mut server) = channel_pair().await;
        let serve = async {
            let Some(Message::Request {
                id,
                method,
                payload,
            }) = server.receive().await.unwrap()
            else {
                panic!("missing control request")
            };
            assert_eq!(id, daemon::CALL_ID);
            assert_eq!(method, daemon::CONTROL_METHOD);
            assert!(matches!(
                daemon::from_payload::<Control>(&payload).unwrap(),
                Control::Gc
            ));
            server
                .send(&Message::Response { id, payload: reply })
                .await
                .unwrap();
        };
        let ((), result) = tokio::join!(serve, ask(&mut client, &Control::Gc));
        if valid {
            assert!(matches!(result, Ok(ControlReply::Done)));
        } else {
            assert!(result.is_err());
        }
    }
}

#[tokio::test]
async fn a_trace_can_finish_before_progress_or_after_cancellation() {
    for immediate in [true, false] {
        let (_dir, client, mut server) = channel_pair().await;
        let output = PathBuf::from("trace.json");
        let serve = async {
            let Some(Message::Request {
                id,
                method,
                payload,
            }) = server.receive().await.unwrap()
            else {
                panic!("missing trace request")
            };
            assert_eq!(id, daemon::CALL_ID);
            assert_eq!(method, daemon::CONTROL_METHOD);
            assert!(
                matches!(daemon::from_payload::<Control>(&payload).unwrap(), Control::Trace { output } if output == "trace.json")
            );
            if !immediate {
                server
                    .send(&Message::Progress {
                        id,
                        payload: Vec::new(),
                    })
                    .await
                    .unwrap();
                assert!(matches!(
                    server.receive().await.unwrap(),
                    Some(Message::Cancel {
                        id: daemon::CALL_ID
                    })
                ));
            }
            server
                .send(&Message::Response {
                    id,
                    payload: daemon::to_payload(&ControlReply::Done).unwrap(),
                })
                .await
                .unwrap();
        };
        let ((), result) = tokio::join!(
            serve,
            record_trace(client, output, Some(0), OutputFormat::Json)
        );
        assert_eq!(result.unwrap(), 0);
    }
}
