// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP 3.18 protocol types, transport, middleware, capability negotiation, and stateless
//! conversions (SPC-0260).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An event reaches only the session whose thread raised it. | concurrency or cancellation | REQ-9956 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::an_event_reaches_only_the_session_of_its_thread` |
//! | A warning of an analysis worker reaches the session its pool works for. | concurrency or cancellation | REQ-9956 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::a_warning_of_an_analysis_worker_is_its_sessions` |
//! | A failed client delivery uses the selected stderr log format. | an error path that no source file can reach | REQ-8877 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::failed_client_deliveries_use_json_stderr` |
//! | A client that does not read stops the session at its limits, and gets every answer once it reads. | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_link.rs::a_client_that_does_not_read_stops_the_session` |
//! | A lifecycle request is dispatched as a request and cannot be cancelled. | concurrency or cancellation | REQ-1299 | `tests/crates/vlie-lsp-protocol-tests/tests/it/concurrency.rs::a_lifecycle_request_is_dispatched_as_one_and_not_cancelled` |
//! | A cancellation reaches a request that waits behind others. | concurrency or cancellation | REQ-1299 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::cancellation_passes_the_requests_that_wait` |
//! | A cancellation reaches a request behind output the client does not read. | concurrency or cancellation | REQ-1299 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::cancellation_reaches_a_request_behind_blocked_output` |
//! | An answer of the client is reached past the limit of requests in flight. | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::a_client_answer_is_reached_past_the_limit_and_in_order` |
//! | An invalid answer ends the server's request it names. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::an_invalid_answer_ends_the_request_of_the_server` |
//! | A report that a message could not be read gets no answer. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::a_report_of_the_client_is_not_answered` |
//! | A flood of messages that take no room leaves the handlers and the writer their turn. | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::an_answer_leaves_during_a_flood_of_cancellations` |
//! | A server request whose caller stopped waiting is forgotten. | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_link.rs::abandoned_requests_are_forgotten` |
//! | A session ends in bounded time although its client does not read. | concurrency or cancellation | REQ-9959 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport.rs::a_session_ends_although_its_client_does_not_read` |
//! | Reports and logs give way at the output limit, and responses do not. | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_link.rs::reports_and_logs_give_way_at_the_limit` |
//! | Only the fields LSP types as `uinteger` have its range. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/router_uinteger.rs::only_a_uinteger_field_has_the_range_of_one` |
//! | Malformed lifecycle requests do not advance the session phase. | an error path that no source file can reach | REQ-1296 | `tests/crates/vlie-lsp-protocol-tests/tests/it/lifecycle.rs::malformed_lifecycle_messages_leave_the_phase_unchanged` |
//! | A client can repeat an `initialize` request that was refused for the range of an integer. | an error path that no source file can reach | REQ-1296 | `tests/crates/vlie-lsp-protocol-tests/tests/it/lifecycle.rs::an_initialize_request_past_the_range_of_a_uinteger_can_be_repeated` |
//! | Fallback logging releases the shared session registry before I/O. | concurrency or cancellation | REQ-9956 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::fallback_stderr_does_not_hold_the_session_registry` |
//! | A typed message and its answer keep the JSON-RPC form on the wire. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/bridge.rs::review_client_bridge_round_trips_responses_and_notifications` |
//! | An answer of another type, or an error, fails the call alone. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/bridge.rs::an_answer_is_the_result_of_its_type_or_an_error` |
//! | Every message to the client passes the capability filter. | configuration, project-model or command-line parsing | REQ-9819 | `tests/crates/vlie-lsp-protocol-tests/tests/it/bridge.rs::every_message_passes_the_capability_filter` |
//! | A call that waits when the session ends is told so. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/bridge.rs::a_call_ends_with_its_session` |
//! | Only a request the protocol lets the server cancel answers `ServerCancelled`. | concurrency or cancellation | REQ-9816 | `tests/crates/vlie-lsp-protocol-tests/tests/it/cancellation.rs::the_server_cancels_only_what_the_protocol_lets_it` |
//! | A cancellation in a handler becomes the error of its request. | concurrency or cancellation | REQ-9817 | `tests/crates/vlie-lsp-protocol-tests/tests/it/cancellation.rs::a_cancelled_handler_answers_with_an_error` |
//! | A propagated panic is not a cancellation. | a pure data structure or algorithm | REQ-8309 | `tests/crates/vlie-lsp-protocol-tests/tests/it/cancellation.rs::a_propagated_panic_is_not_a_cancellation` |
//! | A panic in a notification handler is reported, and the session goes on. | an error path that no source file can reach | REQ-9942 | `tests/crates/vlie-lsp-protocol-tests/tests/it/cancellation.rs::a_panicking_notification_handler_is_reported_and_survived` |
//! | A write that waits cancels the revision. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/cancellation.rs::a_waiting_write_cancels_its_revision` |
//! | Cancelling a request drops its work and no other. | concurrency or cancellation | REQ-1299 | `tests/crates/vlie-lsp-protocol-tests/tests/it/concurrency.rs::cancelling_a_request_drops_its_work_alone` |
//! | An ID in flight is refused before its handler runs. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/concurrency.rs::a_repeated_id_is_refused_without_dispatch` |
//! | Each phase of a session admits its own messages alone. | a pure data structure or algorithm | REQ-1296 | `tests/crates/vlie-lsp-protocol-tests/tests/it/lifecycle.rs::each_phase_admits_its_requests_alone` |
//! | The exit code tells whether `shutdown` came before `exit`. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/lifecycle.rs::exit_ends_every_phase_and_reports_whether_shutdown_came_first` |
//! | A log event is sent once, as its level, its target and the trace level say. | a pure data structure or algorithm | REQ-9956 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::an_event_is_sent_as_its_level_and_target_say` |
//! | A session whose client has gone leaves the log, and its event is kept on stderr. | an error path that no source file can reach | REQ-0932 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::a_session_whose_client_has_gone_leaves_the_log` |
//! | A panic is logged once, where it starts. | an error path that no source file can reach | REQ-8311 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging.rs::a_panic_is_logged_once_with_its_message_and_location` |
//! | A panic record names the workspace and the request, never the text of the panic. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging_scope.rs::every_panic_of_a_process_is_recorded` |
//! | A log line goes to the stderr of the session it is written for. | concurrency or cancellation | REQ-9956 | `tests/crates/vlie-lsp-protocol-tests/tests/it/logging_scope.rs::a_line_goes_to_the_stderr_of_its_scope` |
//! | Every partial result precedes the response. | concurrency or cancellation | REQ-9827 | `tests/crates/vlie-lsp-protocol-tests/tests/it/partial.rs::the_response_follows_every_partial_result` |
//! | A late worker cannot send on a token that a later request uses. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/partial.rs::a_late_worker_cannot_send_on_a_reused_token` |
//! | The editor protocol lists its requests, commands, settings and options. | configuration, project-model or command-line parsing | REQ-3681 | `tests/crates/vlie-lsp-protocol-tests/tests/it/protocol.rs::the_experimental_capability_is_the_contract_of_the_editors` |
//! | A malformed initialization option keeps its default and no other. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/protocol_initialization.rs::a_malformed_option_is_ignored_alone` |
//! | A standard request takes named parameters in range. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/router.rs::a_standard_request_takes_named_parameters` |
//! | A request for a refused document is refused wherever its method names it. | an error path that no source file can reach | REQ-9942 | `tests/crates/vlie-lsp-protocol-tests/tests/it/router.rs::a_request_for_a_refused_document_is_refused` |
//! | The error that stopped the server names its cause. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/server_error.rs::the_error_that_stopped_the_server_names_its_cause` |
//! | Broken framing ends the session, and an intact message in any cut does not. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport.rs::broken_framing_ends_the_session_and_names_the_reason` |
//! | The effects of a message are written before the next one is handled. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport.rs::the_effects_of_a_message_are_written_before_the_next_is_handled` |
//! | The session reads a bounded number of messages ahead. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::the_session_reads_a_bounded_number_of_messages_ahead` |
//! | The session reads a bounded number of bytes ahead. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_inlet.rs::the_session_reads_a_bounded_number_of_bytes_ahead` |
//! | A full queue of messages stops the handlers, and one below the limit does not. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_link.rs::a_queue_of_messages_at_its_limit_stops_the_handlers` |
//! | A full queue of bytes stops the handlers, and one below the limit does not. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/transport_link.rs::a_queue_of_bytes_at_its_limit_stops_the_handlers` |
//! | A message its client cannot take is written to stderr. | an error path that no source file can reach | REQ-9822 | `tests/crates/vlie-lsp-protocol-tests/tests/it/window_log.rs::a_message_the_client_cannot_take_is_written_to_stderr` |
//! | The memory of a burst of requests is given back. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-protocol-tests/tests/allocation.rs::a_burst_of_requests_is_reclaimed` |
//! | The memory of a burst of partial-result streams is given back. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-protocol-tests/tests/allocation.rs::a_burst_of_streams_is_reclaimed` |
//! | Precomputed reports respect the severity floor. | configuration, project-model or command-line parsing | REQ-3200 | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics.rs::precomputed_findings_respect_the_configured_severity_floor` |
//! | A partial view marks the combined file report. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics.rs::one_partial_view_marks_the_entire_file_report` |
//! | The one edit a notification's changes reduce to gives the text they give one by one. | a pure data structure or algorithm | REQ-8019 | `tests/crates/vlie-lsp-protocol-tests/tests/it/document_edits.rs::a_batch_of_changes_reduces_to_one_edit` |
//! | That edit runs from the first changed byte to the last. | a pure data structure or algorithm | REQ-8019 | `tests/crates/vlie-lsp-protocol-tests/tests/it/document_edits.rs::the_coalesced_edit_spans_only_changed_bytes` |
//! | Diagnostic `relatedInformation` locations map through the connection's `UriMapper`. | a pure data structure or algorithm | REQ-9862 | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics.rs::related_information_maps_locations_through_uri_mapper` |
//! | Creation guards retain pending paths and release only the matching generation. | a pure data structure or algorithm | REQ-9867 | `tests/crates/vlie-lsp-protocol-tests/tests/it/file_ops_guard.rs::creation_guard_preserves_pending_paths_and_generations` |
//! | Byte positions inside characters and CRLF map to valid protocol coordinates. | a pure data structure or algorithm | REQ-9815 | `tests/crates/vlie-lsp-protocol-tests/tests/it/position.rs::byte_positions_inside_characters_and_crlf_clamp` |
//! | Flat document symbols use the document capability. | configuration, project-model or command-line parsing | REQ-9819 | `tests/crates/vlie-lsp-protocol-tests/tests/it/capabilities_items.rs::flat_document_symbols_use_the_document_symbol_capability` |
//! | Code action resolve uses the offer filter. | configuration, project-model or command-line parsing | REQ-9819 | `tests/crates/vlie-lsp-protocol-tests/tests/it/capabilities.rs::resolved_actions_filter_diagnostics_and_preference_like_offered_actions` |
//! | Dynamic registration uses exact feature capability paths. | configuration, project-model or command-line parsing | REQ-8807 | `tests/crates/vlie-lsp-protocol-tests/tests/it/registration.rs::dynamic_registration_is_scoped_to_the_actual_feature_path` |
//! | Long UTF-8 lines clamp at byte and character boundaries. | a pure data structure or algorithm | REQ-9815 | `tests/crates/vlie-lsp-protocol-tests/tests/it/position.rs::utf8_offsets_clamp_on_long_lines` |
//! | URI queries, fragments and NUL bytes cannot name documents. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-lsp-protocol-tests/tests/it/uri.rs::uri_paths_do_not_consume_queries_or_fragments` |
//! | Every boundary of a text round-trips through its position, and no position leads into a character. | a property over generated input | REQ-9815 | `tests/crates/vlie-lsp-protocol-tests/tests/it/position.rs::boundaries_round_trip_and_positions_reach_only_boundaries` |
//! | A client that lists no supported encoding gets UTF-16. | configuration, project-model or command-line parsing | REQ-9814 | `tests/crates/vlie-lsp-protocol-tests/tests/it/position.rs::negotiation_prefers_utf8_then_utf32_then_utf16` |
//! | A location counts in the negotiated encoding. | a pure data structure or algorithm | REQ-9815 | `tests/crates/vlie-lsp-protocol-tests/tests/it/convert.rs::a_range_is_a_location_in_the_negotiated_encoding` |
//! | A result in a file without a URI is an internal error. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/convert.rs::a_file_with_no_uri_is_an_internal_error` |
//! | A client without library locations gets an answer that leaves them out. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/convert.rs::a_client_without_library_locations_gets_none` |
//! | A dynamic client gets each feature at its level, once. | configuration, project-model or command-line parsing | REQ-1303 | `tests/crates/vlie-lsp-protocol-tests/tests/it/registration.rs::a_dynamic_client_gets_a_capability_at_its_level` |
//! | A static client gets every feature at `initialize`. | configuration, project-model or command-line parsing | REQ-8807 | `tests/crates/vlie-lsp-protocol-tests/tests/it/registration.rs::a_static_client_gets_every_capability_at_initialize` |
//! | The action kinds carry documentation for a client that takes it. | configuration, project-model or command-line parsing | REQ-9876 | `tests/crates/vlie-lsp-protocol-tests/tests/it/registration.rs::dynamic_and_static_action_options_honor_documentation_support` |
//! | Each boolean client capability turns on its own flag. | configuration, project-model or command-line parsing | REQ-9819 | `tests/crates/vlie-lsp-protocol-tests/tests/it/capabilities_negotiated.rs::a_boolean_capability_turns_on_its_own_flag` |
//! | A kind the client lacks becomes the nearest one it takes. | configuration, project-model or command-line parsing | REQ-9926 | `tests/crates/vlie-lsp-protocol-tests/tests/it/capabilities_items.rs::kinds_past_the_baseline_become_their_nearest_baseline_kind` |
//! | The deprecated tag replaces the deprecated property. | configuration, project-model or command-line parsing | REQ-9820 | `tests/crates/vlie-lsp-protocol-tests/tests/it/capabilities_items.rs::the_deprecated_tag_replaces_the_deprecated_property` |
//! | A Markdown message shows the code it quotes as code. | a pure data structure or algorithm | REQ-9877 | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics_message.rs::a_markdown_message_quotes_its_arguments_as_code` |
//! | A code span holds any argument: backticks, spaces at its ends and line breaks. | a pure data structure or algorithm | REQ-9877 | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics_message.rs::a_code_span_joins_the_lines_of_its_argument` |
//! | A result id survives a revision that changes no item. | incremental recomputation | REQ-9855 | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics.rs::a_result_id_survives_a_revision_that_changes_no_item` |
//! | A cancelled analysis gives no report. | concurrency or cancellation | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics.rs::a_cancelled_analysis_gives_no_report` |
//! | A baseline hides as many findings as it records, in file order. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/diagnostics.rs::a_baseline_hides_the_recorded_number_of_findings` |
//! | A reversed range refuses the whole batch of changes. | an error path that no source file can reach | REQ-8798 | `tests/crates/vlie-lsp-protocol-tests/tests/it/document_edits.rs::a_reversed_range_refuses_the_batch` |
//! | The retained token results stay within their number of documents. | a pure data structure or algorithm | REQ-8387 | `tests/crates/vlie-lsp-protocol-tests/tests/it/semantic_cache.rs::token_results_keep_a_bounded_history` |
//! | The retained token results stay within their words. | a pure data structure or algorithm | REQ-8387 | `tests/crates/vlie-lsp-protocol-tests/tests/it/semantic_cache.rs::the_word_limit_counts_the_results_that_are_kept` |
//! | The boost of an accepted completion decays with its rank. | a pure data structure or algorithm | REQ-1348 | `tests/crates/vlie-lsp-protocol-tests/tests/it/recency.rs::the_boost_decays_with_the_rank` |
//! | The published settings are the ones the server reads. | configuration, project-model or command-line parsing | REQ-9951 | `tests/crates/vlie-lsp-protocol-tests/tests/it/settings.rs::the_settings_table_is_what_the_server_reads` |
//! | The first folder that sets a key decides it. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/settings.rs::the_first_folder_that_sets_a_key_decides_it` |
//! | The deepest workspace folder names a path. | a pure data structure or algorithm | — | `tests/crates/vlie-lsp-protocol-tests/tests/it/uri_mapper.rs::the_deepest_folder_names_the_path` |
//! | Diagnostic provider identifiers and explain commands match protocol constants. | configuration, project-model or command-line parsing | REQ-8807 | `tests/crates/vlie-lsp-protocol-tests/tests/it/registration_features.rs::diagnostic_identifier_and_explain_command_match_protocol_constants` |
//! | Content-capable clients receive `vlie-lib:` URIs while copy clients receive extracted file URIs. | a pure data structure or algorithm | REQ-9874 | `tests/crates/vlie-lsp-protocol-tests/tests/it/library_uris.rs::a_client_that_fetches_content_gets_the_library_scheme` |
//! | Lazy line pieces align with line-index newline boundaries and byte ranges. | a pure data structure or algorithm | REQ-9815 | `tests/crates/vlie-lsp-protocol-tests/tests/it/text.rs::line_pieces_follow_line_index_newlines` |
//! | Text source discriminants expose stable names and value semantics. | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-lsp-protocol-tests/tests/it/text_source.rs::a_text_source_has_a_stable_name` |

pub mod bridge;
pub mod cancellation;
pub mod capabilities;
pub mod concurrency;
pub mod convert;
pub mod diagnostics;
pub mod document_edits;
pub mod file_ops_guard;
pub mod library_uris;
pub mod lifecycle;
pub mod logging;
pub mod partial;
pub mod position;
pub mod protocol;
pub mod recency;
pub mod registration;
mod registration_features;
pub mod router;
pub mod semantic_cache;
pub mod settings;
pub mod text;
pub mod text_source;
pub mod transport;
pub mod uri;
pub mod uri_mapper;
pub mod window_log;

/// The text a panic carried, for a log line or an error message.
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .or_else(|| {
            payload
                .downcast_ref::<salsa::Cancelled>()
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Why the server stopped other than by `exit`.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// The transport failed or the client left without `exit`.
    #[error("language server transport: {0}")]
    Transport(#[from] async_lsp::Error),
    /// The client's messages can't be told apart any further.
    #[error("language server transport: {0}")]
    Framing(#[from] transport::FrameError),
    /// The runtime couldn't start, or stdio couldn't be taken.
    #[error("language server runtime: {0}")]
    Io(#[from] std::io::Error),
}
