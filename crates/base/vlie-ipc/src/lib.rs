// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! IPC between Vlie processes: per-user local endpoints, and addresses a daemon listens on for
//! clients of other builds and containers. [`jsonrpc`] frames the editor's messages those channels
//! carry.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A deep workspace can exchange every message family. | error path that no source file can reach | REQ-0769 | `tests/it/local.rs::deep_workspace_round_trips_all_messages` |
//! | Unix rejects a peer before sending any bytes. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::rejected_peer_gets_no_answer` |
//! | The Windows descriptor grants access to the named SID only. | error path that no source file can reach | REQ-0770 | `sys::windows::tests::pipe_dacl_has_only_the_owner_ace` |
//! | Leaving a Unix socket behind does not make it live. | error path that no source file can reach | REQ-0771 | `tests/it/local.rs::dead_unix_listener_leaves_a_stale_endpoint` |
//! | A build mismatch ends the connection after an explicit refusal. | error path that no source file can reach | REQ-0768 | `tests::mismatched_build_receives_only_a_refusal` |
//! | Overlapping version ranges meet at the highest common one; disjoint ones are refused with both. | a pure data structure or algorithm | REQ-6222 | `tests::overlapping_version_ranges_meet_at_the_highest_common_version` |
//! | A version the client didn't offer is rejected. | error path that no source file can reach | REQ-6222 | `tests::a_version_that_was_not_offered_is_rejected` |
//! | A TCP connection without the token, or with a wrong one, gets no answer. | error path that no source file can reach | REQ-6222 | `tests/it/remote.rs::a_connection_without_the_token_gets_no_answer` |
//! | No TCP address is bound without a token. | error path that no source file can reach | REQ-6222 | `tests/it/remote.rs::tcp_is_never_bound_without_a_token` |
//! | An addressed socket admits a client of another build. | error path that no source file can reach | REQ-6222 | `tests/it/remote.rs::an_address_admits_a_client_of_another_build` |
//! | The frame prefix is a four-byte network-order payload length. | a pure data structure or algorithm | — | `wire::tests::cancellation_has_a_big_endian_length_prefix` |
//! | Oversized, truncated, and trailing data fail decoding. | error path that no source file can reach | — | `wire::tests::rejects_oversized_truncated_and_trailing_frames` |
//! | Build IDs cannot change path components. | error path that no source file can reach | REQ-0769 | `tests::build_id_cannot_change_endpoint_components` |
//! | A client of a daemon that left finds the endpoint unserved. | error path that no source file can reach | REQ-0771 | `tests::a_closed_listener_leaves_the_endpoint_unserved` |
//! | A retiring daemon leaves its successor's socket in place. | concurrency or cancellation | REQ-0771 | `tests::closing_keeps_a_successors_socket` |
//! | The runtime directory rejects broad permissions and symlinks. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::runtime_directory_rejects_broad_permissions_and_symlinks` |
//! | An overlong directory is refused rather than truncated. | error path that no source file can reach | REQ-0769 | `sys::unix::tests::a_directory_too_long_for_a_socket_is_refused` |
//! | Callers with different environments meet at one address. | error path that no source file can reach | REQ-0761 | `tests/it/local.rs::callers_with_other_environments_reach_one_endpoint` |
//! | The Windows run directory admits its user, and one open to others is refused. | error path that no source file can reach | REQ-0770 | `sys::windows::tests::the_run_directory_is_private_and_one_open_to_others_is_refused` |
//! | The runtime directory rejects a writable, non-sticky ancestor. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::runtime_directory_rejects_an_untrusted_ancestor` |
//! | A full Linux backlog stays live and connection attempts retry. | concurrency or cancellation | REQ-0771 | `sys::unix::tests::full_backlog_is_live_and_connect_retries` |
//! | A protocol mismatch is surfaced as a refusal by both peers. | error path that no source file can reach | — | `tests::protocol_refusal_reaches_both_peers` |
//! | A silent peer times out without delaying a second handshake. | concurrency or cancellation | — | `tests::silent_client_does_not_delay_a_second_handshake` |
//! | A message is cut from the stream with work linear in its bytes, wherever the stream is split. | a pure data structure or algorithm | REQ-9810 | `jsonrpc::frame::tests::framing_work_is_linear_across_chunk_boundaries` |
//! | Fragmented and coalesced frames scan and parse each header once. | a pure data structure or algorithm | REQ-0767 | `jsonrpc::frame::tests::fragmented_frames_scan_and_parse_each_header_once` |
//! | A header that breaks the framing or a limit ends the stream. | an error path that no source file can reach | REQ-9810 | `jsonrpc::frame::tests::a_broken_header_ends_the_stream` |
//! | A declared length reserves no memory ahead of the body. | an error path that no source file can reach | REQ-9810 | `jsonrpc::frame::tests::a_declared_length_allocates_nothing_ahead_of_the_body` |
//! | The header limit holds at every split of the delimiter. | a pure data structure or algorithm | REQ-9810 | `jsonrpc::frame::tests::the_longest_header_is_found_at_every_split_of_its_delimiter` |
//! | A content type other than UTF-8 is recognized. | an error path that no source file can reach | REQ-9810 | `jsonrpc::frame::tests::a_content_type_may_only_name_utf8` |
//! | A valid envelope leaves its payloads untouched. | a pure data structure or algorithm | REQ-9810 | `jsonrpc::envelope::tests::valid_messages_keep_their_members_as_written` |
//! | Text that is no JSON is a parse error. | an error path that no source file can reach | REQ-9810 | `jsonrpc::envelope::tests::text_that_is_no_json_is_a_parse_error_without_an_id` |
//! | An invalid request is answered with the ID it has. | an error path that no source file can reach | REQ-9810 | `jsonrpc::envelope::tests::an_invalid_request_is_answered_with_the_id_it_has` |
//! | An invalid response ends the request it names. | an error path that no source file can reach | REQ-9810 | `jsonrpc::envelope::tests::an_invalid_response_fails_the_request_it_names` |
//! | A peer's report of an unreadable message isn't answered. | an error path that no source file can reach | REQ-9810 | `jsonrpc::envelope::tests::an_error_without_a_request_is_a_report` |
//! | A client times out when a server fails to answer Hello. | concurrency or cancellation | — | `tests::client_times_out_without_a_handshake_reply` |
//! | Any bytes decode to messages or to an error. | error path that no source file can reach | REQ-0769 | `wire::tests::any_bytes_are_messages_or_an_error` |
//! | Address forms parse and print, and malformed names and ports fail. | configuration, project-model or command-line parsing | REQ-6222 | `address::tests::the_address_forms_parse_and_print` |
//! | Invalid host syntax, bracketed non-IPv6 hosts, NUL paths, and directory-form socket paths fail early. | configuration, project-model or command-line parsing | REQ-6222 | `address::tests::address_syntax_rejects_malformed_hosts_and_nul_paths` |
//! | Tokens are trimmed, compared in full, hidden from debug output, and invalid token files fail. | error path that no source file can reach | REQ-0770 | `address::tests::a_token_is_trimmed_hidden_and_compared_whole` |
//! | A TCP client with the token can exchange messages. | error path that no source file can reach | REQ-6222 | `tests/it/remote.rs::a_connection_with_the_token_exchanges_messages` |
//! | A Windows addressed pipe admits a different build and keeps a live listener exclusive. | concurrency or cancellation | REQ-6222 | `tests/it/remote.rs::a_named_pipe_address_admits_a_client_of_another_build` |
//! | A Windows runtime directory comes from the user's profile and is private. | error path that no source file can reach | REQ-0770 | `sys::windows::tests::the_platforms_run_directory_is_the_profiles_and_private` |
//! | Named Unix sockets retry a full listen queue before checking the peer. | concurrency or cancellation | REQ-0771 | `sys::unix::tests::addressed_socket_retries_a_full_backlog` |
//! | A competing named Unix listener cannot remove a stale or live socket while the path lock is held, even through an alias. | concurrency or cancellation | REQ-0771 | `sys::unix::tests::addressed_socket_replacement_is_serialized_by_path` |
//! | Explicit Unix listener lock files cannot be symlinks or accessible by group or others, and the parent must be trusted. | error path that no source file can reach | REQ-0770 | `sys::unix::tests::named_socket_refuses_unsafe_lock_files_and_ancestors` |
//! | Named Unix sockets cannot claim local endpoint or sidecar names even through an alias, before startup or after a crash. | error path that no source file can reach | REQ-0768 | `tests/it/remote.rs::explicit_listeners_cannot_claim_a_generated_local_endpoint` |
//! | Explicit pipe names cannot claim the generated SID and build digest namespace, including case aliases and custom runtime directories. | error path that no source file can reach | REQ-0768 | `tests/it/remote.rs::generated_pipe_names_are_reserved_at_the_shared_bind_boundary` |
//! | Both constructed and parsed addresses reject malformed paths, nonlocal pipes and malformed hosts before transport access. | error path that no source file can reach | REQ-0770 | `tests/it/remote.rs::constructed_addresses_obey_the_same_syntax_as_parsed_addresses` |
//! | Version range intersection is inclusive, symmetric and chooses the highest common version. | a pure data structure or algorithm | REQ-6222 | `wire::tests::version_ranges_share_their_highest_common_version` |
//! | The 4 KiB Hello limit is enforced before admission, and an immediately following message survives admission. | error path that no source file can reach | REQ-6222 | `wire::tests::hello_limit_is_enforced_before_admission` |
//! | Both client handshake frames are bounded, and a larger coalesced application message survives admission. | error path that no source file can reach | REQ-6222 | `wire::tests::clients_bound_both_handshake_frames` |
//! | TCP tokens exceeding the handshake budget are refused before listening or connecting. | error path that no source file can reach | REQ-0770 | `tests/it/remote.rs::oversized_tokens_are_rejected_before_io` |
//! | Token files and trimmed token lengths are bounded independently. | error path that no source file can reach | REQ-0770 | `address::tests::token_file_contents_have_a_bounded_size` |
//!
//! The transport tests exercise kernel peer checks, permissions, stale and
//! busy endpoints, malformed frames and handshake deadlines. Native failures
//! in socket allocation, DNS, Win32 credential and security descriptor APIs,
//! and resource exhaustion propagate as transport or peer errors; forcing
//! those APIs to fail portably requires platform fault injection. The
//! platform-specific tests run on the operating systems that own the APIs.

