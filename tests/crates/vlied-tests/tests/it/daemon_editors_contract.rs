// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tokio::task::JoinHandle;
use vlie_ipc::{Address, Channel, Listener, Token, connect_at};

use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use vlie::daemon::{OverlayAnswer, OverlayQuery};
use vlie_ipc::Message;
use vlie_lsp_session::session::{SessionEndpoint, WorkspaceActor};
use vlied::daemon::editors::*;

#[test]
fn shared_editor_writers_are_selected_once_in_registration_order() {
    let editors = Editors::default();
    let writers: Vec<_> = (0..4).map(|_| WorkspaceActor::new().unwrap()).collect();
    let mut endpoints = Vec::new();
    for writer in writers.iter().cycle().take(32) {
        let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
        endpoint.set_actor(writer.clone());
        editors.serve(&endpoint);
        endpoints.push(endpoint);
    }
    let unattached = SessionEndpoint::new(|_, _, _| Ok(()));
    editors.serve(&unattached);
    let disconnected = SessionEndpoint::new(|_, _, _| Ok(()));
    disconnected.set_actor(WorkspaceActor::new().unwrap());
    editors.serve(&disconnected);
    drop(disconnected);

    let (selected, lookups) =
        crate::count_trace_target("vlied::daemon::editors::writer_lookup", || {
            editors.served_writers()
        });
    assert_eq!(selected.len(), writers.len());
    assert!(
        selected
            .iter()
            .zip(&writers)
            .all(|(a, b)| Arc::ptr_eq(a, b))
    );
    assert_eq!(lookups, endpoints.len());
}

struct Registration {
    editors: Arc<Editors>,
    worker: Channel,
    stop: watch::Sender<bool>,
    daemon: JoinHandle<()>,
}

/// A listener on a loopback port the system names as free, and its address. Another process can
/// take the port before it is bound, and then the next one is tried.
async fn listening(token: &Token) -> (Listener, Address) {
    loop {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("tcp://{}", free.local_addr().unwrap())
            .parse()
            .unwrap();
        drop(free);
        match Listener::bind_at(&address, Some(token.clone())).await {
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {}
            bound => return (bound.unwrap(), address),
        }
    }
}

/// A registered worker whose end of the connection the test drives.
async fn registration() -> Registration {
    let token = Token::new("token").unwrap();
    let (listener, address) = listening(&token).await;
    let editors = Arc::new(Editors::with_patience(Duration::from_millis(500)));
    let (stop, stopping) = watch::channel(false);
    let served = Arc::clone(&editors);
    let daemon = tokio::spawn(async move {
        let channel = listener.accept().await.unwrap().handshake().await.unwrap();
        let (mut sender, mut receiver) = channel.split();
        served
            .register(1, &mut sender, &mut receiver, stopping)
            .await;
    });
    let mut worker = connect_at(&address, "test", Some(&token)).await.unwrap();
    assert!(matches!(
        worker.receive().await.unwrap(),
        Some(Message::Progress { .. })
    ));
    Registration {
        editors,
        worker,
        stop,
        daemon,
    }
}

fn ask(editors: &Arc<Editors>, path: &str) -> JoinHandle<Answer> {
    let editors = Arc::clone(editors);
    let paths = vec![OsString::from(path)];
    tokio::spawn(async move { editors.unsaved(paths).await })
}

async fn query(worker: &mut Channel) -> OverlayQuery {
    match worker.receive().await.unwrap() {
        Some(Message::Progress { payload, .. }) => vlie::daemon::from_payload(&payload).unwrap(),
        other => panic!("no query: {other:?}"),
    }
}

async fn send(worker: &mut Channel, payload: Vec<u8>) {
    worker
        .send(&Message::Progress { id: 1, payload })
        .await
        .unwrap();
}

/// Answer the next query with one held file.
async fn assert_answers(registration: &mut Registration) {
    let asked = ask(&registration.editors, "/a");
    let query = query(&mut registration.worker).await;
    let held = vec![(OsString::from("/a"), "session".to_owned())];
    let answer = OverlayAnswer {
        number: query.number,
        held: held.clone(),
    };
    let payload = vlie::daemon::to_payload(&answer).unwrap();
    send(&mut registration.worker, payload).await;
    assert_eq!(asked.await.unwrap(), Ok(held));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_does_not_answer_refuses_and_stays_registered() {
    let mut registration = registration().await;
    let asked = ask(&registration.editors, "/a");
    let _unanswered = query(&mut registration.worker).await;

    let refused = asked.await.unwrap().unwrap_err();

    assert!(refused.contains("didn't answer"), "{refused}");
    assert_answers(&mut registration).await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_worker_that_stops_reading_cannot_block_a_query_or_probe() {
    use std::os::unix::fs::PermissionsExt as _;
    let directory = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap();
    let endpoint =
        vlie_ipc::Endpoint::in_directory("overlay-backpressure", directory.path()).unwrap();
    let listener = endpoint.bind().unwrap();
    let (server, worker) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await.unwrap() },
        endpoint.connect(),
    );
    let worker = worker.unwrap();
    let (mut sender, mut receiver) = server.split();
    let mut connection = Connection::new(1, &mut sender, &mut receiver, Duration::from_millis(100));
    // The worker is alive but does not drain its socket. A frame well
    // within the wire limit exceeds the Unix socket's send buffer.
    let path = OsString::from("a".repeat(3 * 1024 * 1024));
    let refused = tokio::time::timeout(Duration::from_secs(60), connection.ask(vec![path]))
        .await
        .expect("the query deadline includes sending")
        .unwrap()
        .unwrap_err();
    assert!(refused.contains("didn't accept"), "{refused}");
    assert!(
        tokio::time::timeout(Duration::from_secs(60), connection.probe())
            .await
            .expect("probing is bounded")
    );
    drop(worker);
    assert!(!connection.probe().await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_answer_refuses_and_stays_registered() {
    let mut registration = registration().await;
    let asked = ask(&registration.editors, "/a");
    let _query = query(&mut registration.worker).await;
    send(&mut registration.worker, vec![0xff; 3]).await;

    assert!(asked.await.unwrap().is_err());
    assert_answers(&mut registration).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_query_too_large_to_send_refuses_and_stays_registered() {
    let mut registration = registration().await;
    let huge = "a".repeat(9 * 1024 * 1024);

    assert!(ask(&registration.editors, &huge).await.unwrap().is_err());

    assert_answers(&mut registration).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_protocol_error_refuses_every_later_query_while_the_worker_runs() {
    let mut registration = registration().await;
    let asked = ask(&registration.editors, "/a");
    let _query = query(&mut registration.worker).await;
    registration
        .worker
        .send(&Message::Cancel { id: 1 })
        .await
        .unwrap();

    assert!(asked.await.unwrap().is_err());
    assert!(ask(&registration.editors, "/a").await.unwrap().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_leaves_holds_nothing() {
    let Registration {
        editors,
        mut worker,
        daemon,
        stop: _stop,
    } = registration().await;
    let asked = ask(&editors, "/a");
    let _query = query(&mut worker).await;
    drop(worker);

    assert_eq!(asked.await.unwrap(), Ok(Vec::new()));
    daemon.await.unwrap();
    assert_eq!(ask(&editors, "/a").await.unwrap(), Ok(Vec::new()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draining_daemon_still_asks_and_then_lets_go() {
    let mut registration = registration().await;
    registration.stop.send_replace(true);
    assert_answers(&mut registration).await;

    tokio::time::timeout(Duration::from_secs(60), registration.daemon)
        .await
        .expect("the registration ends")
        .unwrap();
}
