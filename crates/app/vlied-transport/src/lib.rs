// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon listeners, canonical root grants, confined path translation,
//! pipes, and stream forwarding.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Listener root policies canonicalize and deduplicate grant roots and reject non-directory entries. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_listening.rs::root_policy_canonicalizes_deduplicates_and_requires_directories` |
//! | Pending listener handshakes enforce independent local and addressed permit budgets. | concurrency or cancellation | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_listening.rs::handshake_admission_is_bounded_independently_for_each_listener` |
//! | Confined CLI path translation enforces root grants, overlay confinement and forbidden flags. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_paths_contract.rs::translate_cli_covers_check_overlay_confinement_and_forbidden_flags` |
//! | LSP stream framing round-trips generated messages across arbitrary chunk splits. | property over generated input | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::lsp_frame_parser_round_trips_generated_messages_at_all_splits` |
//! | CLI display framing keeps multiline JSON records intact and commits parser state atomically on invalid UTF-8. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_streams_listen_contract.rs::display_stream_invalid_utf8_preserves_scan_state_and_handles_quoted_json_newlines` |
//! | Async stream forwarding handles early stdin close, backpressure credits, and post-exit silence cutoffs. | concurrency or cancellation | REQ-9812 | `tests/crates/vlied-tests/tests/it/transport_streams_listen_contract.rs::streams_feed_early_stdin_close_and_pump_display_and_silence_deadline` |
//! | Process pipes preserve arbitrary binary payloads cleanly until EOF. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/transport_pipes.rs::pipes_transfer_binary_data_and_end_at_eof` |
//!
//! ## Review exclusions
//!
//! - Live loopback TCP and Unix domain socket bind/accept paths in
//!   `listen` rely on OS socket primitives; replacing those with a mock
//!   transport port is tracked in the v0.0.7 design follow-up issue.

pub mod listen;
pub mod path_stream;
pub mod paths;
pub mod pipes;
pub mod streams;
