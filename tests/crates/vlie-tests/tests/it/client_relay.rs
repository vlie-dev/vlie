// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::daemon::Method;

use std::io;
use vlie::client::Forwarding;
use vlie::client::relay::{End, converse, end_of, interrupts, lost_output, unstarted};
use vlie::daemon::{self, CALL_ID, INPUT_WINDOW, Outcome};
use vlie_ipc::{Message, StreamKind};

/// REQ-0722: a command can be done, and the daemon's side of the connection
/// closed, before the client has said that it sends no input. Its answer
/// counts all the same.
#[tokio::test]
async fn an_answer_counts_when_the_connection_closed_behind_it() {
    let directory = tempfile::tempdir().unwrap();
    // Under a lax umask the directory would be open to others.
    #[cfg(unix)]
    std::fs::set_permissions(
        directory.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let endpoint = vlie_ipc::Endpoint::in_directory("relay", directory.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let listener = endpoint.bind().unwrap();
    let serve = async {
        let incoming = listener.accept().await.unwrap();
        let (mut to_client, _from_client) = incoming.handshake().await.unwrap().split();
        let response = Message::Response {
            id: CALL_ID,
            payload: daemon::to_payload(&Outcome::Exited(7)).unwrap(),
        };
        to_client.send(&response).await.unwrap();
    };
    let (channel, ()) = tokio::join!(endpoint.connect(), serve);
    let (to_daemon, from_daemon) = channel.unwrap().split();

    let forwarding = Forwarding::new(Method::Command, false, false, false);
    let interrupts = interrupts::Interrupts::listen().unwrap();
    let end = converse(to_daemon, from_daemon, forwarding, interrupts).await;
    assert!(matches!(end, Ok(End::Exited(7))), "{:?}", end.err());
}

#[tokio::test]
async fn a_closed_connection_is_unstarted_only_before_progress() {
    for started in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(
            directory.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let endpoint =
            vlie_ipc::Endpoint::in_directory("relay-close", directory.path()).unwrap();
        endpoint.create_run_dir().unwrap();
        let listener = endpoint.bind().unwrap();
        let serve = async {
            let (mut to_client, _from_client) = listener
                .accept()
                .await
                .unwrap()
                .handshake()
                .await
                .unwrap()
                .split();
            if started {
                to_client
                    .send(&daemon::input_credit(INPUT_WINDOW).unwrap())
                    .await
                    .unwrap();
            }
        };
        let (channel, ()) = tokio::join!(endpoint.connect(), serve);
        let (to_daemon, from_daemon) = channel.unwrap().split();
        let forwarding = Forwarding::new(Method::Command, false, false, false);
        let interrupts = interrupts::Interrupts::listen().unwrap();
        let end = converse(to_daemon, from_daemon, forwarding, interrupts).await;
        if started {
            assert!(end.is_err());
        } else {
            assert!(matches!(end, Ok(End::Unstarted(_))));
        }
    }
}

#[test]
fn unstarted_outcome_and_lost_output_classify_every_branch() {
    let started_lost = unstarted("worker crashed".into(), true, false);
    assert!(
        matches!(started_lost, End::Failed(ref msg) if msg.contains("the daemon lost the command: worker crashed"))
    );

    let interrupted_before_start = unstarted("ignored".into(), false, true);
    #[cfg(unix)]
    assert!(matches!(
        interrupted_before_start,
        End::Signaled(sig) if sig == signal_hook::consts::SIGINT
    ));
    #[cfg(windows)]
    assert!(matches!(
        interrupted_before_start,
        End::Exited(code) if code == vlie::handoff::console::INTERRUPTED_EXIT
    ));

    let plain_unstarted = unstarted("busy".into(), false, false);
    assert!(matches!(plain_unstarted, End::Unstarted(ref r) if r == "busy"));

    let cmd = Forwarding::new(Method::Command, false, false, false);
    assert!(matches!(
        end_of(Outcome::ReconnectLsp, cmd),
        End::Failed(ref m) if m.contains("stopped the language server session")
    ));
    assert!(matches!(
        end_of(Outcome::Refused("outside root".into()), cmd),
        End::Failed(ref m) if m.contains("refused the command: outside root")
    ));
    assert!(matches!(
        end_of(Outcome::Unstarted("early".into()), cmd),
        End::Failed(ref m) if m == "early"
    ));

    let broken = io::Error::new(io::ErrorKind::BrokenPipe, "pipe closed");
    #[cfg(unix)]
    assert!(matches!(
        lost_output(StreamKind::Stdout, &broken, cmd),
        End::Signaled(sig) if sig == signal_hook::consts::SIGPIPE
    ));
    let mcp = Forwarding::new(Method::Command, false, false, true);
    assert!(matches!(
        lost_output(StreamKind::Stdout, &broken, mcp),
        End::Failed(ref m) if m.contains("could not write to stdout")
    ));
    let watch = Forwarding::new(Method::Command, false, true, true);
    assert!(matches!(
        lost_output(StreamKind::Stderr, &broken, watch),
        End::Failed(ref m) if m.contains("failed to write the check's output")
    ));
}
