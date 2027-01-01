// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ipc::*;
use vlie_ipc::wire::{Handshake, Hello, framed, receive, send};

use std::pin::pin;

use futures_util::{StreamExt as _, poll};

struct TestEndpoint(Endpoint);

impl TestEndpoint {
    fn new(case: &str) -> Self {
        Self(Endpoint::for_build(&format!("{case}-{}", std::process::id())).unwrap())
    }
}

#[cfg(unix)]
impl Drop for TestEndpoint {
    fn drop(&mut self) {
        drop(std::fs::remove_file(self.0.socket_path()));
    }
}

#[tokio::test]
async fn mismatched_build_receives_only_a_refusal() {
    let endpoint = TestEndpoint::new("test-mismatch");
    let listener = endpoint.0.bind().unwrap();
    let client = async {
        // Connect directly to the real listener's address with a conflicting Hello.
        let mut socket = framed(endpoint.0.connect_stream().await.unwrap());
        send(&mut socket, &Hello::new("other", SUPPORTED_VERSIONS, ""))
            .await
            .unwrap();
        assert_eq!(
            receive(&mut socket).await.unwrap(),
            Some(Handshake::Refuse(Refusal::Build))
        );
        assert_eq!(receive::<Message, _>(&mut socket).await.unwrap(), None);
    };
    let (server, ()) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        client,
    );
    assert!(matches!(server, Err(Error::Refused(Refusal::Build))));
}

#[tokio::test]
async fn overlapping_version_ranges_meet_at_the_highest_common_version() {
    let endpoint = TestEndpoint::new("test-overlap");
    let listener = endpoint.0.bind().unwrap();
    let newer = VersionRange {
        min: MIN_IPC_PROTOCOL_VERSION,
        max: IPC_PROTOCOL_VERSION + 3,
    };
    let client = async {
        let stream = endpoint.0.connect_stream().await.unwrap();
        let hello = Hello::new(endpoint.0.build_id(), newer, "");
        Channel::connect(stream, &hello).await
    };
    let (server, client) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        client,
    );
    assert_eq!(server.unwrap().version(), IPC_PROTOCOL_VERSION);
    assert_eq!(client.unwrap().version(), IPC_PROTOCOL_VERSION);
}

#[tokio::test]
async fn protocol_refusal_reaches_both_peers() {
    let endpoint = TestEndpoint::new("test-version");
    let listener = endpoint.0.bind().unwrap();
    let client = async {
        let stream = endpoint.0.connect_stream().await.unwrap();
        let newer = VersionRange {
            min: IPC_PROTOCOL_VERSION + 1,
            max: IPC_PROTOCOL_VERSION + 2,
        };
        let hello = Hello::new(endpoint.0.build_id(), newer, "");
        Channel::connect(stream, &hello).await
    };
    let (server, client) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        client,
    );
    for side in [server.err().unwrap(), client.err().unwrap()] {
        let message = side.to_string();
        let ranges = format!(
            "the client speaks {}..{}, the daemon {MIN_IPC_PROTOCOL_VERSION}..{IPC_PROTOCOL_VERSION}",
            IPC_PROTOCOL_VERSION + 1,
            IPC_PROTOCOL_VERSION + 2,
        );
        assert!(message.contains(&ranges), "{message}");
    }
}

#[tokio::test]
async fn silent_client_does_not_delay_a_second_handshake() {
    let endpoint = TestEndpoint::new("test-silent-client");
    let listener = endpoint.0.bind().unwrap();
    let silent = endpoint.0.connect_stream().await.unwrap();
    let incoming = listener.accept().await.unwrap();
    let mut stalled = pin!(incoming.handshake());
    assert!(poll!(stalled.as_mut()).is_pending());

    let (server, client) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        endpoint.0.connect(),
    );
    assert!(server.is_ok());
    assert!(client.is_ok());

    tokio::time::pause();
    tokio::time::advance(HANDSHAKE_TIMEOUT).await;
    assert!(matches!(stalled.await, Err(Error::Timeout)));
    drop(silent);
}

#[tokio::test]
async fn client_times_out_without_a_handshake_reply() {
    let endpoint = TestEndpoint::new("test-silent-server");
    let listener = endpoint.0.bind().unwrap();
    let silent = async {
        let mut socket = framed(listener.accept_stream().await.unwrap());
        assert!(socket.next().await.unwrap().is_ok());
        tokio::time::pause();
        tokio::time::advance(HANDSHAKE_TIMEOUT).await;
        socket
    };
    // Keep the accepted socket alive through the timeout.
    let (client, _silent) = tokio::join!(endpoint.0.connect(), silent);
    assert!(matches!(client, Err(Error::Timeout)));
}

/// REQ-0771: a client finds a daemon that left as unserved, whether its socket is gone or its
/// queue closed with the client still in it.
#[cfg(unix)]
#[tokio::test]
async fn a_closed_listener_leaves_the_endpoint_unserved() {
    let endpoint = TestEndpoint::new("test-close");
    let listener = endpoint.0.bind().unwrap();
    let queued = endpoint.0.connect_stream().await.unwrap();
    listener.close().unwrap();

    let hello = Hello::new(endpoint.0.build_id(), SUPPORTED_VERSIONS, "");
    let queued = Channel::connect(queued, &hello)
        .await
        .err()
        .unwrap();
    assert!(queued.is_unserved(), "{queued}");
    assert_eq!(endpoint.0.probe().await.unwrap(), EndpointState::Absent);
    let absent = endpoint.0.connect().await.err().unwrap();
    assert!(absent.is_unserved(), "{absent}");
}
