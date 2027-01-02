// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stream-based Model Context Protocol adapter behind EvalHost with no
//! direct analysis dependency (SPC-0750).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Both protocol revisions expose exactly one tool and one resource. | configuration, project-model or command-line parsing | REQ-0742 | `tests/it/conformance.rs::discovery_and_one_tool_in_both_revisions` |
//! | Cancelling an evaluation stops its work and suppresses its result. | concurrency or cancellation | REQ-0749 | `tests/it/call_lifecycle.rs::cancellation_reaches_the_host_and_suppresses_its_reply` |
//! | A change of the script set reaches a client of either revision once, and only one that asked for it in the modern one. | concurrency or cancellation | REQ-0663 | `tests/it/scripts.rs::a_changed_script_set_is_announced_to_the_clients_that_listen` |
//! | A printed line reaches caller stderr or the legacy log at the requested level, separately from the result. | configuration, project-model or command-line parsing | REQ-0790 | `tests/it/scripts.rs::printed_text_goes_to_the_log_the_client_asked_for` |
//! | Modern script print output stays out of protocol log messages, including arbitrary user data. | configuration, project-model or command-line parsing | REQ-0658, REQ-0790 | `tests/it/bounded_results.rs::modern_script_print_is_never_an_mcp_logging_message` |
//! | The complete modern structured text copy fits without displacing the value, diagnostics or final provenance. | a pure data structure or algorithm | REQ-0751, REQ-0767 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::modern_structured_text_copy_fits_without_displacing_result_or_provenance` |
//! | UTF-8 output bounds preserve complete diagnostic pairs and count omissions. | a pure data structure or algorithm | REQ-0751 | `tests/it/bounded_results.rs::bounded_results_keep_diagnostic_objects_and_text_in_sync` |
//! | Transaction diff truncation preserves the status and counts. | a pure data structure or algorithm | REQ-0754 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::transaction_result_keeps_status_under_the_byte_limit` |
//! | Any line leaves the session serving the next request. | error path that no source file can reach | — | `tests/it/conformance.rs::any_line_leaves_the_session_serving` |
//! | Modern result identity is emitted when it fits without displacing bounded tool output. | configuration, project-model or command-line parsing | REQ-0744, REQ-0751 | `tests/it/bounded_results.rs::modern_success_responses_include_server_identity_within_the_result_bound` |
//! | Modern unpaged lists omit nextCursor and reject every supplied cursor. | configuration, project-model or command-line parsing | REQ-0671 | `tests/it/wire_metadata.rs::modern_lists_finish_without_cursor_and_reject_unissued_cursors` |
//! | Server shutdown sends cancellation and completion on each surviving subscription stream. | concurrency or cancellation | REQ-0663 | `../../tests/it/daemon/mcp.rs::daemon_shutdown_completes_live_mcp_subscriptions` |
//! | Malformed cancellation does not release a live subscription ID; client closure ends its stream. | concurrency or cancellation | REQ-0663, REQ-0749 | `tests/it/scripts.rs::malformed_cancellation_does_not_close_a_subscription` |
//! | Modern request metadata validates optional client identity and log level on all methods. | configuration, project-model or command-line parsing | REQ-0671, REQ-0744 | `tests/it/wire_metadata.rs::modern_requests_validate_optional_metadata_before_dispatch` |
//! | Modern client capabilities, extension keys, and implementation metadata validate nested types while accepting unknown fields. | configuration, project-model or command-line parsing | REQ-0671, REQ-0744 | `tests/it/wire_metadata.rs::modern_requests_validate_nested_client_metadata` |
//! | Modern resource reads and tool calls validate continuation fields without accepting implicit state. | configuration, project-model or command-line parsing | REQ-0671, REQ-0744 | `tests/it/wire_metadata.rs::modern_request_continuation_fields_are_validated_without_reusing_state` |
//! | Modern metadata cannot inherit a version from a legacy handshake. | configuration, project-model or command-line parsing | REQ-0671, REQ-0744 | `tests/it/wire_metadata.rs::modern_metadata_without_version_does_not_inherit_legacy_state` |
//! | Explicit legacy metadata cannot carry modern-only fields. | configuration, project-model or command-line parsing | REQ-0671, REQ-0744 | `tests/it/wire_metadata.rs::explicit_legacy_version_cannot_carry_modern_metadata` |
//! | A malformed duplicate request cannot answer the active request's ID. | concurrency or cancellation | REQ-0671 | `tests/it/call_lifecycle.rs::malformed_duplicate_request_cannot_reply_to_the_live_request_id` |
//! | Unoffered modern methods are not advertised and are refused. | configuration, project-model or command-line parsing | REQ-0671 | `tests/it/wire_metadata.rs::modern_discovery_does_not_offer_unimplemented_methods` |
//! | Even unsupported subscription filters have their schema types checked. | configuration, project-model or command-line parsing | REQ-0671, REQ-0663 | `tests/it/scripts.rs::subscriptions_validate_unoffered_filters_before_acknowledgement` |
//! | Modern progress tokens are strings or integers; a fractional token is refused before evaluation. | configuration, project-model or command-line parsing | REQ-0750 | `tests/it/call_lifecycle.rs::modern_progress_tokens_must_be_strings_or_integers` |
//! | Subscription IDs remain occupied until cancelled, including empty filters, with a bounded number of streams. | concurrency or cancellation | REQ-0663 | `tests/it/scripts.rs::subscriptions_keep_request_ids_and_bound_active_streams` |
//! | Stopping the last resource watch releases the snapshot and an in-flight read cannot restore it. | concurrency or cancellation | REQ-0663 | `tests/crates/vlie-mcp-tests/tests/it/resource_watch.rs::stopped_watch_releases_its_snapshot_even_during_a_refresh` |
//! | Trimming introduced diagnostics preserves the longest fitting ordered prefix. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::trimming_diagnostics_preserves_the_longest_fitting_ordered_prefix` |
//! | Progress tokens belong to one active request, including subscriptions, until completion or cancellation. | concurrency or cancellation | REQ-0750 | `tests/it/call_lifecycle.rs::active_requests_reserve_progress_tokens_until_completion_or_cancellation` |
//! | The session clock determines when progress starts and renews its budget. | concurrency or cancellation | REQ-0750 | `tests/it/session_admission.rs::progress_uses_the_session_clock_for_window_start_and_renewal` |
//! | A progress burst is bounded per request without regressing sent values. | a pure data structure or algorithm | REQ-0750 | `tests/crates/vlie-mcp-tests/tests/it/rate_limits.rs::progress_window_limits_a_burst_and_preserves_monotonic_values` |
//! | Accepted cancellation emits debug categories without untrusted request IDs or reason text. | concurrency or cancellation | REQ-0749 | `tests/crates/vlie-mcp-tests/tests/it/session_admission.rs::cancellation_debug_records_exclude_untrusted_ids_and_reasons` |
//! | Sessions preserve per-call options and progress. | concurrency or cancellation | REQ-0750 | `tests/it/conformance.rs::call_state_and_progress_are_request_local` |
//! | Invalid JSON, protocol parameters, and correctable tool failures use their respective error forms. | configuration, project-model or command-line parsing | REQ-0660 | `tests/it/conformance.rs::validation_distinguishes_protocol_errors_from_correctable_calls` |
//! | Over-limit frames are drained and later requests remain readable. | error path that no source file can reach | REQ-0659 | `tests/it/call_lifecycle.rs::frame_limit_preserves_framing_and_uses_a_custom_error` |
//! | A full evaluation queue does not obstruct cancellation or discovery. | concurrency or cancellation | REQ-0749 | `tests/it/call_lifecycle.rs::a_full_queue_still_accepts_cancellation_and_discovery` |
//! | Text and error truncation retain the longest fitting UTF-8 prefix. | a pure data structure or algorithm | REQ-0751 | `tests/it/bounded_results.rs::oversized_text_and_errors_keep_the_longest_fitting_prefix` |
//! | EOF cancels active and queued calls. | concurrency or cancellation | REQ-0749 | `tests/it/call_lifecycle.rs::eof_cancels_running_and_queued_calls` |
//! | A failed output writer cancels running work before the input closes. | error path that no source file can reach | REQ-0749 | `tests/it/call_lifecycle.rs::output_failure_cancels_evaluation_while_input_is_open` |
//! | A failed evaluator answers each non-cancelled active and queued request with a correlated internal error and releases reservations. | concurrency or cancellation | REQ-0671, REQ-0749 | `tests/it/call_lifecycle.rs::evaluator_panic_replies_to_active_and_queued_requests` |
//! | Completed evaluations still consume admission attempts until the fixed window renews, independently of discovery. | a pure data structure or algorithm | REQ-0659 | `tests/crates/vlie-mcp-tests/tests/it/session_admission.rs::completed_calls_still_count_toward_the_invocation_limit` |
//! | The advertised tool schema declares the mutually exclusive script/name choice and base constraints. | configuration, project-model or command-line parsing | REQ-0660 | `tests/it/conformance.rs::tool_declaration_expresses_the_script_choice_and_base_constraints` |
//! | Resource provider failure returns a correlated internal error without stopping discovery or later reads. | error path that no source file can reach | REQ-0671 | `tests/it/conformance.rs::resource_provider_failures_are_correlated_internal_errors` |
//! | A failed resource-list refresh retains the last successful snapshot. | error path that no source file can reach | REQ-0663 | `tests/crates/vlie-mcp-tests/tests/it/resource_watch.rs::failed_refresh_preserves_the_snapshot_until_a_successful_read` |
//! | Modern envelopes match the published request, error, and result ID and member shapes. | configuration, project-model or command-line parsing | REQ-0671, REQ-0742 | `tests/it/wire_metadata.rs::modern_wire_envelopes_correlate_valid_ids_and_reject_invalid_messages` |
//! | Every offered modern method requires its own valid metadata envelope before any dispatch. | configuration, project-model or command-line parsing | REQ-0671, REQ-0744 | `tests/it/wire_metadata.rs::every_modern_method_requires_its_own_metadata_envelope` |
//! | Modern offered result, tool, resource, and text payloads match the published fields. | configuration, project-model or command-line parsing | REQ-0662, REQ-0742 | `tests/it/bounded_results.rs::modern_offered_results_carry_the_published_payload_shapes` |
//! | Direct stdio and daemon relay preserve split and coalesced frames, oversized-frame recovery and script print output on caller stderr. | concurrency or cancellation | REQ-0661, REQ-0743, REQ-0790 | `../../tests/it/mcp_process.rs::mcp_stdio_and_daemon_relay_preserve_frame_boundaries_and_limits` |
//! | A mapped MCP attachment authorizes the root and maps print output to the calling client stderr. | configuration, project-model or command-line parsing | REQ-0790 | `../../tests/it/daemon/address/mcp.rs::mapped_agent_mcp_entry` |
//! | A panicked evaluator ends the worker and surfaces a session error. | error path that no source file can reach | — | `tests/it/call_lifecycle.rs::evaluator_panic_is_returned_as_a_session_error` |
//! | An evaluator panic stays the session's error when the client left before its replies. | error path that no source file can reach | — | `tests/it/call_lifecycle.rs::evaluator_panic_outranks_the_replies_a_departed_client_misses` |
//! | Bounded results preserve text-source provenance of clean files. | a pure data structure or algorithm | REQ-0767 | `tests/it/bounded_results.rs::bounded_results_keep_the_text_sources_of_clean_files` |
//! | Disk policy is optional and boolean. | configuration, project-model or command-line parsing | REQ-0767 | `tests/it/wire_metadata.rs::the_disk_argument_defaults_to_false_and_is_a_boolean` |
//! | Evaluator-side invalid parameters become protocol errors after requested print output. | error path that no source file can reach | REQ-0671 | `tests/it/call_lifecycle.rs::evaluator_invalid_params_becomes_json_rpc_error` |
//! | A script can be listed, read, and evaluated by its advertised name. | configuration, project-model or command-line parsing | REQ-0742 | `tests/it/scripts.rs::a_script_is_listed_read_and_called_by_its_name` |
//! | An oversized script result fails instead of producing a misleading truncated value. | a pure data structure or algorithm | REQ-0751 | `tests/it/scripts.rs::a_result_that_does_not_fit_is_an_error_and_never_cut` |
//! | Transaction truncation reports an oversized value and preserves its byte count. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::transaction_result_reports_an_oversized_value_as_an_error` |
//! | A diagnostic omission summary cannot displace and cut a complete script value. | error path that no source file can reach | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::diagnostic_summary_cannot_cut_a_script_value` |
//! | An oversized value still carries fitting source-provenance records. | error path that no source file can reach | REQ-0767 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::oversized_script_value_keeps_fitting_provenance` |
//! | Rebudgeting a transaction cannot keep a successful report when required provenance is refused. | error path that no source file can reach | REQ-0767, REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::transaction_rebudgeting_cannot_report_success_without_required_provenance` |
//! | A provenance-only result uses its available byte bound without reserving an unnecessary summary. | a pure data structure or algorithm | REQ-0751, REQ-0767 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::provenance_only_result_does_not_reserve_an_unneeded_summary` |
//! | A fitting transaction value survives trimming a large introduced-diagnostic list. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::small_transaction_value_survives_trimming_a_large_diagnostic_delta` |
//! | The CLI evaluation retains mandatory status and counts at the minimum byte bound. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::cli_evaluation_metadata_fits_the_minimum_bound` |
//! | A large introduced-diagnostic payload leaves room for the mandatory transaction metadata. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::large_diagnostic_payloads_leave_mandatory_transaction_metadata` |
//! | Malformed embedding-host evaluation metadata becomes a bounded error. | error path that no source file can reach | REQ-0671, REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::malformed_evaluation_metadata_is_a_tool_error` |
//! | The whole result and provenance fit their exact encoded byte bound. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::escaped_result_and_provenance_fit_the_exact_bound` |
//! | Transaction metadata fits the minimum tool output bound in either protocol revision. | error path that no source file can reach | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::transaction_metadata_fits_the_minimum_tool_output_bound` |
//! | A metadata overflow preserves the write outcome under the bound. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::oversized_transaction_metadata_preserves_the_write_outcome` |
//! | The introduced-diagnostic list fits with the transaction status and counts. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::transaction_result_bounds_introduced_diagnostics_delta_under_limit` |
//! | An oversized value is dropped before trimming introduced errors. | a pure data structure or algorithm | REQ-0751 | `tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs::bound_evaluation_drops_oversized_result_before_trimming_introduced_errors` |
//! | Evaluation context shares its cancellation flag and forwards exact progress values. | concurrency or cancellation | REQ-0749, REQ-0750 | `tests/it/eval_context.rs::eval_context_shares_cancellation_and_forwards_progress_unchanged` |
//! | Admissions renew at their exact fixed-window boundary, including zero and changed capacities. | a pure data structure or algorithm | REQ-0659 | `tests/it/rate_limits.rs::admission_window_counts_only_accepted_attempts_and_renews_at_boundary` |
//! | Duplicate or decreasing progress uses neither the budget nor the monotonic cursor. | a pure data structure or algorithm | REQ-0750 | `tests/it/rate_limits.rs::rejected_progress_does_not_spend_budget_or_advance_cursor` |
//! | Additional resource listeners share a snapshot, including description and schema changes; stopping an inactive watch is idempotent. | a pure data structure or algorithm | REQ-0663 | `tests/it/resource_watch.rs::multiple_listeners_share_a_snapshot_until_the_last_one_stops` |
//! | Generated string and integer request IDs round-trip in both protocol revisions with identity preserved. | property over generated input | REQ-0671 | `tests/it/wire_metadata.rs::generated_request_ids_round_trip_without_numeric_or_text_coercion` |
//! | Modern extension keys obey the prefix-label, path and character boundaries. | configuration, project-model or command-line parsing | REQ-0671 | `tests/it/wire_metadata.rs::extension_key_grammar_checks_each_boundary_character` |
//! | Legacy initialization gates pre-handshake requests, permits waiting pings, and completes once. | configuration, project-model or command-line parsing | REQ-0742 | `tests/it/wire_metadata.rs::legacy_handshake_gates_calls_and_can_only_be_completed_once` |
//! | Invalid call argument fields yield specific bounded tool errors in either protocol revision. | configuration, project-model or command-line parsing | REQ-0660 | `tests/it/wire_metadata.rs::tool_arguments_report_the_specific_invalid_field_in_both_revisions` |
//! | Oversized input drains exactly the offending line, counting its delimiter against the bound. | error path that no source file can reach | REQ-0659 | `tests/it/call_lifecycle.rs::frame_limit_counts_the_newline_and_drains_only_the_oversized_frame` |
//! | Shutdown completes surviving modern subscriptions; client EOF sends no terminal notifications. | concurrency or cancellation | REQ-0663 | `tests/it/session_admission.rs::shutdown_completes_only_live_modern_subscription_streams` |
//! | A read that observes shutdown after returning a frame skips that frame. | concurrency or cancellation | REQ-0749 | `tests/it/call_lifecycle.rs::shutdown_during_a_frame_read_skips_that_frame` |
//! | An input transport error is returned without a JSON-RPC response. | error path that no source file can reach | — | `tests/it/call_lifecycle.rs::input_read_failure_is_returned_without_a_protocol_reply` |
//! | A transport output failure remains the session error if the evaluator then panics. | error path that no source file can reach | — | `tests/it/call_lifecycle.rs::output_failure_outranks_a_subsequent_evaluator_panic` |
//! | Generated text, including escaped controls and multibyte characters, fits its exact byte limit and clips only at character boundaries. | property over generated input | REQ-0751 | `tests/it/result_encoding.rs::escaped_text_encoding_obeys_exact_byte_boundary_for_generated_strings` |
//! | Host evaluation metadata cannot overwrite the diagnostic objects owned by the MCP item encoder. | a pure data structure or algorithm | REQ-0746 | `tests/it/result_encoding.rs::evaluation_metadata_cannot_replace_the_diagnostic_objects` |
//! | Every malformed required or optional field in a host report produces a bounded error in either encoder. | configuration, project-model or command-line parsing | REQ-0671, REQ-0751 | `tests/it/result_encoding.rs::evaluation_metadata_rejects_each_malformed_field` |
//! | A provenance block remains whole even when the omission summary cannot fit. | a pure data structure or algorithm | REQ-0751, REQ-0767 | `tests/it/result_encoding.rs::provenance_survives_when_no_omission_summary_can_fit` |
//! | The omission summary displaces the last retained item when it exhausts the remaining bound. | a pure data structure or algorithm | REQ-0751 | `tests/it/result_encoding.rs::omission_summary_evicts_the_last_retained_item_when_needed` |
//! | Oversized host extensions cannot hide the CLI transaction status or mandatory counts. | a pure data structure or algorithm | REQ-0751, REQ-0754 | `tests/it/result_encoding.rs::cli_compact_metadata_keeps_write_outcome_even_with_host_extensions` |
//! | A compact transaction error keeps the whole text-source provenance when it fits with the write outcome. | a pure data structure or algorithm | REQ-0751, REQ-0767 | `tests/it/result_encoding.rs::compact_transaction_error_retains_fitting_provenance` |
//! | An oversized CLI value reports its exact escaped serialized size. | a pure data structure or algorithm | REQ-0751 | `tests/it/result_encoding.rs::oversized_cli_result_reports_the_exact_serialized_byte_count` |
//!
//! Worker startup errors come from operating-system thread creation. The
//! evaluator and watcher run on real scoped threads, with memory-backed
//! I/O and an embedding-supplied monotonic clock for rate decisions. The
//! script-list polling contract retains its real wakeup test, while the
//! snapshot decisions use a direct resource-watch test. Result-shape
//! guards after bounded encoding defend internal invariants; valid host
//! evaluation metadata and the supported minimum bound make the final
//! compact report fit even with maximum-size counters. Tests assert exact
//! encoded lengths and retained output. The amount of internal encoding
//! work is a property of the implementation reviewed at its sizing loops.