#[cfg(test)]
use vlie_test_support as _;

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::time::{Instant, timeout, timeout_at};

mod address;
pub mod jsonrpc;
mod remote;
mod sys;
mod wire;

use sys::{LocalAddress as _, LocalListener as _};

pub use address::{Address, InvalidAddress, Token};
pub use remote::connect_at;
pub use wire::{Channel, Message, Receiver, Refusal, Sender, StreamKind, VersionRange};

/// The newest wire version this build speaks. Raise it with every change of a message type.
pub const IPC_PROTOCOL_VERSION: u32 = 9;

/// The oldest wire version this build speaks.
pub const MIN_IPC_PROTOCOL_VERSION: u32 = 9;

/// Names the directory that holds the run directory, in place of the
/// platform's. Callers that set it have a daemon of their own.
pub const DIRECTORY_VAR: &str = "VLIE_DAEMON_DIR";

/// Holds the daemon address in place of the local per-user endpoint.
pub const ADDRESS_VAR: &str = "VLIE_DAEMON_ADDRESS";

/// Alias of [`ADDRESS_VAR`], read when [`ADDRESS_VAR`] is unset.
pub const ADDRESS_ALIAS_VAR: &str = "VLIE_DAEMON_ADDR";

/// Holds the bearer token of a `tcp://` address.
pub const TOKEN_VAR: &str = "VLIE_DAEMON_TOKEN";

