// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the `vlie` client and the `vlied` engine share: the command line, the
//! color decision, usage errors, the build identity, the handoff between the
//! two (`SPC-0750`) and the calls a daemon takes (`SPC-0755`). It depends on
//! no engine crate, so the client stays thin (`REQ-6222`).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Strict and ordinary checks preserve clean and diagnostic exit codes | configuration, project-model or command-line parsing | REQ-8408 | `tests/it/check_cli.rs::strict_check_clean_project_and_stdin` |
//! | Structured output, protocol commands and offline sync exclude release checks | configuration, project-model or command-line parsing | REQ-0797 | `cli::tests::release_notice_skips_machine_output_and_offline_commands` |
//! | A release lookup that gets no response does not delay a completed check | concurrency or cancellation | REQ-0797 | `tests/it/release_notice.rs::release_notice_check_finishes_while_proxy_is_unanswered` |
//! | Terminal opt-outs suppress requests and the cached release is announced once | configuration, project-model or command-line parsing | REQ-0797 | `tests/it/release_notice.rs::release_notice_terminal_emits_cached_version_once` |
//! | On Windows a background release worker does not hold a piped stdout | concurrency or cancellation | REQ-0797 | `tests/it/windows_engine.rs::release_notice_does_not_inherit_stdout` |
//! | An addressed opted-out LSP session stays in the daemon | configuration, project-model or command-line parsing | REQ-0797 | `tests/it/daemon/trace.rs::release_notice_opted_out_addressed_lsp_stays_in_process` |
//! | Terminal and standalone or daemon-backed LSP sessions share the notice state | concurrency or cancellation | REQ-0797 | `tests/it/release_notice.rs::release_notice_language_server_shares_the_terminal_state` |
//! | `--quiet` and `--verbose` conflict across subcommands | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::quiet_and_verbose_conflict_across_subcommand_boundaries` |
//! | Sync settings flags validate values, accept `--build`, and conflict with `--if-stale` | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::sync_settings_flags_reject_invalid_values_and_if_stale_conflicts` |
//! | `--stdin` check at a terminal is refused as a usage error | configuration, project-model or command-line parsing | REQ-0735 | `cli::tests::a_stdin_check_at_a_terminal_is_a_usage_error` |
//! | Proposed-text stdin overlay is refused at a terminal or when named twice | configuration, project-model or command-line parsing | REQ-0735 | `cli::tests::overlay_stdin_terminal_and_duplicate_input_are_usage_errors` |
//! | `daemon logs -f` follows logs while `-f` selects `--format` elsewhere | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::the_log_takes_f_for_follow` |
//! | Every visible subcommand and option carries help text | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::every_visible_subcommand_and_option_has_help_text` |
//! | Every shared long option has one value shape across commands apart from documented exceptions | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::every_long_option_has_consistent_shape_across_commands` |
//! | Help and usage output are width-independent and top-level help fits within 1,200 characters and 80 columns | configuration, project-model or command-line parsing | REQ-0721 | `cli::tests::help_and_usage_do_not_depend_on_terminal_width` |
//! | Global conflicts and per-command format limits are enforced by validation | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::validate_enforces_global_conflicts_and_command_format_limits` |
//! | `--base` is accepted on script commands and rejected on navigation and rename commands | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::base_flag_is_rejected_on_navigation_and_rename_but_accepted_on_scripts` |
//! | CLI value parsers reject malformed build systems, overlays, and key-value pairs | configuration, project-model or command-line parsing | REQ-0731 | `cli::tests::value_parsers_reject_malformed_inputs` |
//! | CLI value parsers never panic on arbitrary strings and preserve syntax invariants | generated-input property | REQ-0731 | `cli::tests::value_parsers_never_panic_and_enforce_syntax_invariants` |
//! | Usage errors render each clap error kind from structured context | configuration, project-model or command-line parsing | REQ-0731 | `usage::tests::every_kind_vlie_can_hit_renders_whole` |
//! | Argument conflicts render with their prior argument context | configuration, project-model or command-line parsing | REQ-0731 | `usage::tests::a_conflict_renders_from_its_context` |
//! | Vlie's own validation checks attach the invoked subcommand's usage line | configuration, project-model or command-line parsing | REQ-0731 | `usage::tests::vlie_own_check_gets_the_invoked_commands_usage` |
//! | Usage errors stop subcommand lookup at `--` and format missing required arguments | configuration, project-model or command-line parsing | REQ-0731 | `usage::tests::invoked_path_stops_at_double_dash_and_missing_required_renders` |
//! | Usage errors render value-count, missing-equals, invalid UTF-8, suggestions, and fallback kinds | an error path that no source file can reach | REQ-0731 | `usage::tests::value_count_no_equals_invalid_utf8_suggestions_and_fallback_render` |
//! | Usage error construction and rendering never panic on arbitrary arguments and messages | generated-input property | REQ-0731 | `usage::tests::usage_error_never_panics_and_keeps_usage_prefix` |
//! | Automatic color enables ANSI output only when stdout is a terminal | configuration, project-model or command-line parsing | REQ-0736 | `terminal::tests::auto_colors_only_on_a_terminal` |
//! | Non-empty `NO_COLOR` disables automatic color on a terminal | configuration, project-model or command-line parsing | REQ-0736 | `terminal::tests::no_color_disables_auto` |
//! | Empty `NO_COLOR` counts as unset | configuration, project-model or command-line parsing | REQ-0736 | `terminal::tests::empty_no_color_counts_as_unset` |
//! | Explicit `--color always` and `--color never` override terminal state and `NO_COLOR` | configuration, project-model or command-line parsing | REQ-0736 | `terminal::tests::explicit_choice_wins` |
//! | `--color` argument scanning reads both spellings, takes the last valid value, and stops at `--` | configuration, project-model or command-line parsing | REQ-0736 | `terminal::tests::from_args_reads_both_spellings_and_stops_at_the_separator` |
//! | `--color` argument scanning never panics and ignores every argument after `--` | generated-input property | REQ-0736 | `terminal::tests::from_args_never_panics_and_ignores_everything_after_double_dash` |
//! | Verbose log filter raises levels below info without lowering debug or trace | configuration, project-model or command-line parsing | — | `logging::tests::verbose_raises_below_info_and_keeps_more_detailed_levels` |
//! | Invalid or non-Unicode log filter directives fall back to default with a notice | an error path that no source file can reach | — | `logging::tests::invalid_or_non_unicode_directives_fall_back_with_a_notice` |
//! | Engine handoff arguments round-trip ahead of the command line | pure data structure or algorithm | REQ-0768 | `handoff::tests::a_handoff_round_trips_ahead_of_the_command_line` |
//! | Malformed handoff arguments remain on the command line for clap to reject | an error path that no source file can reach | REQ-0768 | `handoff::tests::a_malformed_handoff_stays_on_the_command_line` |
//! | Engine handoff preserves non-Unicode daemon log paths | pure data structure or algorithm | REQ-0768 | `handoff::tests::daemon_log_handoff_preserves_non_unicode_bytes` |
//! | Engine handoff `to_args` and `take` round-trip arbitrary fields and trailing arguments | generated-input property | REQ-0768 | `handoff::tests::handoff_to_args_and_take_round_trip` |
//! | Engine build mismatch and broken installation reports name path and builds | an error path that no source file can reach | REQ-0768 | `handoff::tests::mismatch_and_broken_installation_name_path_and_builds` |
//! | Broken engine variants format actionable installation guidance | an error path that no source file can reach | REQ-0768 | `engine::tests::broken_display_formats_every_variant_with_installation_guidance` |
//! | Sibling engine build checks classify missing, unrunnable, empty, mismatched, and matching engines | an error path that no source file can reach | REQ-0768 | `engine::tests::check_build_reports_missing_unrunnable_empty_mismatched_and_matching_engines` |
//! | `VLIE_PATH_MAP` splits semicolon entries and rejects non-Unicode values | configuration, project-model or command-line parsing | REQ-0762 | `main::tests::parse_env_path_map_splits_entries_and_rejects_non_unicode` |
//! | A call keeps paths and variables that aren't Unicode | pure data structure or algorithm | REQ-0762 | `daemon::tests::a_call_keeps_bytes_that_are_not_unicode` |
//! | Unicode wire strings have one platform-independent encoding | pure data structure or algorithm | REQ-6222 | `daemon::os_text::tests::unicode_travels_as_text_on_every_platform` |
//! | Non-Unicode wire strings round-trip on their native platform and are rejected elsewhere | pure data structure or algorithm | REQ-6222 | `daemon::os_text::tests::what_is_not_unicode_stays_on_its_platform` |
//! | Wire `os_text` encoders round-trip arbitrary Unicode and platform strings | generated-input property | REQ-6222 | `daemon::os_text::tests::os_text_round_trips_unicode_and_platform_strings` |
//! | Daemon log directory follows platform state conventions and ignores relative paths | configuration, project-model or command-line parsing | REQ-0762 | `daemon::tests::the_log_is_in_the_platform_state_directory` |
//! | Daemon status payloads preserve non-Unicode log paths and reconnect counts | pure data structure or algorithm | REQ-0762 | `daemon::tests::a_status_keeps_a_log_path_that_is_not_unicode` |
//! | Build IDs map to safe single-file daemon log names | pure data structure or algorithm | REQ-0762 | `daemon::tests::a_build_id_names_one_file` |
//! | Daemon payloads with trailing bytes are refused | an error path that no source file can reach | REQ-0762 | `daemon::tests::a_payload_with_trailing_bytes_is_refused` |
//! | Request identifiers accept only bounded ASCII tokens | pure data structure or algorithm | REQ-0775 | `daemon::tests::request_id_validates_ascii_tokens_and_length` |
//! | Token lookup prefers `--token-file`, then `VLIE_DAEMON_TOKEN_FILE`, then `VLIE_DAEMON_TOKEN` | configuration, project-model or command-line parsing | REQ-0762 | `daemon::tests::token_precedence_prefers_flag_then_token_file_var_then_token_var` |
//! | Daemon wire methods, log generations, and input credit round-trip | pure data structure or algorithm | REQ-0762 | `daemon::tests::method_names_and_log_generations_round_trip` |
//! | One process at a time holds the startup lock | concurrency or cancellation | REQ-0761 | `daemon::tests::the_startup_lock_admits_one_holder` |
//! | Only commands that read stdin take client input | configuration, project-model or command-line parsing | REQ-0762 | `client::tests::only_a_command_that_reads_input_takes_it` |
//! | Commands without analysis start no daemon | configuration, project-model or command-line parsing | REQ-0762 | `client::tests::a_command_without_analysis_starts_no_daemon` |
//! | A call sent to a daemon address carries no client environment or engine path | configuration, project-model or command-line parsing | REQ-6222 | `client::tests::a_call_to_an_address_carries_no_environment` |
//! | Remote daemon connection failures report token and address guidance | an error path that no source file can reach | REQ-0762 | `client::tests::remote_connect_errors_surface_token_and_address_guidance` |
//! | Daemon connection reports unavailability when another client holds the startup lock | concurrency or cancellation | REQ-0761 | `client::connect::tests::connect_reports_when_another_client_holds_the_startup_lock` |
//! | A completed daemon answer counts even when the connection closes behind it | concurrency or cancellation | REQ-0722 | `client::relay::tests::an_answer_counts_when_the_connection_closed_behind_it` |
//! | A closed daemon connection is treated as unstarted only before progress arrives | concurrency or cancellation | REQ-0761 | `client::relay::tests::a_closed_connection_is_unstarted_only_before_progress` |
//! | Relay end classification handles started loss, pre-start interrupt, refusals, and broken pipes | an error path that no source file can reach | REQ-0762 | `client::relay::tests::unstarted_outcome_and_lost_output_classify_every_branch` |
//! | Mirrored LSP edits use the negotiated position encoding and latest document version | pure data structure or algorithm | REQ-0767 | `client::relay::mirror::tests::edits_use_negotiated_code_units_and_latest_version` |
//! | Only outstanding LSP requests are rejected with `-32801` after daemon loss | concurrency or cancellation | REQ-0767 | `client::relay::mirror::tests::only_outstanding_requests_are_rejected_after_loss` |
//! | LSP bridge replay keeps workspace folder order, latest configuration, and open documents | concurrency or cancellation | REQ-0767 | `client::relay::mirror::tests::replay_keeps_folder_order_latest_configuration_and_open_documents` |
//! | Workspace folder replay preserves order and indexes removed and added folder membership | pure data structure or algorithm | REQ-0767 | `client::relay::mirror::tests::replay_folder_removals_use_one_lookup_per_initial_folder` |
//! | Daemon replay preserves the last accepted document version and text | incremental recomputation | REQ-0761 | `client::relay::mirror::tests::replay_ignores_stale_changes_and_accepts_reopened_documents` |
//! | LSP bridge frames survive arbitrary transport chunk boundaries | pure data structure or algorithm | REQ-0767 | `client::relay::mirror::tests::frames_survive_arbitrary_chunk_boundaries` |
//! | LSP bridge framing rejects oversized headers and declared bodies and handles split maximum-sized headers | pure data structure or algorithm | REQ-0767 | `client::relay::mirror::tests::malformed_frames_are_rejected` |
//! | LSP trace level, null-range full edits, and refresh capabilities are mirrored | pure data structure or algorithm | REQ-0767 | `client::relay::mirror::tests::trace_null_range_and_refresh_capabilities_are_mirrored` |
//! | Deeply nested LSP payloads forward intact while rewriting only the top-level ID | pure data structure or algorithm | REQ-0767 | `client::relay::mirror::tests::nested_payload_is_forwarded_and_only_the_id_is_rewritten` |
//! | LSP bridge frame parser never panics on arbitrary bytes and reconstructs frames across any split | generated-input property | REQ-0767 | `client::relay::mirror::tests::frames_never_panic_on_arbitrary_bytes_and_reconstruct_across_any_split` |
//! | LSP bridge `apply_changes` matches plain string edits in UTF-8, UTF-16, and UTF-32 encodings | generated-input property | REQ-0767 | `client::relay::mirror::tests::apply_changes_matches_plain_string_edit_in_every_encoding` |
//! | Three failed LSP reconnect attempts end the bridge | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::three_failed_reconnects_end_the_bridge` |
//! | Failed LSP reconnect attempts age out of the rolling one-minute window | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::failed_reconnects_age_out_of_the_rolling_minute` |
//! | Lost LSP connections retire server registrations and active progress tokens | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::a_lost_connection_retires_its_registrations_and_progress` |
//! | Three short-lived replacement LSP connections count toward the reconnect limit even after replay | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::three_short_lived_replacements_count_even_after_replay` |
//! | LSP bridge isolates server request IDs, caches configuration across reconnects, and drops late replies | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::server_request_ids_configuration_and_late_responses` |
//! | In-flight editor requests receive one `-32801` rejection when the daemon drops | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::in_flight_request_is_answered_to_the_editor_on_loss` |
//! | Queued daemon outcomes survive a closed daemon input stream during LSP shutdown | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::queued_outcome_survives_closed_daemon_input` |
//! | Daemon loss after request transmission rejects the pending request deterministically | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::daemon_loss_rejects_a_transmitted_request` |
//! | A change past the range of an LSP `uinteger` is not mirrored | an error path that no source file can reach | REQ-9810 | `client::relay::mirror::tests::a_change_past_the_range_of_a_uinteger_is_not_mirrored` |
//! | An invalid message of the editor is answered and not passed on | an error path that no source file can reach | REQ-9810 | `client::relay::lsp::tests::an_invalid_message_of_the_editor_is_answered_and_not_passed_on` |
//! | An invalid message of the server ends the request it answers | an error path that no source file can reach | REQ-9810 | `client::relay::lsp::tests::an_invalid_message_of_the_server_ends_the_request_it_answers` |
//! | Each of two requests with one ID is answered after daemon loss | concurrency or cancellation | REQ-9812 | `client::relay::lsp::tests::a_repeated_request_id_leaves_the_other_request_pending` |
//! | Output waits in order for an editor that does not read | concurrency or cancellation | REQ-9812 | `client::relay::lsp::tests::output_waits_for_an_editor_that_does_not_read` |
//! | A message that cannot be decoded leaves the replay state unchanged | an error path that no source file can reach | REQ-0767 | `client::relay::lsp::tests::an_undecodable_message_is_not_mirrored` |
//! | A configuration response that cannot be decoded is not kept for a replacement | an error path that no source file can reach | REQ-0767 | `client::relay::lsp::tests::an_undecodable_configuration_is_not_kept` |
//! | A replacement gets the `initialize` request that was accepted, not a refused one | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::a_refused_initialize_request_is_not_replayed` |
//! | A long server message past the output limit does not hold back a cancellation | concurrency or cancellation | REQ-9812 | `client::relay::lsp::tests::a_long_message_past_the_output_limit_lets_a_cancellation_pass` |
//! | Unread answers of the bridge hold back the editor that causes them | concurrency or cancellation | REQ-9812 | `client::relay::lsp::tests::unread_answers_of_the_bridge_hold_the_editor_back` |
//! | An invalid answer to the replay loses the replacement and does not reach the editor | an error path that no source file can reach | REQ-0767 | `client::relay::lsp::tests::an_invalid_answer_to_the_replay_loses_the_replacement` |
//! | Input that ends during a replay is not reported as broken | concurrency or cancellation | REQ-0767 | `client::relay::lsp::tests::input_that_ends_during_a_replay_is_not_reported_as_broken` |
//! | A server that ends inside a message is lost unless the editor asked it to end | an error path that no source file can reach | REQ-9810 | `client::relay::lsp::tests::a_server_that_ends_inside_a_message_is_lost` |
//! | Log tail slicing preserves trailing newline boundaries | pure data structure or algorithm | — | `client::management::logs::tests::the_last_lines_keep_their_ends` |
//! | Daemon log reader follows every retained generation across multiple rotations | concurrency or cancellation | — | `client::management::logs::tests::a_reader_follows_every_retained_generation` |
//! | Daemon log reader follows rotated generations without repeating records | concurrency or cancellation | — | `client::management::logs::tests::a_reader_beside_a_rotating_writer_repeats_nothing` |
//! | Zero initial log lines seek to the newest generation without reading history and follow records through rotation | pure data structure or algorithm | — | `client::management::logs::tests::zero_initial_lines_skip_history_and_follow_new_records` |
//! | Session table formatting truncates non-ASCII repo group labels on UTF-8 boundaries | an error path that no source file can reach | — | `client::management::tests::write_sessions_handles_non_ascii_repo_group_without_panicking` |
//! | Explicit daemon administration refuses remote addresses with exit code 2 | an error path that no source file can reach | REQ-0762 | `client::management::tests::remote_daemon_administration_is_refused` |
//! | Administration `ask` and `record_trace` report missing or premature daemon replies | an error path that no source file can reach | REQ-0762 | `client::management::tests::ask_and_record_trace_report_missing_daemon_replies` |
//! | Administration reply rendering rejects unexpected buffer replies and surfaces daemon errors | an error path that no source file can reach | REQ-0762 | `client::management::tests::render_reports_unexpected_buffer_and_error_replies` |
//! | Agent hook path extraction keeps only deduplicated Java and Kotlin source files | pure data structure or algorithm | REQ-6225 | `hook::tests::extracts_only_source_paths` |
//! | Agent hook accepts patch and native edit events while ignoring read-only tools | pure data structure or algorithm | REQ-6225 | `hook::tests::accepts_patch_and_native_event_paths_but_ignores_reads` |
//! | Agent hook formats post-edit responses for each supported coding agent | pure data structure or algorithm | REQ-6225 | `hook::tests::adapter_events_and_responses` |
//! | Agent hook reverses unambiguous prior edits and rejects ambiguous replacements | pure data structure or algorithm | REQ-6225 | `hook::tests::prior_text_reverses_edits_and_rejects_ambiguous_replacements` |
//! | On Windows a build tool that starts during an interrupt ends with its call | concurrency or cancellation | REQ-0768 | `tests/it/daemon/ends.rs::a_tool_that_starts_during_an_interrupt_ends_too` |
//! | Format-preserving patching keeps comments and unrelated entries across JSON, JSONC, TOML, and YAML, is idempotent, and round-trips on remove | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_patch.rs::golden_patch_upsert_idempotency_and_remove_roundtrip_for_every_format` |
//! | All 15 coding-agent adapters pass golden patch, idempotency, and unpatch round-trips | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_agents.rs::golden_patch_idempotency_and_unpatch_roundtrip_for_all_15_agents` |
//! | All 15 coding-agent adapters detect over fake `HOME` and `PATH` probes, aliases, and Windows executable suffixes | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_agents.rs::detection_over_fake_home_and_path` |
//! | All 15 coding-agent adapters resolve OS and scope MCP and skills paths, deduplicating shared `.agents/skills` | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_setup_agents.rs::os_and_scope_full_matrix_path_resolution_and_shared_skills_dir` |
//! | An interrupted atomic write, competing `.bak`, or concurrent modification leaves the original file intact and never clobbers `.bak` | an error path that no source file can reach | REQ-6225 | `agent_setup::patch::tests::interrupted_write_competing_backup_and_concurrent_conflict_keep_original_intact` |
//! | Compact JSONC preserves single-line layout and byte-exact round-trips with trailing commas, block comments, and `/*` strings | pure data structure or algorithm | REQ-6225 | `agent_setup::patch::tests::compact_jsonc_preserves_layout_for_comments_and_slash_star_strings` |
//! | Patch upsert, read, and remove preserve neighbors and round-trip over generated empty, compact, and multiline documents | property over generated input | REQ-6225 | `agent_setup::patch::tests::roundtrip_property_across_all_formats_for_generated_keys_and_values` |
//! | Patch commits enforce the previewed snapshot before rewriting or deleting a file | an error path that no source file can reach | REQ-6225 | `agent_setup::patch::tests::commit_enforces_before_snapshot_and_deletes_when_after_is_none` |
//! | Locked file deletion rejects concurrent replacement before unlink and preserves the new bytes | concurrency or cancellation | REQ-6225 | `agent_setup::patch::tests::delete_existing_file_rejects_concurrent_replacement_and_keeps_new_bytes` |
//! | JSON array patching validates key segments, rejects non-array targets, and round-trips entries | an error path that no source file can reach | REQ-6225 | `agent_setup::patch::tests::edit_json_array_validates_segments_rejects_non_array_and_roundtrips` |
//! | Dangling symlink resolution stops at the symlink depth limit with an I/O error | an error path that no source file can reach | REQ-6225 | `agent_setup::patch::tests::dangling_symlink_cycle_returns_io_error` |
//! | Skill relative-path validation accepts generated safe paths and rejects traversal, metadata names, and Windows reserved names | property over generated input | REQ-6225 | `agent_setup::skills::tests::validate_relative_path_property_accepts_safe_and_rejects_unsafe_paths` |
//! | Skill version comparison obeys SemVer precedence, total order, and build-metadata invariance | property over generated input | REQ-6225 | `agent_setup::skills::tests::compare_versions_property_satisfies_total_order_and_ignores_build_metadata` |
//! | Skill version precedence compares arbitrary-length numeric prerelease identifiers and falls back for malformed versions | configuration, project-model or command-line parsing | REQ-6225 | `agent_setup::skills::tests::compare_versions_handles_prerelease_lengths_types_and_lexical_fallback` |
//! | Concurrent skill file replacement before publish returns a conflict and preserves the competing bytes | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::concurrent_modification_before_persist_returns_conflict_and_keeps_writer_bytes` |
//! | Mid-install skill failures checkpoint the manifest so already-written files stay tracked | an error path that no source file can reach | REQ-6225 | `agent_setup::skills::tests::mid_install_failure_preserves_manifest_tracking_for_already_written_files` |
//! | Forced skill updates replace non-UTF-8 modified tracked files when unchanged since preview | an error path that no source file can reach | REQ-6225 | `agent_setup::skills::tests::apply_update_force_replaces_non_utf8_modified_tracked_file` |
//! | Forced skill updates reject non-UTF-8 edits made between preview and apply | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::apply_update_force_rejects_non_utf8_edit_between_preview_and_apply` |
//! | Forced skill pruning rejects non-UTF-8 edits made between preview and apply | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::reconcile_force_prune_rejects_non_utf8_edit_between_preview_and_apply` |
//! | Forced skill pruning rejects concurrent file replacement during locked deletion | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::reconcile_force_prune_rejects_concurrent_edit_during_deletion` |
//! | Skill uninstall rejects concurrent file replacement during locked deletion | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::uninstall_rejects_concurrent_edit_during_deletion` |
//! | Skill directory locks retain their identity across uninstall and subsequent install | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::uninstall_preserves_stable_lock_identity` |
//! | Shared-owner skill uninstall preserves skills for remaining owners and rejects post-preview conflicts | concurrency or cancellation | REQ-6225 | `agent_setup::skills::tests::preview_and_apply_detect_conflicts_and_manage_shared_owners` |
//! | Agent setup records reverse only unbroken chains of Vlie writes | configuration, project-model or command-line parsing | REQ-6225 | `agent_setup::record::tests::only_an_unbroken_chain_of_writes_is_reversed` |
//! | Agent setup records reject malformed JSON and unsupported schema versions | an error path that no source file can reach | REQ-6225 | `agent_setup::record::tests::parse_rejects_malformed_json_and_unsupported_schema_version` |
//! | Agent setup record removal restores original bytes from `.bak` and falls back to entry removal when unrecoverable | configuration, project-model or command-line parsing | REQ-6225 | `agent_setup::record::tests::removal_restores_from_backup_and_falls_back_when_original_unrecoverable` |
//! | Agent setup records round-trip generated entries through render and parse | property over generated input | REQ-6225 | `agent_setup::record::tests::records_render_and_parse_roundtrip_property` |
//! | Agent adapters report typed errors for unsupported scopes, missing home directories, and missing project roots | an error path that no source file can reach | REQ-6225 | `agent_setup::agents::tests::adapter_errors_for_unsupported_scope_missing_home_and_missing_project_root` |
//! | Malformed setup records fail `detect` and `status` with stderr diagnostics and exit code 2 | an error path that no source file can reach | REQ-6225 | `agent_setup::command::tests::detect_and_status_report_malformed_record_to_stderr_and_exit_two` |
//! | Partial plan errors are reported once while valid steps still apply | an error path that no source file can reach | REQ-6225 | `agent_setup::command::tests::partial_plan_error_is_reported_once_during_apply` |
//! | Agent setup write failures surface the underlying OS error cause on stderr | an error path that no source file can reach | REQ-6225 | `agent_setup::command::tests::write_failure_surfaces_underlying_io_cause_on_stderr` |
//! | Malformed hook files report their path, non-array hook events fail, and existing hook scripts are not overwritten | an error path that no source file can reach | REQ-6225 | `agent_setup::command::tests::malformed_and_non_array_hook_files_report_path_and_occupied_script_fails` |
//! | A `.bak` file created between preview and apply is kept with a warning | concurrency or cancellation | REQ-6225 | `agent_setup::command::tests::backup_created_between_preview_and_apply_emits_warning_and_keeps_backup` |
//! | Entry daemon target parsing resolves flags, environment variables, and disable overrides | configuration, project-model or command-line parsing | REQ-6225 | `agent_setup::command::tests::daemon_target_parses_flags_env_vars_and_disable_overrides` |
//! | Uninstall leaves a pre-existing hook untouched when Vlie did not create it | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_cli.rs::uninstall_keeps_a_hook_that_was_present_before_setup` |
//! | `vlie agent` previews, confirms, applies and reverses changes, and a second `setup` changes nothing | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_cli.rs::setup_twice_changes_nothing_the_second_time` |
//! | `vlie agent setup` and `update` pass daemon settings into each entry's environment block without writing `VLIE_DAEMON_TOKEN`, `status` checks each entry's `vlied` handshake, and `vlie daemon status` reports outdated agent installs | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_daemon.rs::setup_and_update_pass_daemon_env_into_each_shape_and_never_write_token` |
//! | Opt-in post-edit hooks preview, install, report status, and uninstall with the original configuration restored | configuration, project-model or command-line parsing | REQ-6225 | `tests/it/agent_cli.rs::hooks_are_opt_in_previewed_and_round_trip` |
//! | The hook deadline includes waiting for input | concurrency or cancellation | REQ-6225 | `tests/it/daemon.rs::agent_hook_deadline_includes_waiting_for_input` |
//! | Hook checks skip unavailable models and untrusted workspaces, keep only new dependent errors, and bound the output | an error path that no source file can reach | REQ-6225 | `tests/it/daemon.rs::agent_hook_checks_edited_sources_and_new_dependent_errors` |
//! | `vlie refactor` accepts `<kind> <range>`, `--list <range>`, `--apply`, and `--option key=value` while rejecting conflicting or incomplete arguments | configuration, project-model or command-line parsing | REQ-6221 | `cli::tests::refactor_parses_kind_range_list_and_options` |

#[cfg(test)]
use vlie_test_support as _;

pub mod agent_setup;
mod atomic_output;
pub mod cli;
pub mod daemon;
pub mod handoff;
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
