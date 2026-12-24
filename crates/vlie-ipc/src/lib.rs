// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-user local IPC for Vlie processes.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A deep workspace can exchange every message family. | error path that no source file can reach | REQ-0769 | `tests/local.rs::deep_workspace_round_trips_all_messages` |
//! | Unix rejects a peer before sending any bytes. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::rejected_peer_gets_no_answer` |
//! | The Windows descriptor grants access to the named SID only. | error path that no source file can reach | REQ-0770 | `sys::windows::tests::pipe_dacl_has_only_the_owner_ace` |
//! | Leaving a Unix socket behind does not make it live. | error path that no source file can reach | REQ-0771 | `tests/local.rs::dead_unix_listener_leaves_a_stale_endpoint` |
//! | A build mismatch ends the connection after an explicit refusal. | error path that no source file can reach | REQ-0768 | `tests::mismatched_build_receives_only_a_refusal` |
//! | The frame prefix is a four-byte network-order payload length. | a pure data structure or algorithm | — | `wire::tests::cancellation_has_a_big_endian_length_prefix` |
//! | Oversized, truncated, and trailing data fail decoding. | error path that no source file can reach | — | `wire::tests::rejects_oversized_truncated_and_trailing_frames` |
//! | Build IDs cannot change path components. | error path that no source file can reach | REQ-0769 | `tests::build_id_cannot_change_endpoint_components` |
//! | The runtime directory rejects broad permissions and symlinks. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::runtime_directory_rejects_broad_permissions_and_symlinks` |
//! | Overlong runtime paths fall back to a short socket address. | error path that no source file can reach | REQ-0769 | `sys::unix::tests::oversized_runtime_paths_fall_back_to_short_socket_path` |
//! | The runtime directory rejects a writable, non-sticky ancestor. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::runtime_directory_rejects_an_untrusted_ancestor` |
//! | A full Linux backlog stays live and connection attempts retry. | concurrency or cancellation | REQ-0771 | `sys::unix::tests::full_backlog_is_live_and_connect_retries` |
//! | A protocol mismatch is surfaced as a refusal by both peers. | error path that no source file can reach | — | `tests::protocol_refusal_reaches_both_peers` |
//! | A silent peer times out without delaying a second handshake. | concurrency or cancellation | — | `tests::silent_client_does_not_delay_a_second_handshake` |
//! | A client times out when a server fails to answer Hello. | concurrency or cancellation | — | `tests::client_times_out_without_a_handshake_reply` |

use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::{Instant, timeout, timeout_at};

mod sys;
mod wire;

use sys::{LocalAddress as _, LocalListener as _};

pub use wire::{Channel, Message, Receiver, Refusal, Sender, StreamKind};

/// The wire version advertised in the opening handshake.
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// Leave time for a local exchange while bounding resources held by silent peers.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Leave room for the runtime directory, filename affixes, and NUL in a Unix socket address.
const MAX_BUILD_ID_LEN: usize = 48;

/// A build-specific address for the current user, independent of the workspace.
#[derive(Debug)]
pub struct Endpoint {
    address: sys::Address,
    build_id: String,
}