pub mod notify;
mod protocol;
pub mod rate_limits;
pub mod result;
mod session;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value};
use vlie_runtime::evaluation::{EvalMode, Verify};

pub use protocol::{MAX_OUTPUT_BYTES, MIN_OUTPUT_BYTES};
pub use result::bound_evaluation;

pub use session::{serve, serve_with_shutdown};

/// A workspace evaluator supplied by the embedding application.
pub trait EvalHost: Sync {
    /// Returns the reference text for the bindings this host exposes.
    fn api_reference(&self) -> &str;

    /// Returns the scripts a caller may run by name, in name order.
    ///
    /// The session asks on every listing and at a fixed interval while a
    /// client waits for changes, so the host reads only what lists them.
    fn scripts(&self, root: &Path) -> Vec<PackagedScript>;

    /// Deliver requested script print output on the caller's separate text
    /// stream, never as a modern MCP notification or an operational log.
    /// A host with multiple sessions routes these bytes to this session alone.
    fn script_output(&self, text: &str);

    /// Evaluates a script in the requested mode with fresh per-call state.
    ///
    /// The host must refuse commits in untrusted workspaces, enforce the step
    /// and verification options, and stop work
    /// promptly when the context reports cancellation. It must leave the
    /// protocol's byte streams to the session. Report correctable failures as
    /// tool outcomes. An unwind escaping the evaluator terminates the worker
    /// and returns errors for its pending non-cancelled evaluations. Hosts using query-level
    /// cancellation must handle it at their own evaluation boundary.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::Untrusted`] when the call needs the user's trust in
    /// the workspace, or [`EvalError::InvalidParams`] when the call passes
    /// invalid parameters (REQ-0671); the session answers both as JSON-RPC
    /// errors.
    fn eval(
        &self,
        code: &Code,
        options: &EvalOptions,
        context: &EvalContext<'_>,
    ) -> Result<EvalOutcome, EvalError>;
}

