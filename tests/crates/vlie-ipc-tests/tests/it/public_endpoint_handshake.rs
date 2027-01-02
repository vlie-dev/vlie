// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The local endpoint of one user and build, over the transport of the platform.

use std::io::ErrorKind;
use std::path::Path;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use futures_util::poll;
#[cfg(unix)]
use vlie_ipc::Refusal;
use vlie_ipc::{Endpoint, EndpointState, Error, Message};

use super::directories::private_directory;
#[cfg(unix)]
use super::directories::socket_of;

/// A build ID holds a version, a commit and a profile, in any characters.
#[test]
fn build_id_cannot_change_endpoint_components() {
    let mut names = Vec::new();
    for id in [
        "0.0.1+abc.debug.store1",
        "../build",
        r"other\build",
        "å",
        "",
        &"b".repeat(500),
    ] {
        let lock = Endpoint::for_build(id).unwrap().lock_path();
        let name = lock.file_name().unwrap().to_str().unwrap().to_owned();
        let digest = name
            .strip_prefix("vlied-")
            .and_then(|name| name.strip_suffix(".lock"))
            .unwrap();
        assert_eq!(digest.len(), 32, "{id:?}: {name}");
        assert!(
            digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{id:?}: {name}"
        );
        names.push(name);
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 6);
}

#[test]
fn a_build_has_one_endpoint_in_each_directory() {
    let (one, other) = (private_directory(), private_directory());
    let lock = |build: &str, parent: &Path| {
        let endpoint = Endpoint::in_directory(build, parent).unwrap();
        assert_eq!(endpoint.run_dir().file_name().unwrap(), "vlie");
        assert_eq!(endpoint.lock_path().parent(), Some(endpoint.run_dir()));
        endpoint.lock_path()
    };
    assert_eq!(lock("a", one.path()), lock("a", one.path()));
    assert_ne!(lock("a", one.path()), lock("b", one.path()));
    assert_ne!(lock("a", one.path()), lock("a", other.path()));
    assert_eq!(
        lock("a", one.path()).file_name(),
        lock("a", other.path()).file_name()
    );
}

#[test]
fn an_endpoint_needs_an_absolute_directory_that_exists() {
    let error = Endpoint::in_directory("build", Path::new("relative")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    let error = Endpoint::in_directory("build", Path::new("")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    let missing = private_directory().path().join("missing");
    let error = Endpoint::in_directory("build", &missing).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

/// Both ends of one user reach each other, which is what the check of the peer's user must admit
/// with the credentials of the real system.
#[tokio::test]
async fn a_client_of_the_same_user_and_build_exchanges_messages() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("build", directory.path()).unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);
    let listener = endpoint.bind().unwrap();
    assert!(endpoint.bind().is_err(), "a served endpoint is not taken");

    let message = Message::Cancel { id: 3 };
    let daemon = async {
        let mut channel = listener.accept().await.unwrap().handshake().await.unwrap();
        let received = channel.receive().await.unwrap().unwrap();
        channel.send(&received).await.unwrap();
    };
    let client = async {
        let mut channel = endpoint.connect().await.unwrap();
        channel.send(&message).await.unwrap();
        assert_eq!(channel.receive().await.unwrap(), Some(message.clone()));
    };
    tokio::join!(daemon, client);

    listener.close().unwrap();
}

/// Two builds have endpoints of their own, so only a successor at the same name meets this.
#[cfg(unix)]
#[tokio::test]
async fn a_local_endpoint_refuses_a_client_of_another_build() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("build", directory.path()).unwrap();
    let other = Endpoint::in_directory("other", directory.path()).unwrap();
    let listener = endpoint.bind().unwrap();
    std::os::unix::fs::symlink(socket_of(&endpoint), socket_of(&other)).unwrap();
    let (daemon, client) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        other.connect(),
    );
    assert!(matches!(daemon, Err(Error::Refused(Refusal::Build))));
    assert!(matches!(client, Err(Error::Refused(Refusal::Build))));
}

#[tokio::test]
async fn client_times_out_without_a_handshake_reply() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("silent", directory.path()).unwrap();
    let listener = endpoint.bind().unwrap();
    let mut client = pin!(endpoint.connect());
    let _silent = tokio::select! {
        _ = client.as_mut() => panic!("nothing was answered"),
        incoming = listener.accept() => incoming.unwrap(),
    };
    assert!(poll!(client.as_mut()).is_pending());
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(2500)).await;
    assert!(poll!(client.as_mut()).is_pending());
    // A timer rounds its deadline up to a millisecond.
    tokio::time::advance(Duration::from_millis(2502)).await;
    // A wait would jump to any later deadline.
    assert!(matches!(
        poll!(client.as_mut()),
        Poll::Ready(Err(Error::Timeout))
    ));
}

/// A daemon that lost its socket path to a successor must not remove the successor's.
#[cfg(unix)]
#[tokio::test]
async fn closing_keeps_a_successors_socket() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("successor", directory.path()).unwrap();
    let first = endpoint.bind().unwrap();
    std::fs::remove_file(socket_of(&endpoint)).unwrap();
    let second = endpoint.bind().unwrap();
    first.close().unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Live);
    // A socket that is gone already is no error, and another failure is one.
    std::fs::remove_file(socket_of(&endpoint)).unwrap();
    second.close().unwrap();
    let third = endpoint.bind().unwrap();
    std::fs::remove_dir_all(endpoint.run_dir()).unwrap();
    std::fs::write(endpoint.run_dir(), "").unwrap();
    assert_eq!(third.close().unwrap_err().kind(), ErrorKind::NotADirectory);
}

/// REQ-0771: a client finds a daemon that left as unserved, whether its socket is gone or its
/// queue closed with the client still in it.
#[cfg(unix)]
#[tokio::test]
async fn a_closed_listener_leaves_the_endpoint_unserved() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("close", directory.path()).unwrap();
    let listener = endpoint.bind().unwrap();
    let mut queued = pin!(endpoint.connect());
    assert!(poll!(queued.as_mut()).is_pending());
    listener.close().unwrap();

    let queued = queued.await.err().unwrap();
    assert!(queued.is_unserved(), "{queued}");
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);
    let absent = endpoint.connect().await.err().unwrap();
    assert!(absent.is_unserved(), "{absent}");
}
