// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-user local daemon endpoints, wire protocol (SPC-0755), and
//! JSON-RPC framing (SPC-0260).
//!
//! IPC between Vlie processes: per-user local endpoints, and addresses a daemon listens on for
//! clients of other builds and containers. [`jsonrpc`] frames the editor's messages those channels
//! carry.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A header that breaks the framing or a limit ends the stream for good. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_broken_header_ends_the_stream` |
//! | Header fields are found by name, in any case and order. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_header_is_read_by_field_name_in_any_case_and_order` |
//! | A body may be 64 MiB long and no longer. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_body_may_be_as_long_as_the_limit_and_no_longer` |
//! | A charset other than UTF-8 is recognized. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_content_type_may_only_name_utf8` |
//! | Each header byte is consumed once and the body is left untouched. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::fragmented_headers_consume_each_byte_once_and_leave_the_body` |
//! | Messages with any bodies come back in order from any chunks. | a property over generated input | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::any_messages_split_anywhere_come_back_in_order` |
//! | A stream of any bytes gives the same messages and the same end, whole or in pieces. | a property over generated input | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_stream_of_any_bytes_ends_alike_whole_and_in_pieces` |
//! | An overlong header stops the scan at its limit. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::an_overlong_header_stops_consuming_input_at_its_limit` |
//! | The header limit holds at every split of the delimiter. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::the_longest_header_is_found_at_every_split_of_its_delimiter` |
//! | A header is dropped once it is read, so a long body never makes the decoder read it again. | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_header_is_dropped_as_soon_as_it_is_read` |
//! | What follows several messages moves to the front of the buffer once for all of them. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/frame_memory.rs::the_rest_moves_to_the_front_once_for_all_messages_before_it` |
//! | A declared length reserves no memory ahead of the body. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/frame_memory.rs::a_declared_length_allocates_nothing_ahead_of_the_body` |
//! | A buffer is no larger than its message, and a large one is released after it. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/frame_memory.rs::a_buffer_is_no_larger_than_its_message_and_is_released_after_it` |
//! | A buffer that isn't read grows by doubling. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/frame_memory.rs::a_buffer_that_isnt_read_grows_by_doubling` |
//! | A stream may end only between messages. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs::a_stream_may_end_only_between_messages` |
//! | A valid envelope leaves its payloads untouched. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::valid_messages_keep_their_members_as_written` |
//! | The members of a message alone decide its kind. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::each_kind_of_message_gives_its_payload` |
//! | The order and spacing of members change nothing. | a property over generated input | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::any_order_and_spacing_of_members_reads_alike` |
//! | A request ID is a string or a signed 32-bit integer. | a pure data structure or algorithm | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::a_request_id_is_a_string_or_a_32_bit_integer` |
//! | Text that is no JSON is a parse error. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::text_that_is_no_json_is_a_parse_error_without_an_id` |
//! | An invalid request is answered with the ID it has. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::an_invalid_request_is_answered_with_the_id_it_has` |
//! | An invalid response ends the request it names. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::an_invalid_response_fails_the_request_it_names` |
//! | A member that is repeated is refused. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::a_repeated_member_is_refused_and_a_repeated_unknown_one_is_not` |
//! | A peer's report of an unreadable message isn't answered. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::an_error_without_a_request_is_a_report` |
//! | A payload rejected later is answered as its envelope would be. | error path that no source file can reach | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::a_later_rejection_names_what_the_envelope_holds` |
//! | A payload of any depth is left unread. | error path that no source file can reach | REQ-9889 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::a_payload_of_any_depth_is_left_as_it_is` |
//! | A damaged message gives a message or an answer that is itself a message. | a property over generated input | REQ-9810 | `tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs::any_damage_to_a_message_gives_a_message_or_an_answer` |
//! | A peer that is another user gets no byte. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_peer_that_is_another_user_gets_no_byte` |
//! | A peer the system can't name gets no byte. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_peer_the_system_cannot_name_gets_no_byte` |
//! | Two version ranges meet at the highest version both hold. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::the_common_version_of_any_two_ranges_is_the_highest_that_both_hold` |
//! | A client is admitted at the highest common version. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_listener_admits_a_client_at_the_highest_common_version` |
//! | A client of another build receives only a refusal. | error path that no source file can reach | REQ-0768 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_client_of_another_build_receives_only_a_refusal` |
//! | Disjoint versions are refused with both ranges, on both sides. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::disjoint_versions_are_refused_with_both_ranges` |
//! | A client without the token gets no answer, whatever else its Hello says. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_client_without_the_token_gets_no_answer` |
//! | A malformed Hello gets no answer. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_listener_answers_no_malformed_hello` |
//! | A client takes only a version it offered. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_client_says_its_hello_and_takes_only_a_version_it_offered` |
//! | Either handshake frame holds at most 4 KiB. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_hello_of_4_kib_is_the_longest_on_either_side` |
//! | A message that arrives with the handshake survives admission. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::a_long_message_behind_the_handshake_survives_admission` |
//! | Any bytes decode to messages or to an error. | a property over generated input | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs::any_bytes_are_messages_or_an_error` |
//! | Each message has its layout behind a four-byte length in network order. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs::each_message_has_its_layout_behind_a_big_endian_length` |
//! | A channel ends at a frame boundary and fails inside a frame. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs::a_channel_ends_at_a_frame_boundary_and_fails_inside_a_frame` |
//! | A payload is one whole message. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs::a_payload_is_one_whole_message` |
//! | A message holds at most 8 MiB in either direction. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs::a_message_of_8_mib_is_the_longest_sent` |
//! | The halves of a channel run at once. | concurrency or cancellation | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs::both_directions_of_a_split_channel_run_at_once` |
//! | Messages cross a transport of any size whole and in order. | a property over generated input | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs::any_messages_cross_a_transport_of_any_size_in_order` |
//! | Only an endpoint without a daemon counts as unserved. | error path that no source file can reach | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/error_contract.rs::only_an_endpoint_without_a_daemon_is_unserved` |
//! | Address forms parse and print, and malformed names and ports fail. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::the_address_forms_parse_and_print` |
//! | Invalid hosts, NUL bytes and directory-form paths fail early. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::address_syntax_rejects_malformed_hosts_and_nul_paths` |
//! | Any text is refused or is an address that prints as itself. | a property over generated input | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::any_text_is_refused_or_is_an_address_that_prints_as_itself` |
//! | Names of local sockets and their sidecar files are reserved, and similar names aren't. | error path that no source file can reach | REQ-0768 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::only_the_names_of_local_sockets_are_reserved` |
//! | Names of local pipes are reserved, and similar names aren't. | error path that no source file can reach | REQ-0768 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::only_the_names_of_local_pipes_are_reserved` |
//! | A token is trimmed, compared in full and hidden from debug output. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::a_token_is_trimmed_hidden_and_compared_whole` |
//! | The size of a token file and that of its token are bounded independently. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::token_file_contents_have_a_bounded_size` |
//! | Only a regular file holds a token, and a FIFO doesn't block the start. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs::only_a_regular_file_holds_a_token` |
//! | A constructed address obeys the syntax of a parsed one before the transport is used. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::constructed_addresses_obey_the_same_syntax_as_parsed_addresses` |
//! | No TCP address is bound without a token. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::tcp_is_never_bound_without_a_token` |
//! | A TCP connection without the token gets no answer, and one with it exchanges messages. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::a_connection_without_the_token_gets_no_answer` |
//! | A token too long for the handshake is refused before listening or connecting. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::oversized_tokens_are_rejected_before_io` |
//! | A token is neither sent to a socket nor asked for there. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::a_token_is_neither_sent_to_a_socket_nor_asked_for_there` |
//! | An addressed socket admits a client of another build and leaves live sockets and other files in place. | error path that no source file can reach | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::an_address_admits_a_client_of_another_build` |
//! | An addressed listener can't claim a local endpoint, also through an alias or after a crash. | error path that no source file can reach | REQ-0768 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::explicit_listeners_cannot_claim_a_generated_local_endpoint` |
//! | A Windows addressed pipe admits a different build and keeps a live listener exclusive. | concurrency or cancellation | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/remote.rs::a_named_pipe_address_admits_a_client_of_another_build` |
//! | A silent peer times out without delaying a second handshake. | concurrency or cancellation | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/raw_handshake_contract.rs::silent_client_does_not_delay_a_second_handshake` |
//! | The time of a handshake starts when the peer is accepted. | concurrency or cancellation | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/raw_handshake_contract.rs::the_time_of_a_handshake_starts_when_the_peer_is_accepted` |
//! | A client waits five seconds for an answer. | concurrency or cancellation | REQ-6222 | `tests/crates/vlie-ipc-tests/tests/it/raw_handshake_contract.rs::a_client_waits_five_seconds_for_an_answer` |
//! | Build IDs can't change path components. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs::build_id_cannot_change_endpoint_components` |
//! | Peers of one user pass the credential check of the real system. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs::a_client_of_the_same_user_and_build_exchanges_messages` |
//! | A client of a daemon that left finds the endpoint unserved. | error path that no source file can reach | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs::a_closed_listener_leaves_the_endpoint_unserved` |
//! | A retiring daemon leaves its successor's socket in place. | concurrency or cancellation | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs::closing_keeps_a_successors_socket` |
//! | A probe tells an absent, a live and a stale endpoint from a foreign file. | error path that no source file can reach | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/unix_transport_contract.rs::a_probe_tells_what_lies_at_the_endpoint` |
//! | Only a stale socket is removed. | error path that no source file can reach | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/unix_transport_contract.rs::only_a_stale_socket_is_removed` |
//! | A full Linux queue is live, and a local client waits for its place. | concurrency or cancellation | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/unix_transport_contract.rs::full_backlog_is_live_and_connect_retries` |
//! | A client of an addressed socket waits for its place before it checks the peer. | concurrency or cancellation | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/unix_transport_contract.rs::addressed_socket_retries_a_full_backlog` |
//! | A client gives up on a queue that stays full. | concurrency or cancellation | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/unix_transport_contract.rs::a_client_gives_up_on_a_queue_that_stays_full` |
//! | The runtime directory rejects broad permissions and symlinks. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::runtime_directory_rejects_broad_permissions_and_symlinks` |
//! | Only mode 0700 is private, and no directory is repaired. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::only_a_private_directory_of_the_user_is_used` |
//! | The runtime directory rejects a writable, non-sticky ancestor. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::runtime_directory_rejects_an_untrusted_ancestor` |
//! | A directory too long for a socket is refused rather than truncated. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::a_directory_too_long_for_a_socket_is_refused` |
//! | The platform's directory is the user's own. | error path that no source file can reach | REQ-0761 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::the_platforms_directory_is_the_users_own` |
//! | The replacement of an addressed socket is serialized by its path, also through an alias. | concurrency or cancellation | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::addressed_socket_replacement_is_serialized_by_path` |
//! | The lock file of an addressed socket is private and no symlink, and its parent is trusted. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs::named_socket_refuses_unsafe_lock_files_and_ancestors` |
//! | The Windows pipe grants access to its user only. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/windows_transport_contract.rs::pipe_dacl_has_only_the_owner_ace` |
//! | The Windows run directory comes from the user's profile and is private. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/windows_transport_contract.rs::the_platforms_run_directory_is_the_profiles_and_private` |
//! | The Windows run directory admits its user, and one open to others is refused. | error path that no source file can reach | REQ-0770 | `tests/crates/vlie-ipc-tests/tests/it/windows_endpoint_permissions.rs::the_run_directory_is_private_and_one_open_to_others_is_refused` |
//! | A deep workspace can exchange every message family. | error path that no source file can reach | REQ-0769 | `tests/crates/vlie-ipc-tests/tests/it/local.rs::deep_workspace_round_trips_all_messages` |
//! | Callers with different environments meet at one address. | error path that no source file can reach | REQ-0761 | `tests/crates/vlie-ipc-tests/tests/it/local.rs::callers_with_other_environments_reach_one_endpoint` |
//! | A process that ended leaves a stale socket. | error path that no source file can reach | REQ-0771 | `tests/crates/vlie-ipc-tests/tests/it/local.rs::dead_unix_listener_leaves_a_stale_endpoint` |
//!
//! The decisions about a peer and its frames run in memory; the adapters of the operating system
//! run over real sockets and pipes, each on its own system. Left out is what needs a system that
//! fails or changes meanwhile: errors of socket, lock, DNS, credential and security descriptor
//! calls, which propagate as they are, and a socket that goes between the two calls of a probe.
//! Which of the two Unix run directories is used depends on the machine, so a machine checks the
//! one it has. The adapters ask for the peer's user with that of the test alone, as another one
//! takes privileges.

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
/// What a channel decides on any stream of bytes: whose peer is admitted, at which version, and how
/// messages are framed.
///
/// Each transport opens a stream, passes the user at its other end through [`admit`](wire::admit),
/// and leaves the rest to [`Channel::connect`] and [`Channel::accept`], so local endpoints and
/// addresses follow one protocol. None of it depends on a transport or on the versions this build
/// speaks, which is why a caller with a stream of its own can use it as it is.
pub mod wire;

use sys::{LocalAddress as _, LocalListener as _};

pub use address::{Address, InvalidAddress, Token};
pub use remote::connect_at;
pub use wire::{Channel, Message, Receiver, Refusal, Sender, StreamKind, VersionRange};

/// The newest wire version this build speaks. Raise it with every change of a message type.
pub const IPC_PROTOCOL_VERSION: u32 = 9;

/// The oldest wire version this build speaks.
const MIN_IPC_PROTOCOL_VERSION: u32 = 9;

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
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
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
            std::fs::remove_file(self.address.path())?;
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
            let stream = Box::new(self.address.connect().await?);
            let hello = wire::Hello::new(&self.build_id, SUPPORTED_VERSIONS, "");
            Channel::connect(stream, &hello).await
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
    /// The socket address assigned to a TCP listener, including the actual
    /// port when the requested address named port zero. Local IPC listeners
    /// do not have a TCP address.
    ///
    /// # Errors
    /// Returns an operating-system error if the bound address cannot be read.
    pub fn tcp_address(&self) -> io::Result<Option<std::net::SocketAddr>> {
        match &self.socket {
            Socket::Tcp(socket) => socket.local_addr().map(Some),
            Socket::Local(_) => Ok(None),
        }
    }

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
