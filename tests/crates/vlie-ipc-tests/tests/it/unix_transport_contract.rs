// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Endpoints whose peer isn't this crate: sockets left behind, files in their place, and listeners
//! whose queue is full.

use std::fs;
use std::io::ErrorKind;

use tokio::net::UnixListener;
use vlie_ipc::{Endpoint, EndpointState};

use super::directories::{private_directory, socket_of};

#[tokio::test]
async fn a_probe_tells_what_lies_at_the_endpoint() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("probe", directory.path()).unwrap();
    let path = &socket_of(&endpoint);
    // Without the run directory, and with an empty one.
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);
    endpoint.create_run_dir().unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);

    let served = UnixListener::bind(path).unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Live);
    drop(served);
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Stale);
    assert!(endpoint.bind().is_err(), "a stale socket is left in place");

    fs::remove_file(path).unwrap();
    fs::write(path, "kept").unwrap();
    let error = endpoint.probe().await.unwrap_err();
    assert_ne!(error.kind(), ErrorKind::NotFound, "{error}");
    #[cfg(target_os = "linux")]
    assert_eq!(error.kind(), ErrorKind::InvalidData, "{error}");
    fs::remove_file(path).unwrap();
    fs::create_dir(path).unwrap();
    assert!(endpoint.probe().await.is_err());
}

/// Only what no daemon serves is removed.
#[tokio::test]
async fn only_a_stale_socket_is_removed() {
    let directory = private_directory();
    let endpoint = Endpoint::in_directory("stale", directory.path()).unwrap();
    endpoint.remove_stale().await.unwrap();

    let listener = endpoint.bind().unwrap();
    endpoint.remove_stale().await.unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Live);
    drop(listener);

    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Stale);
    endpoint.remove_stale().await.unwrap();
    assert!(!socket_of(&endpoint).exists());

    fs::write(socket_of(&endpoint), "kept").unwrap();
    assert!(endpoint.remove_stale().await.is_err());
    assert_eq!(fs::read(socket_of(&endpoint)).unwrap(), b"kept");
}

#[cfg(target_os = "linux")]
mod full_queue {
    use std::pin::pin;
    use std::time::Duration;

    use futures_util::poll;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{UnixListener, UnixStream};
    use vlie_ipc::{
        Address, Channel, Endpoint, EndpointState, Error, IPC_PROTOCOL_VERSION, connect_at,
    };

    use super::{private_directory, socket_of};
    use crate::wire_fixture::{accepted, hello, range};

    /// A listener at `path` with one place in its queue, and the client that takes it.
    async fn full(path: &std::path::Path) -> (UnixListener, UnixStream) {
        let listener = UnixListener::bind(path).unwrap();
        // On Linux a backlog of zero leaves one place.
        rustix::net::listen(&listener, 0).unwrap();
        let queued = UnixStream::connect(path).await.unwrap();
        let error = UnixStream::connect(path).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        (listener, queued)
    }

    /// Checks that `client` waits while the queue is full, and is served once it has a place.
    async fn is_served_later(
        listener: &UnixListener,
        client: impl Future<Output = Result<Channel, Error>>,
    ) {
        let mut waiting = pin!(client);
        assert!(poll!(waiting.as_mut()).is_pending());
        let _first = listener.accept().await.unwrap();
        let serve = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let versions = range(IPC_PROTOCOL_VERSION, IPC_PROTOCOL_VERSION);
            let mut said = vec![0; hello("build", versions, "").len()];
            socket.read_exact(&mut said).await.unwrap();
            socket
                .write_all(&accepted(IPC_PROTOCOL_VERSION))
                .await
                .unwrap();
        };
        let (client, ()) = tokio::join!(waiting, serve);
        client.unwrap();
    }

    #[tokio::test]
    async fn full_backlog_is_live_and_connect_retries() {
        let directory = private_directory();
        let endpoint = Endpoint::in_directory("build", directory.path()).unwrap();
        let own = Endpoint::in_directory("build", directory.path()).unwrap();
        endpoint.create_run_dir().unwrap();
        let (listener, _queued) = full(&socket_of(&endpoint)).await;
        assert_eq!(own.probe().await.unwrap(), EndpointState::Live);
        is_served_later(&listener, endpoint.connect()).await;
    }

    #[tokio::test]
    async fn addressed_socket_retries_a_full_backlog() {
        let directory = private_directory();
        let path = directory.path().join("addressed.sock");
        let (listener, _queued) = full(&path).await;
        is_served_later(&listener, connect_at(&Address::Unix(path), "build", None)).await;
    }

    /// The wait for a place counts against the time of the client.
    #[tokio::test]
    async fn a_client_gives_up_on_a_queue_that_stays_full() {
        let directory = private_directory();
        let path = directory.path().join("addressed.sock");
        let (_listener, _queued) = full(&path).await;
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        let client = connect_at(&Address::Unix(path), "build", None).await;
        assert!(matches!(client, Err(Error::Timeout)));
        assert_eq!(
            started.elapsed().as_secs(),
            Duration::from_secs(5).as_secs()
        );
    }
}
