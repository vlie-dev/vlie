// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Thin client, shared CLI argument parser, daemon relay, logging,
//! terminal helpers, and build identity.
//!
//! What the `vlie` client and the `vlied` engine share: the command line, the
//! color decision, usage errors, the build identity, the handoff between the
//! two (`SPC-0750`) and the calls a daemon takes (`SPC-0755`). It depends on
//! no engine crate, so the client stays thin (`REQ-6222`).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Strict and ordinary checks preserve clean and diagnostic exit codes | configuration, project-model or command-line parsing | REQ-8408 | `tests/commands/check_cli/` |
//! | Structured output, protocol commands and offline sync exclude release checks | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-tests/tests/it/cli_public.rs::release_notice_skips_machine_output_and_offline_commands` |
//! | A release lookup that gets no response does not delay a completed check | concurrency or cancellation | REQ-0797 | `tests/crates/vlie-tests/tests/it/release_notice.rs::release_notice_check_finishes_while_proxy_is_unanswered` |
//! | Terminal opt-outs suppress requests and the cached release is announced once | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-tests/tests/it/release_notice.rs::release_notice_terminal_emits_cached_version_once` |
//! | On Windows a background release worker does not hold a piped stdout | concurrency or cancellation | REQ-0797 | `tests/crates/vlie-tests/tests/it/windows_engine.rs::release_notice_does_not_inherit_stdout` |
//! | An addressed opted-out LSP session stays in the daemon | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-tests/tests/it/daemon/trace.rs::release_notice_opted_out_addressed_lsp_stays_in_process` |
//! | Terminal and standalone or daemon-backed LSP sessions share the notice state | concurrency or cancellation | REQ-0797 | `tests/crates/vlie-tests/tests/it/release_notice.rs::release_notice_language_server_shares_the_terminal_state` |
//! | `--quiet` and `--verbose` conflict across subcommands | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::quiet_and_verbose_conflict_across_subcommand_boundaries` |
//! | Sync settings flags validate values, accept `--build`, and conflict with `--if-stale` | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::sync_settings_flags_reject_invalid_values_and_if_stale_conflicts` |
//! | `--stdin` check at a terminal is refused as a usage error | configuration, project-model or command-line parsing | REQ-0735 | `tests/crates/vlie-tests/tests/it/cli_public.rs::a_stdin_check_at_a_terminal_is_a_usage_error` |
//! | Proposed-text stdin overlay is refused at a terminal or when named twice | configuration, project-model or command-line parsing | REQ-0735 | `tests/crates/vlie-tests/tests/it/cli_public.rs::overlay_stdin_terminal_and_duplicate_input_are_usage_errors` |
//! | `daemon logs -f` follows logs while `-f` selects `--format` elsewhere | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::the_log_takes_f_for_follow` |
//! | Every visible subcommand and option carries help text | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::every_visible_subcommand_and_option_has_help_text` |
//! | Every shared long option has one value shape across commands apart from documented exceptions | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::every_long_option_has_consistent_shape_across_commands` |
//! | Help and usage output are width-independent and top-level help fits within 1,200 characters and 80 columns | configuration, project-model or command-line parsing | REQ-0721 | `tests/crates/vlie-tests/tests/it/cli_public.rs::help_and_usage_do_not_depend_on_terminal_width` |
//! | Global conflicts and per-command format limits are enforced by validation | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::validate_enforces_global_conflicts_and_command_format_limits` |
//! | `--base` is accepted on script commands and rejected on navigation and rename commands | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::base_flag_is_rejected_on_navigation_and_rename_but_accepted_on_scripts` |
//! | CLI value parsers reject malformed build systems, overlays, and key-value pairs | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::value_parsers_reject_malformed_inputs` |
//! | CLI value parsers never panic on arbitrary strings and preserve syntax invariants | generated-input property | REQ-0731 | `tests/crates/vlie-tests/tests/it/cli_public.rs::value_parsers_never_panic_and_enforce_syntax_invariants` |
//! | Usage errors render each clap error kind from structured context | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/usage_public.rs::every_kind_vlie_can_hit_renders_whole` |
//! | Argument conflicts render with their prior argument context | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/usage_public.rs::a_conflict_renders_from_its_context` |
//! | Vlie's own validation checks attach the invoked subcommand's usage line | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/usage_public.rs::vlie_own_check_gets_the_invoked_commands_usage` |
//! | Usage errors stop subcommand lookup at `--` and format missing required arguments | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/usage_public.rs::invoked_path_stops_at_double_dash_and_missing_required_renders` |
//! | Usage errors render value-count, missing-equals, invalid UTF-8, suggestions, and fallback kinds | an error path that no source file can reach | REQ-0731 | `tests/crates/vlie-tests/tests/it/usage_public.rs::value_count_no_equals_invalid_utf8_suggestions_and_fallback_render` |
//! | Usage error construction and rendering never panic on arbitrary arguments and messages | generated-input property | REQ-0731 | `tests/crates/vlie-tests/tests/it/usage_public.rs::usage_error_never_panics_and_keeps_usage_prefix` |
//! | Invalid command arguments produce exit 2 with exactly two usage lines and no stdout | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/exit_codes.rs::a_usage_error_exits_2_in_every_command` |
//! | Help and version parsing report success on the output boundary | configuration, project-model or command-line parsing | REQ-0729 | `tests/crates/vlie-tests/tests/it/exit_codes.rs::parser_help_and_version_use_stdout_without_usage_error` |
//! | Help and usage errors can be captured from a one-MiB caller stack | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/exit_codes.rs::parser_output_boundary_runs_on_a_one_mib_caller_stack` |
//! | Successful command parsing has no output | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlie-tests/tests/it/exit_codes.rs::valid_invocation_produces_no_parse_output` |
//! | Engine flag errors, invalid project paths, panics, and version commands preserve their exit and stream contracts | configuration, project-model or command-line parsing | REQ-0729, REQ-0731 | `tests/commands/exit_codes/` |
//! | Automatic color enables ANSI output only when stdout is a terminal | configuration, project-model or command-line parsing | REQ-0736 | `tests/crates/vlie-tests/tests/it/terminal_public.rs::auto_colors_only_on_a_terminal` |
//! | Non-empty `NO_COLOR` disables automatic color on a terminal | configuration, project-model or command-line parsing | REQ-0736 | `tests/crates/vlie-tests/tests/it/terminal_public.rs::no_color_disables_auto` |
//! | Empty `NO_COLOR` counts as unset | configuration, project-model or command-line parsing | REQ-0736 | `tests/crates/vlie-tests/tests/it/terminal_public.rs::empty_no_color_counts_as_unset` |
//! | Explicit `--color always` and `--color never` override terminal state and `NO_COLOR` | configuration, project-model or command-line parsing | REQ-0736 | `tests/crates/vlie-tests/tests/it/terminal_public.rs::explicit_choice_wins` |
//! | `--color` argument scanning reads both spellings, takes the last valid value, and stops at `--` | configuration, project-model or command-line parsing | REQ-0736 | `tests/crates/vlie-tests/tests/it/terminal_public.rs::from_args_reads_both_spellings_and_stops_at_the_separator` |
//! | `--color` argument scanning never panics and ignores every argument after `--` | generated-input property | REQ-0736 | `tests/crates/vlie-tests/tests/it/terminal_public.rs::from_args_never_panics_and_ignores_everything_after_double_dash` |
//! | Verbose log filter raises levels below info without lowering debug or trace | configuration, project-model or command-line parsing | — | `tests/crates/vlie-tests/tests/it/environment_public.rs::verbose_raises_below_info_and_keeps_more_detailed_levels` |
//! | Invalid or non-Unicode log filter directives fall back to default with a notice | an error path that no source file can reach | — | `tests/crates/vlie-tests/tests/it/environment_public.rs::invalid_or_non_unicode_directives_fall_back_with_a_notice` |
//! | Engine handoff arguments round-trip ahead of the command line | pure data structure or algorithm | REQ-0768 | `tests/crates/vlie-tests/tests/it/handoff_public.rs::a_handoff_round_trips_ahead_of_the_command_line` |
//! | Malformed handoff arguments remain on the command line for clap to reject | an error path that no source file can reach | REQ-0768 | `tests/crates/vlie-tests/tests/it/handoff_public.rs::a_malformed_handoff_stays_on_the_command_line` |
//! | Engine handoff preserves non-Unicode daemon log paths | pure data structure or algorithm | REQ-0768 | `tests/crates/vlie-tests/tests/it/handoff_public.rs::daemon_log_handoff_preserves_non_unicode_bytes` |
//! | Engine handoff `to_args` and `take` round-trip arbitrary fields and trailing arguments | generated-input property | REQ-0768 | `tests/crates/vlie-tests/tests/it/handoff_public.rs::handoff_to_args_and_take_round_trip` |
//! | Engine build mismatch and broken installation reports name path and builds | an error path that no source file can reach | REQ-0768 | `tests/crates/vlie-tests/tests/it/handoff_public.rs::mismatch_and_broken_installation_name_path_and_builds` |
//! | Broken engine variants format actionable installation guidance | an error path that no source file can reach | REQ-0768 | `tests/crates/vlie-tests/tests/it/engine_installation.rs::broken_display_formats_every_variant_with_installation_guidance` |
//! | Sibling engine build checks classify missing, unrunnable, empty, mismatched, and matching engines | an error path that no source file can reach | REQ-0768 | `tests/crates/vlie-tests/tests/it/engine_installation.rs::check_build_reports_missing_unrunnable_empty_mismatched_and_matching_engines` |
//! | `VLIE_PATH_MAP` splits semicolon entries and rejects non-Unicode values | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_path_map.rs::parse_env_path_map_splits_entries_and_rejects_non_unicode` |
//! | A call keeps paths and variables that aren't Unicode | pure data structure or algorithm | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_public.rs::a_call_keeps_bytes_that_are_not_unicode` |
//! | Unicode wire strings have one platform-independent encoding | pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-tests/tests/it/daemon_os_text.rs::unicode_travels_as_text_on_every_platform` |
//! | Non-Unicode wire strings round-trip on their native platform and are rejected elsewhere | pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-tests/tests/it/daemon_os_text.rs::what_is_not_unicode_stays_on_its_platform` |
//! | Wire `os_text` encoders round-trip arbitrary Unicode and platform strings | generated-input property | REQ-6222 | `tests/crates/vlie-tests/tests/it/daemon_os_text.rs::os_text_round_trips_unicode_and_platform_strings` |
//! | Daemon log directory follows platform state conventions and ignores relative paths | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_log_paths.rs::the_log_is_in_the_platform_state_directory` |
//! | Daemon status payloads preserve non-Unicode log paths and reconnect counts | pure data structure or algorithm | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_public.rs::a_status_keeps_a_log_path_that_is_not_unicode` |
//! | Build IDs map to safe single-file daemon log names | pure data structure or algorithm | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_log_paths.rs::a_build_id_names_one_file` |
//! | Daemon payloads with trailing bytes are refused | an error path that no source file can reach | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_public.rs::a_payload_with_trailing_bytes_is_refused` |
//! | Request identifiers accept only bounded ASCII tokens | pure data structure or algorithm | REQ-0775 | `tests/crates/vlie-tests/tests/it/daemon_public.rs::request_id_validates_ascii_tokens_and_length` |
//! | Token lookup prefers `--token-file`, then `VLIE_DAEMON_TOKEN_FILE`, then `VLIE_DAEMON_TOKEN` | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/environment_public.rs::token_precedence_prefers_flag_then_token_file_var_then_token_var` |
//! | Daemon wire methods, log generations, and input credit round-trip | pure data structure or algorithm | REQ-0762 | `tests/crates/vlie-tests/tests/it/daemon_public.rs::method_names_and_log_generations_round_trip` |
//! | One process at a time holds the startup lock | concurrency or cancellation | REQ-0761 | `tests/crates/vlie-tests/tests/it/daemon_public.rs::the_startup_lock_admits_one_holder` |
//! | Only commands that read stdin take client input | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_forwarding.rs::only_a_command_that_reads_input_takes_it` |
//! | Commands without analysis start no daemon | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_forwarding.rs::a_command_without_analysis_starts_no_daemon` |
//! | A call sent to a daemon address carries no client environment or engine path | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-tests/tests/it/client_forwarding.rs::a_call_to_an_address_carries_no_environment` |
//! | Remote daemon connection failures report token and address guidance | an error path that no source file can reach | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_forwarding.rs::remote_connect_errors_surface_token_and_address_guidance` |
//! | Daemon connection reports unavailability when another client holds the startup lock | concurrency or cancellation | REQ-0761 | `tests/crates/vlie-tests/tests/it/client_connect.rs::connect_reports_when_another_client_holds_the_startup_lock` |
//! | A completed daemon answer counts even when the connection closes behind it | concurrency or cancellation | REQ-0722 | `tests/crates/vlie-tests/tests/it/client_relay.rs::an_answer_counts_when_the_connection_closed_behind_it` |
//! | A closed daemon connection is treated as unstarted only before progress arrives | concurrency or cancellation | REQ-0761 | `tests/crates/vlie-tests/tests/it/client_relay.rs::a_closed_connection_is_unstarted_only_before_progress` |
//! | Relay end classification handles started loss, pre-start interrupt, refusals, and broken pipes | an error path that no source file can reach | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_relay.rs::unstarted_outcome_and_lost_output_classify_every_branch` |
//! | Mirrored LSP edits use the negotiated position encoding and latest document version | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::edits_use_negotiated_code_units_and_latest_version` |
//! | Only outstanding LSP requests are rejected with `-32801` after daemon loss | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::only_outstanding_requests_are_rejected_after_loss` |
//! | LSP bridge replay keeps workspace folder order, latest configuration, and open documents | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::replay_keeps_folder_order_latest_configuration_and_open_documents` |
//! | Workspace folder replay preserves order and performs one membership lookup per initial folder | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::replay_folder_removals_use_one_lookup_per_initial_folder` |
//! | Daemon replay preserves the last accepted document version and text | incremental recomputation | REQ-0761 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::replay_ignores_stale_changes_and_accepts_reopened_documents` |
//! | LSP bridge frames survive arbitrary transport chunk boundaries | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::frames_survive_arbitrary_chunk_boundaries` |
//! | LSP bridge framing rejects oversized headers and declared bodies and handles split maximum-sized headers | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::malformed_frames_are_rejected` |
//! | LSP trace level, null-range full edits, and refresh capabilities are mirrored | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::trace_null_range_and_refresh_capabilities_are_mirrored` |
//! | Deeply nested LSP payloads forward intact while rewriting only the top-level ID | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::nested_payload_is_forwarded_and_only_the_id_is_rewritten` |
//! | LSP bridge frame parser never panics on arbitrary bytes and reconstructs frames across any split | generated-input property | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::frames_never_panic_on_arbitrary_bytes_and_reconstruct_across_any_split` |
//! | LSP bridge `apply_changes` matches plain string edits in UTF-8, UTF-16, and UTF-32 encodings | generated-input property | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::apply_changes_matches_plain_string_edit_in_every_encoding` |
//! | Three failed LSP reconnect attempts end the bridge | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::three_failed_reconnects_end_the_bridge` |
//! | Failed LSP reconnect attempts age out of the rolling one-minute window | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::failed_reconnects_age_out_of_the_rolling_minute` |
//! | Lost LSP connections retire server registrations and active progress tokens | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::a_lost_connection_retires_its_registrations_and_progress` |
//! | Three short-lived replacement LSP connections count toward the reconnect limit even after replay | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::three_short_lived_replacements_count_even_after_replay` |
//! | LSP bridge isolates server request IDs, caches configuration across reconnects, and drops late replies | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::server_request_ids_configuration_and_late_responses` |
//! | In-flight editor requests receive one `-32801` rejection when the daemon drops | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::in_flight_request_is_answered_to_the_editor_on_loss` |
//! | Queued daemon outcomes survive a closed daemon input stream during LSP shutdown | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::queued_outcome_survives_closed_daemon_input` |
//! | Daemon loss after request transmission rejects the pending request deterministically | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::daemon_loss_rejects_a_transmitted_request` |
//! | A change past the range of an LSP `uinteger` is not mirrored | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::a_change_past_the_range_of_a_uinteger_is_not_mirrored` |
//! | An invalid message of the editor is answered and not passed on | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::an_invalid_message_of_the_editor_is_answered_and_not_passed_on` |
//! | An invalid message of the server ends the request it answers | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::an_invalid_message_of_the_server_ends_the_request_it_answers` |
//! | Each of two requests with one ID is answered after daemon loss | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::a_repeated_request_id_leaves_the_other_request_pending` |
//! | Output waits in order for an editor that does not read | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::output_waits_for_an_editor_that_does_not_read` |
//! | A message that cannot be decoded leaves the replay state unchanged | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::an_undecodable_message_is_not_mirrored` |
//! | A configuration response that cannot be decoded is not kept for a replacement | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::an_undecodable_configuration_is_not_kept` |
//! | A replacement gets the `initialize` request that was accepted, not a refused one | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::a_refused_initialize_request_is_not_replayed` |
//! | A long server message past the output limit does not hold back a cancellation | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::a_long_message_past_the_output_limit_lets_a_cancellation_pass` |
//! | Unread answers of the bridge hold back the editor that causes them | concurrency or cancellation | REQ-9812 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::unread_answers_of_the_bridge_hold_the_editor_back` |
//! | An invalid answer to the replay loses the replacement and does not reach the editor | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::an_invalid_answer_to_the_replay_loses_the_replacement` |
//! | Input that ends during a replay is not reported as broken | concurrency or cancellation | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::input_that_ends_during_a_replay_is_not_reported_as_broken` |
//! | A server that ends inside a message is lost unless the editor asked it to end | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::a_server_that_ends_inside_a_message_is_lost` |
//! | A nonzero log tail skips inaccessible history once every requested line is known | a port contract or isolated crate boundary | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::a_small_nonzero_tail_does_not_read_an_inaccessible_older_generation` |
//! | Log generations are one byte stream, including partial lines across rotation | a pure data structure or algorithm | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::a_log_tail_across_generations_treats_their_bytes_as_one_stream` |
//! | The native tail retains the newest generation's position and follows appended records | a port contract or isolated crate boundary | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::native_tail_keeps_the_newest_file_position_without_opening_unneeded_history` |
//! | Server cancellation IDs remap through many outstanding requests and retire after a response or replacement | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::cancellation_ids_remap_among_many_outstanding_requests_and_retire_on_response` |
//! | A repeated original server ID still has a cancellable external request after one response | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::a_repeated_server_id_keeps_its_other_external_request_cancellable` |
//! | An empty edit list cannot establish an earlier source buffer | a pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::no_reported_replacement_cannot_supply_a_prior_buffer` |
//! | Long replacement chains reverse in event order or refuse the entire ambiguous buffer | a pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::many_dependent_replacements_reverse_in_order_or_refuse_the_whole_buffer` |
//! | Log tail slicing preserves trailing newline boundaries | pure data structure or algorithm | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::the_last_lines_keep_their_ends` |
//! | Daemon log reader follows every retained generation across multiple rotations | concurrency or cancellation | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::a_reader_follows_every_retained_generation` |
//! | Daemon log reader follows rotated generations without repeating records | concurrency or cancellation | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::a_reader_beside_a_rotating_writer_repeats_nothing` |
//! | Zero initial log lines seek to the newest generation without reading history and follow records through rotation | pure data structure or algorithm | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::zero_initial_lines_skip_history_and_follow_new_records` |
//! | Session table formatting truncates non-ASCII repo group labels on UTF-8 boundaries | an error path that no source file can reach | — | `tests/crates/vlie-tests/tests/it/client_management.rs::write_sessions_handles_non_ascii_repo_group_without_panicking` |
//! | Explicit daemon administration refuses remote addresses with exit code 2 | an error path that no source file can reach | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_management.rs::remote_daemon_administration_is_refused` |
//! | Administration `ask` and `record_trace` report missing or premature daemon replies | an error path that no source file can reach | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_management.rs::ask_and_record_trace_report_missing_daemon_replies` |
//! | Administration reply rendering rejects unexpected buffer replies and surfaces daemon errors | an error path that no source file can reach | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_management.rs::render_reports_unexpected_buffer_and_error_replies` |
//! | Agent hook path extraction keeps only deduplicated Java and Kotlin source files | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::extracts_only_source_paths` |
//! | Agent hook accepts patch and native edit events while ignoring read-only tools | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::accepts_patch_and_native_event_paths_but_ignores_reads` |
//! | Agent hook formats post-edit responses for each supported coding agent | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::adapter_events_and_responses` |
//! | Agent hook reverses unambiguous prior edits and rejects ambiguous replacements | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::prior_text_reverses_edits_and_rejects_ambiguous_replacements` |
//! | On Windows a build tool that starts during an interrupt ends with its call | concurrency or cancellation | REQ-0768 | `tests/crates/vlie-tests/tests/it/daemon/ends.rs::a_tool_that_starts_during_an_interrupt_ends_too` |
//! | `vlie daemon status` reports outdated agent installs | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-tests/tests/it/agent_daemon.rs::daemon_status_prints_drift_notice_for_skills_mcp_project_unreadable_and_running_daemon` |
//! | Agent status checks each entry's addressed daemon handshake and error paths | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-tests/tests/it/agent_daemon_status.rs::status_checks_each_entries_own_addressed_daemon_and_error_paths` |
//! | The hook deadline includes waiting for input | concurrency or cancellation | REQ-6225 | `tests/crates/vlie-tests/tests/it/daemon.rs::agent_hook_deadline_includes_waiting_for_input` |
//! | Hook checks skip unavailable models and untrusted workspaces, keep only new dependent errors, and bound the output | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-tests/tests/it/daemon.rs::agent_hook_checks_edited_sources_and_new_dependent_errors` |
//! | `vlie refactor` accepts `<kind> <range>`, `--list <range>`, `--apply`, and `--option key=value` while rejecting conflicting or incomplete arguments | configuration, project-model or command-line parsing | REQ-6221 | `tests/crates/vlie-tests/tests/it/cli_public.rs::refactor_parses_kind_range_list_and_options` |
//! | Configured log level, VLIE_LOG and RUST_LOG have deterministic precedence | configuration, project-model or command-line parsing | REQ-8874 | `tests/crates/vlie-tests/tests/it/environment_public.rs::log_filter_respects_config_then_vlie_log_then_rust_log` |
//! | Release worker launch is skipped for non-terminal output, opt-outs, and unavailable executable | an error path that no source file can reach | REQ-0797 | `tests/crates/vlie-tests/tests/it/environment_public.rs::release_worker_skips_disabled_output_and_unavailable_executable` |
//! | Release worker receives the exact root and configuration and ignores spawn failure | an error path that no source file can reach | REQ-0797 | `tests/crates/vlie-tests/tests/it/environment_public.rs::release_worker_passes_root_and_config_and_tolerates_failed_spawn` |
//! | Engine inspection checks build identity and treats unsuccessful probes as broken installations | an error path that no source file can reach | REQ-0768 | `tests/crates/vlie-tests/tests/it/engine_installation.rs::build_probe_classifies_report_and_launch_failure` |
//! | Editor protocol inspection validates the matching build, protocol bounds and feature lists | configuration, project-model or command-line parsing | REQ-3681 | `tests/crates/vlie-tests/tests/it/engine_installation.rs::editor_probe_requires_matching_build_protocol_and_all_feature_arrays` |
//! | A malformed initialize payload changes no replay state and cannot panic on trace updates | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::malformed_initialization_does_not_replace_valid_replay_state` |
//! | A malformed edit batch leaves both the previous buffer and version intact | an error path that no source file can reach | REQ-9810 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::malformed_incremental_batch_preserves_text_and_version` |
//! | Refused initialization permits retry, and refresh capabilities require true booleans | pure data structure or algorithm | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_replay.rs::rejected_initialization_allows_retry_and_refresh_requires_boolean_true` |
//! | Agent hook canonicalizes edited paths and deduplicates aliases while excluding escaped or non-source targets | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::physical_path_aliases_collapse_and_escapes_are_excluded` |
//! | Agent hook recognizes patch operation paths regardless of supported tool casing or tool-name field | configuration, project-model or command-line parsing | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::patch_operation_paths_accept_tool_case_and_aliases` |
//! | Agent hook accepts one MiB of valid input and refuses oversize or unreadable events | an error path that no source file can reach | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::bounded_event_reader_accepts_exact_limit_and_rejects_bad_input` |
//! | Agent hook bounds prior source input to eight MiB and reverses only unambiguous replacements in reverse order | pure data structure or algorithm | REQ-6225 | `tests/crates/vlie-tests/tests/it/hook_events.rs::prior_text_bounds_utf8_and_reverses_replacements_in_reverse_order` |
//! | Daemon input credit is nonzero and bounded by the fixed outstanding window for both relay paths | an error path that no source file can reach | — | `tests/crates/vlie-tests/tests/it/daemon_public.rs::input_credit_window_refuses_excess_and_overflow_without_mutation` |
//! | Invalid credit does not open editor input or alter the replacement window | an error path that no source file can reach | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::excessive_input_credit_is_rejected_before_starting_editor_input` |
//! | A zero-line tail seeks only the newest available generation and never reads historical bytes | port contract or isolated crate boundary | — | `tests/crates/vlie-tests/tests/it/client_log_reader.rs::a_zero_tail_seeks_only_the_newest_existing_generation` |
//! | Native logging adapters honor the process environment and an explicit daemon level | configuration, project-model or command-line parsing | REQ-8874 | `tests/crates/vlie-tests/tests/it/environment_public.rs::native_log_filters_observe_process_environment_and_configured_level` |
//! | Native explicit token files preserve the missing or invalid file error | error path | REQ-0762 | `tests/crates/vlie-tests/tests/it/environment_public.rs::native_token_file_is_read_and_errors_are_preserved` |
//! | The binary dispatch policy validates directory mappings and prefers explicit flags | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_forwarding.rs::dispatch_path_mappings_require_a_forwarded_command_and_prefer_flags` |
//! | An explicit remote address and daemon opt-out win over configured defaults | configuration, project-model or command-line parsing | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_forwarding.rs::explicit_daemon_address_and_opt_out_override_dispatch` |
//! | A running daemon is reused without launching a sibling engine | port contract or isolated crate boundary | REQ-0761 | `tests/crates/vlie-tests/tests/it/client_connect.rs::connect_reuses_a_running_daemon_without_launching_an_engine` |
//! | An absent daemon and missing engine are reported as unavailable | error path | REQ-0761 | `tests/crates/vlie-tests/tests/it/client_connect.rs::a_missing_daemon_and_engine_report_unavailability` |
//! | Administration sends the requested control and refuses malformed response payloads | port contract or isolated crate boundary | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_management.rs::administration_sends_the_requested_control_and_validates_replies` |
//! | A daemon trace can complete immediately or acknowledge cancellation after progress | concurrency or cancellation | REQ-0762 | `tests/crates/vlie-tests/tests/it/client_management.rs::a_trace_can_finish_before_progress_or_after_cancellation` |
//! | Editor lifetime signals cover death, input EOF during recovery, elapsed live EOF and normal exit | concurrency or cancellation | REQ-9959 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::editor_lifetime_ends_on_death_recovery_eof_or_elapsed_deadline` |
//! | The local editor relay reports the daemon outcome and an unstarted request | port contract or isolated crate boundary | REQ-0767 | `tests/crates/vlie-tests/tests/it/editor_bridge.rs::local_editor_relay_preserves_outcome_and_unstarted_reason` |
//! | Build revision fallback resolves detached and linked worktree refs and honors discovery ceilings | pure data structure or algorithm | REQ-0768 | `tests/crates/vlie-tests/tests/it/build_id.rs::revision_fallback_handles_detached_and_linked_worktree_refs_and_ceilings` |
//! | Build revision overrides and Cargo profile discovery handle missing or empty inputs | pure data structure or algorithm | REQ-0768 | `tests/crates/vlie-tests/tests/it/build_id.rs::revision_override_and_cargo_profile_handle_absent_and_invalid_values` |
//!
//! The companion exercises command dispatch and process-independent build
//! identity selection. The remaining executable entrypoint work binds operating
//! system streams and environment variables, installs global logging, and exits
//! or transfers the process. Command golds and the platform process tests cover
//! those contracts. Native signal delivery, Windows console ownership, process
//! handles, daemon launch and Git build-script rerun behavior need their real
//! platform adapters. The companion retains those process tests. The Git fallback
//! tests need only temporary repository metadata; the native build tests invoke
//! Cargo on a scratch package. OS failures such as loss of the current working
//! directory and failure to open the current executable cannot safely be induced
//! within the shared unit-test process. Diagnostic formatting and returned
//! failures have direct tests. Frame size limits belong to `vlie-ipc` and its
//! companion. Replay folder membership uses a hash set over the retained prefix;
//! the counted membership adapter verifies one lookup per initial folder.

pub mod build_identity;
pub mod cli;
pub mod client;
pub mod daemon;
pub mod editor_bridge;
pub mod editor_replay;
pub mod engine;
pub mod handoff;
pub mod hook;
pub mod logging;
/// Background release worker launch.
pub mod release_notice;
pub mod terminal;
pub mod usage;

/// The identity of this build: the package version, the commit, the Cargo
/// profile and the store format version. `vlie` runs an engine only when the
/// two agree (`REQ-0768`).
pub const BUILD_ID: &str = env!("VLIE_BUILD_ID");

/// The source revision captured when this library was built, even if the
/// checkout has moved or the build artifacts are run elsewhere.
pub const BUILD_COMMIT: &str = env!("VLIE_BUILD_COMMIT");

/// Returns the version string of the `vlie` and `vlied` binaries.
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