impl Endpoint {
    /// Resolve the local address for a build ID of 1–48 lowercase ASCII letters, digits,
    /// hyphens, or underscores.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid ID or if the platform address cannot be determined.
    pub fn for_build(build_id: &str) -> io::Result<Self> {
        if build_id.is_empty()
            || build_id.len() > MAX_BUILD_ID_LEN
            || !build_id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
        {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid IPC build ID",
            ));
        }
        Ok(Self {
            address: sys::Address::new(build_id)?,
            build_id: build_id.to_owned(),
        })
    }

    /// The Unix socket path, including the private run directory.
    ///
    /// The lifecycle owner may remove a confirmed stale socket while holding its startup lock.
    #[cfg(unix)]
    pub fn socket_path(&self) -> &std::path::Path {
        self.address.path()
    }

    /// Bind under the current Tokio runtime. An existing endpoint is left in place.
    ///
    /// # Errors
    ///
    /// Returns an error if the endpoint is occupied, unsafe, or cannot be bound.
    pub fn bind(&self) -> io::Result<Listener> {
        Ok(Listener {
            inner: self.address.bind()?,
            build_id: Arc::from(self.build_id.as_str()),
        })
    }

    /// Check whether the endpoint can be opened, without sending a protocol message.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsafe endpoint, failed credential check, or unexpected OS error.
    pub async fn probe(&self) -> io::Result<EndpointState> {
        self.address.probe().await
    }

    /// Open a local channel, verify the peer user, and complete the build handshake.
    ///
    /// # Errors
    ///
    /// Returns an error if the transport or credential check fails, the handshake fails or is
    /// refused, or the connection and handshake do not complete before the deadline.
    pub async fn connect(&self) -> Result<Channel, Error> {
        timeout(HANDSHAKE_TIMEOUT, async {
            let stream = self.address.connect().await?;
            Channel::connect(
                stream,
                &wire::Hello {
                    build_id: &self.build_id,
                    ipc_protocol_version: IPC_PROTOCOL_VERSION,
                },
            )
            .await
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
}

/// The operating-system state of a local endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointState {
    /// The endpoint does not exist.
    Absent,
    /// A Unix socket has no listener.
    Stale,
    /// The transport is reachable or busy with other clients.
    Live,
}

/// A local listener for one user and build.
pub struct Listener {
    inner: sys::Listener,
    build_id: Arc<str>,
}

impl Listener {
    /// Accept and verify one peer. The caller can run its handshake in a separate task.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Peer`] for a rejected connection or [`Error::Io`] when the listener fails.
    /// The caller can continue accepting after a peer rejection.
    pub async fn accept(&self) -> Result<Incoming, Error> {
        let stream = self.inner.accept().await?;
        Ok(Incoming {
            stream,
            build_id: Arc::clone(&self.build_id),
            deadline: Instant::now() + HANDSHAKE_TIMEOUT,
        })
    }
}

/// A peer-verified connection awaiting a build and protocol handshake.
pub struct Incoming {
    stream: sys::Stream,
    build_id: Arc<str>,
    deadline: Instant,
}

impl Incoming {
    /// Complete the handshake before processing any application messages.
    ///
    /// # Errors
    ///
    /// Returns an error if the peer disconnects, sends an invalid or incompatible handshake,
    /// or fails to complete it before the deadline.
    pub async fn handshake(self) -> Result<Channel, Error> {
        timeout_at(self.deadline, Channel::accept(self.stream, &self.build_id))
            .await
            .map_err(|_| Error::Timeout)?
    }
}

const _: fn() = || {
    fn send_sync<T: Send + Sync>() {}
    fn send<T: Send>() {}

    send_sync::<Endpoint>();
    send_sync::<Listener>();
    send::<Incoming>();
    send::<Channel>();
    send::<Sender>();
    send::<Receiver>();
};

/// An error opening a channel or exchanging frames.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The transport or listener failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The connection was dropped because the peer user could not be verified.
    #[error("local IPC peer credential check failed: {0}")]
    Peer(#[source] io::Error),
    /// A postcard payload could not be encoded or decoded.
    #[error(transparent)]
    Payload(#[from] postcard::Error),
    /// The peer sent an unexpected handshake frame or trailing payload bytes.
    #[error("invalid IPC frame")]
    InvalidFrame,
    /// A complete handshake did not arrive within its time limit.
    #[error("local IPC handshake timed out")]
    Timeout,
    /// The build or protocol version did not match.
    #[error("local IPC handshake refused: {0:?}")]
    Refused(Refusal),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Handshake, Hello, framed, receive, send};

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
            let mut socket = framed(endpoint.0.address.connect().await.unwrap());
            send(
                &mut socket,
                &Hello {
                    build_id: "other",
                    ipc_protocol_version: IPC_PROTOCOL_VERSION,
                },
            )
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
    async fn protocol_refusal_reaches_both_peers() {
        let endpoint = TestEndpoint::new("test-version");
        let listener = endpoint.0.bind().unwrap();
        let client = async {
            let stream = endpoint.0.address.connect().await.unwrap();
            Channel::connect(
                stream,
                &Hello {
                    build_id: &endpoint.0.build_id,
                    ipc_protocol_version: IPC_PROTOCOL_VERSION + 1,
                },
            )
            .await
        };
        let (server, client) = tokio::join!(
            async { listener.accept().await.unwrap().handshake().await },
            client,
        );
        assert!(matches!(server, Err(Error::Refused(Refusal::Protocol))));
        assert!(matches!(client, Err(Error::Refused(Refusal::Protocol))));
    }

    #[tokio::test]
    async fn silent_client_does_not_delay_a_second_handshake() {
        let endpoint = TestEndpoint::new("test-silent-client");
        let listener = endpoint.0.bind().unwrap();
        let silent = endpoint.0.address.connect().await.unwrap();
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
            let mut socket = framed(listener.inner.accept().await.unwrap());
            assert!(socket.next().await.unwrap().is_ok());
            tokio::time::pause();
            tokio::time::advance(HANDSHAKE_TIMEOUT).await;
            socket
        };
        // Keep the accepted socket alive through the timeout.
        let (client, _silent) = tokio::join!(endpoint.0.connect(), silent);
        assert!(matches!(client, Err(Error::Timeout)));
    }

    #[test]
    fn build_id_cannot_change_endpoint_components() {
        for invalid in ["", "Upper", "../build", r"other\build", "abc\0xyz", "å"] {
            assert_eq!(
                Endpoint::for_build(invalid).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
        }
        assert_eq!(
            Endpoint::for_build(&"b".repeat(49)).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }
}
