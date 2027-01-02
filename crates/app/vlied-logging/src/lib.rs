// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon and command logging, bounded relay, and request tracing.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Rotating logs stay within their byte ceiling, keep three generations, and isolate concurrent writers. | concurrency or cancellation | REQ-8874 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::concurrent_writers_share_the_rotation` |
//! | Bare and nested relative log paths resolve without double-nesting, enforce owner-only permissions on Unix, and relay stderr cleanly. | an error path that no source file can reach | REQ-8874 | `tests/crates/vlied-tests/tests/it/logging_log_contract.rs::relay_and_stderr_handle_io_and_bare_relative_paths` |
//! | Every CLI command maps to its request name and workspace root in process-origin records. | configuration, project-model or command-line parsing | REQ-8874 | `tests/crates/vlied-tests/tests/it/logging_log_contract.rs::request_of_covers_all_cli_subcommands_and_fallbacks` |
//! | Daemon and command subscribers preserve mandatory records across every filter without leaking panic messages. | an error path that no source file can reach | REQ-8874 | `tests/crates/vlied-tests/tests/it/logging_runtime.rs::records_pass_every_filter_without_a_panic_message` |
//! | Chrome trace recording clamps in-flight spans, filters fields by allowlist, and reports backpressure drops without overlapping requests. | concurrency or cancellation | REQ-0775 | `tests/crates/vlied-tests/tests/it/logging_trace_contract.rs::trace_layer_covers_on_record_inherited_request_id_field_allowlist_and_dropped_queue` |
//! | Concurrent request completion and recording stop share one recording boundary with no lost or duplicated spans. | concurrency or cancellation | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::stopping_and_finishing_a_request_share_one_recording_boundary` |
//!
//! ## Review exclusions
//!
//! - Process-level stderr relay spawning relies on OS child process
//!   creation; live daemon relay lifecycle is tracked in the v0.0.7
//!   integration-to-port follow-up issue.

pub mod log;
pub mod logging;
pub mod trace;

pub use logging::{record_stop, request_of, stack_warning};