/// What a call evaluates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code {
    /// The script text itself.
    Inline(String),
    /// The name of a script the host lists.
    Packaged(String),
}

/// One script a caller may run by name, listed as `vlie://scripts/<name>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagedScript {
    /// Its name, of characters a URI path holds unescaped.
    pub name: String,
    /// What it does, in one line.
    pub description: String,
    /// The JSON Schema of its arguments, the resource's content.
    pub arguments: Value,
}

/// A protocol-level refusal returned by [`EvalHost::eval`], answered as a
/// JSON-RPC error rather than a tool result.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EvalError {
    /// Lack of the user's trust in the workspace (`-32010`), with a message
    /// that names the command that grants it.
    #[error("{0}")]
    Untrusted(String),
    /// Invalid request parameters (`-32602`, REQ-0671), such as an invalid
    /// source overlay, along with any log printed before the failure.
    #[error("{message}")]
    InvalidParams {
        /// Validation error message.
        message: String,
        /// Text printed by the script before the invalid call (REQ-0790).
        log: String,
    },
}

/// Evaluation options validated by the session.
#[derive(Debug)]
pub struct EvalOptions {
    /// Workspace selected by the embedding application.
    pub root: PathBuf,
    /// Values for the script's declared arguments, by name.
    pub args: Map<String, Value>,
    /// Whether to skip bringing the project model up to date first.
    pub no_sync: bool,
    /// Whether to read saved files where an editor holds an unsaved buffer.
    pub disk: bool,
    /// Optional Git ref to analyze through a read-only overlay without a worktree.
    pub base: Option<String>,
    /// Transaction mode.
    pub mode: EvalMode,
    /// Verification of staged edits.
    pub verify: Verify,
    /// Explicit permission to edit uncommitted source.
    pub allow_dirty: bool,
    /// Maximum serialized tool-result bytes, including truncation metadata.
    pub max_output_bytes: usize,
    /// Step budget, or the host's default budget when absent.
    pub max_steps: Option<u64>,
}