/// Holds the path to a file containing the bearer token of a `tcp://` address.
pub const TOKEN_FILE_VAR: &str = "VLIE_DAEMON_TOKEN_FILE";

/// Holds semicolon-separated client-to-daemon path mappings.
pub const PATH_MAP_VAR: &str = "VLIE_PATH_MAP";

/// The range this build offers in its handshake.
const SUPPORTED_VERSIONS: VersionRange = VersionRange {
    min: MIN_IPC_PROTOCOL_VERSION,
    max: IPC_PROTOCOL_VERSION,
};

/// The bytes a channel runs over.
trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// Leave time for a local exchange while bounding resources held by silent peers.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// A build-specific address for the current user, independent of the workspace.
#[derive(Debug)]
pub struct Endpoint {
    address: sys::Address,
    build_id: String,
}

impl Endpoint {
    /// Resolve the local address for a build ID.
    ///
    /// It depends on the user and the ID alone. No environment variable moves it, so callers with
    /// different environments meet at one address.
    ///
    /// The names built from the ID hold its digest, so its length and characters never reach a
    /// path. The handshake compares the ID itself.
    ///
    /// # Errors
    ///
    /// Returns an error if the platform address cannot be determined.
    pub fn for_build(build_id: &str) -> io::Result<Self> {
        Ok(Self {
            address: sys::Address::new(&digest(build_id))?,
            build_id: build_id.to_owned(),
        })
    }

    /// Resolve an address of its own for a build ID, whose run directory is `vlie` in `parent`.
    ///
    /// # Errors
    ///
    /// Returns an error if `parent` is no absolute path to a directory, is open to other users, or
    /// is too long for a socket.
    pub fn in_directory(build_id: &str, parent: &Path) -> io::Result<Self> {
        if !parent.is_absolute() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "the runtime directory is no absolute path",
            ));
        }
        Ok(Self {
            address: sys::Address::in_directory(&digest(build_id), parent)?,
            build_id: build_id.to_owned(),
        })
    }

    /// The Unix socket path, including the private run directory.
    #[cfg(unix)]
    pub fn socket_path(&self) -> &Path {
        self.address.path()
    }

    /// Create the user's private run directory if it is missing, and check that nobody else can
    /// write to it.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory cannot be created or is open to other users.
    pub fn create_run_dir(&self) -> io::Result<()> {
        self.address.create_run_dir()
    }

    /// The private run directory that holds this build's lock file.
    pub fn run_dir(&self) -> &Path {
        self.address.run_dir()
    }

    /// The file whose lock serializes starting and retiring this build's daemon.
    pub fn lock_path(&self) -> PathBuf {
        self.address.file("lock")
    }

    /// Remove a socket no daemon listens on. The caller holds the lock on
    /// [`lock_path`](Self::lock_path), so no other process starts a daemon meanwhile.
    ///
    /// # Errors
    ///
    /// Returns an error if the endpoint cannot be checked or the socket cannot be removed.
    pub async fn remove_stale(&self) -> io::Result<()> {
        #[cfg(unix)]
        if self.probe().await? == EndpointState::Stale {
            std::fs::remove_file(self.socket_path())?;
        }
        Ok(())
    }

    /// Bind under the current Tokio runtime. An existing endpoint is left in place.
    ///
    /// # Errors
    ///
    /// Returns an error if the endpoint is occupied, unsafe, or cannot be bound.
    pub fn bind(&self) -> io::Result<Listener> {
        Ok(Listener {
            socket: Socket::Local(Box::new(self.address.bind()?)),
            build_id: Some(Arc::from(self.build_id.as_str())),
            token: None,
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
            let hello = wire::Hello::new(&self.build_id, SUPPORTED_VERSIONS, "");
            Channel::connect(Box::new(stream), &hello).await
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
}

/// The part of every endpoint name that stands for `build_id`.
fn digest(build_id: &str) -> String {
    format!("{:032x}", xxhash_rust::xxh3::xxh3_128(build_id.as_bytes()))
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

/// A listener: the local endpoint of one user and build, or an [`Address`]. Dropping it leaves a
/// Unix socket behind; [`close`](Self::close) removes it.
pub struct Listener {
    socket: Socket,
    /// The build ID a client must name, on a local endpoint.
    build_id: Option<Arc<str>>,
    /// The token a client must send, on a TCP address.
    token: Option<Token>,
}

enum Socket {
    /// Boxed, as a pipe listener is several times a TCP one.
    Local(Box<sys::Listener>),
    Tcp(TcpListener),
}

impl Listener {
    /// Accept and verify one peer. The caller can run its handshake in a separate task.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Peer`] for a rejected connection or [`Error::Io`] when the listener fails.
    /// The caller can continue accepting after a peer rejection.
    pub async fn accept(&self) -> Result<Incoming, Error> {
        let stream: Box<dyn Stream> = match &self.socket {
            Socket::Local(socket) => Box::new(socket.accept().await?),
            Socket::Tcp(socket) => {
                let (stream, _) = socket.accept().await?;
                stream.set_nodelay(true)?;
                Box::new(stream)
            }
        };
        Ok(Incoming {
            stream,
            build_id: self.build_id.clone(),
            token: self.token.clone(),
            deadline: Instant::now() + HANDSHAKE_TIMEOUT,
        })
    }

    /// Stop listening and remove the endpoint, unless another listener has taken its place.
    ///
    /// # Errors
    ///
    /// Returns an error if the socket cannot be removed.
    pub fn close(self) -> io::Result<()> {
        match self.socket {
            Socket::Local(socket) => (*socket).close(),
            Socket::Tcp(_) => Ok(()),
        }
    }
}

/// A connection awaiting its handshake.
pub struct Incoming {
    stream: Box<dyn Stream>,
    build_id: Option<Arc<str>>,
    token: Option<Token>,
    deadline: Instant,
}

impl Incoming {
    /// Complete the handshake before processing any application messages.
    ///
    /// # Errors
    ///
    /// Returns an error if the peer disconnects, sends an invalid or incompatible handshake,
    /// or fails to complete it before the deadline. A peer without the listener's token gets no
    /// answer and [`Error::Unauthenticated`].
    pub async fn handshake(self) -> Result<Channel, Error> {
        let expected = wire::Expected {
            build_id: self.build_id.as_deref(),
            token: self.token.as_ref(),
            versions: SUPPORTED_VERSIONS,
        };
        timeout_at(self.deadline, Channel::accept(self.stream, &expected))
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
    /// The peer closed the connection before the handshake finished.
    #[error("local IPC peer closed the connection during the handshake")]
    Closed,
    /// The daemon takes no client of this build.
    #[error("local IPC handshake refused: {0:?}")]
    Refused(Refusal),
    /// No protocol version is common to both sides.
    #[error(
        "the IPC protocol versions don't overlap: the client speaks {client}, the daemon {daemon}"
    )]
    Incompatible {
        /// The client's range.
        client: VersionRange,
        /// The daemon's range.
        daemon: VersionRange,
    },
    /// The daemon accepted a protocol version the client didn't offer.
    #[error("the daemon chose IPC protocol version {accepted}, outside the offered {offered}")]
    Unoffered {
        /// The version the daemon chose.
        accepted: u32,
        /// The client's range.
        offered: VersionRange,
    },
    /// A TCP peer offered no valid token.
    #[error("IPC peer offered no valid token")]
    Unauthenticated,
    /// A TCP address was given without a token.
    #[error("a tcp:// address needs a token")]
    NoToken,
}

impl Error {
    /// Whether connecting failed because no daemon serves the endpoint: it is absent, its socket
    /// is stale, or the daemon stopped before it answered.
    pub fn is_unserved(&self) -> bool {
        match self {
            Error::Closed => true,
            Error::Io(error) => matches!(
                error.kind(),
                ErrorKind::NotFound
                    | ErrorKind::ConnectionRefused
                    | ErrorKind::ConnectionReset
                    | ErrorKind::BrokenPipe
            ),
            _ => false,
        }
    }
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
            let stream = endpoint.0.address.connect().await.unwrap();
            let hello = Hello::new(&endpoint.0.build_id, newer, "");
            Channel::connect(Box::new(stream), &hello).await
        };
        let (server, client) = tokio::join!(
            async { listener.accept().await.unwrap().handshake().await },
            client,
        );
        assert_eq!(server.unwrap().version(), IPC_PROTOCOL_VERSION);
        assert_eq!(client.unwrap().version(), IPC_PROTOCOL_VERSION);
    }

    #[tokio::test]
    async fn a_version_that_was_not_offered_is_rejected() {
        for accepted in [MIN_IPC_PROTOCOL_VERSION - 1, IPC_PROTOCOL_VERSION + 1] {
            let (client, daemon) = tokio::io::duplex(1024);
            let hello = Hello::new("build", SUPPORTED_VERSIONS, "");
            let daemon = async {
                let mut frames = framed(daemon);
                assert!(frames.next().await.unwrap().is_ok());
                send(&mut frames, &Handshake::Accept(accepted))
                    .await
                    .unwrap();
                frames
            };
            let (client, _open) = tokio::join!(Channel::connect(Box::new(client), &hello), daemon);
            let error = client.err().unwrap();
            assert!(
                matches!(error, Error::Unoffered { accepted: found, .. } if found == accepted),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn protocol_refusal_reaches_both_peers() {
        let endpoint = TestEndpoint::new("test-version");
        let listener = endpoint.0.bind().unwrap();
        let client = async {
            let stream = endpoint.0.address.connect().await.unwrap();
            let newer = VersionRange {
                min: IPC_PROTOCOL_VERSION + 1,
                max: IPC_PROTOCOL_VERSION + 2,
            };
            let hello = Hello::new(&endpoint.0.build_id, newer, "");
            Channel::connect(Box::new(stream), &hello).await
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
            let Socket::Local(local) = &listener.socket else {
                unreachable!("an endpoint listens locally")
            };
            let mut socket = framed(local.accept().await.unwrap());
            assert!(socket.next().await.unwrap().is_ok());
            tokio::time::pause();
            tokio::time::advance(HANDSHAKE_TIMEOUT).await;
            socket
        };
        // Keep the accepted socket alive through the timeout.
        let (client, _silent) = tokio::join!(endpoint.0.connect(), silent);
        assert!(matches!(client, Err(Error::Timeout)));
    }

    /// A build ID holds a version, a commit and a profile, in any characters.
    #[test]
    fn build_id_cannot_change_endpoint_components() {
        let mut names = Vec::new();
        for id in [
            "0.0.1+abc.debug.store1",
            "../build",
            r"other\build",
            "å",
            &"b".repeat(500),
        ] {
            let lock = Endpoint::for_build(id).unwrap().lock_path();
            let name = lock.file_name().unwrap().to_str().unwrap().to_owned();
            let digest = name
                .strip_prefix("vlied-")
                .and_then(|name| name.strip_suffix(".lock"))
                .unwrap();
            assert_eq!(digest.len(), 32, "{id:?}: {name}");
            assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()), "{id:?}");
            names.push(name);
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 5);
    }

    /// REQ-0771: a client finds a daemon that left as unserved, whether its socket is gone or its
    /// queue closed with the client still in it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_closed_listener_leaves_the_endpoint_unserved() {
        let endpoint = TestEndpoint::new("test-close");
        let listener = endpoint.0.bind().unwrap();
        let queued = endpoint.0.address.connect().await.unwrap();
        listener.close().unwrap();

        let hello = Hello::new(&endpoint.0.build_id, SUPPORTED_VERSIONS, "");
        let queued = Channel::connect(Box::new(queued), &hello)
            .await
            .err()
            .unwrap();
        assert!(queued.is_unserved(), "{queued}");
        assert_eq!(endpoint.0.probe().await.unwrap(), EndpointState::Absent);
        let absent = endpoint.0.connect().await.err().unwrap();
        assert!(absent.is_unserved(), "{absent}");
    }

    /// A daemon that lost its socket path to a successor must not remove the successor's.
    #[cfg(unix)]
    #[tokio::test]
    async fn closing_keeps_a_successors_socket() {
        let endpoint = TestEndpoint::new("test-successor");
        let first = endpoint.0.bind().unwrap();
        std::fs::remove_file(endpoint.0.socket_path()).unwrap();
        let _second = endpoint.0.bind().unwrap();
        first.close().unwrap();
        assert_eq!(endpoint.0.probe().await.unwrap(), EndpointState::Live);
    }
}