/// Request-scoped cancellation and progress supplied to the evaluator.
pub struct EvalContext<'a> {
    cancelled: &'a Arc<AtomicBool>,
    progress: &'a dyn Fn(u64, Option<u64>),
}

impl<'a> EvalContext<'a> {
    /// Creates an evaluation context with the given cancellation flag and
    /// progress callback.
    pub fn new(cancelled: &'a Arc<AtomicBool>, progress: &'a dyn Fn(u64, Option<u64>)) -> Self {
        Self {
            cancelled,
            progress,
        }
    }

    /// Returns whether the client cancelled this evaluation.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// The flag [`Self::is_cancelled`] reads, for a host that hands it on.
    pub fn cancelled(&self) -> &Arc<AtomicBool> {
        self.cancelled
    }

    /// Reports completed work and an optional total to a subscribed caller.
    pub fn progress(&self, completed: u64, total: Option<u64>) {
        (self.progress)(completed, total);
    }
}

/// One result item, in the order supplied by the evaluator.
#[derive(Clone)]
pub enum EvalItem {
    /// A script's result, given whole or, when it doesn't fit the output
    /// bound, replaced by an error: a cut value would still look like one.
    Result(String),
    /// Plain script output or a user-facing error message.
    Text(String),
    /// A diagnostic rendered by the host using the CLI's diagnostic formats.
    Diagnostic {
        /// The unmodified CLI JSON diagnostic object, including its `file`.
        object: Value,
        /// The same diagnostic rendered as plain text.
        text: String,
    },
}

/// Evaluation output, including correctable script or host errors.
#[derive(Clone)]
pub struct EvalOutcome {
    items: Vec<EvalItem>,
    text_sources: Option<String>,
    is_error: bool,
    log: String,
    evaluation: Option<Value>,
}

impl EvalOutcome {
    /// Returns a successful evaluation's items.
    pub fn success(items: Vec<EvalItem>) -> Self {
        Self {
            items,
            text_sources: None,
            is_error: false,
            log: String::new(),
            evaluation: None,
        }
    }

    /// Returns an error message visible to the caller as tool output.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            items: vec![EvalItem::Text(message.into())],
            text_sources: None,
            is_error: true,
            log: String::new(),
            evaluation: None,
        }
    }

    /// Adds where the text the answer reflects came from, as the last block
    /// of the result. The output bound never omits or cuts it: an answer
    /// that can't hold it becomes an error (REQ-0767).
    #[must_use]
    pub fn with_text_sources(mut self, records: String) -> Self {
        self.text_sources = Some(records);
        self
    }

    /// Attach the shared evaluation result and transaction status.
    #[must_use]
    pub fn with_evaluation(mut self, evaluation: Value) -> Self {
        self.is_error = evaluation["ok"] == false;
        self.evaluation = Some(evaluation);
        self
    }

    /// Adds what the script printed, which goes to the caller's separate
    /// output stream in the modern revision or legacy log notifications,
    /// never into the result (REQ-0790).
    #[must_use]
    pub fn with_log(mut self, log: String) -> Self {
        self.log = log;
        self
    }
}
