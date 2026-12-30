// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Vlie engine (`SPC-0750`): what the `vlied` binary runs for the `vlie`
//! client, and the check and watch sessions the benchmarks drive.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A remote LSP caller can suppress a release check without supplying arbitrary environment values. | configuration, project-model or command-line parsing | REQ-0797 | `daemon::host::tests::a_call_from_an_address_takes_the_daemons_launch` |
//! | Proposed texts obey the workspace path and byte limits. | configuration, project-model or command-line parsing | REQ-0668 | `overlay::tests::overlay_limits_and_paths` |
//! | Repeated proposals for one path use the final text. | configuration, project-model or command-line parsing | REQ-0668 | `overlay::tests::overlay_last_proposal_for_a_path_wins` |
//! | Proposed paths through symlinks remain inside the workspace. | configuration, project-model or command-line parsing | REQ-0668 | `overlay::tests::overlay_symlinks_cannot_escape_root` |
//! | CLI and LSP agree on source codes and configured severity across views. | configuration, project-model or command-line parsing | REQ-3200 | `tests::cli_lsp_source_reporting_parity` |
//! | One missing JDK reports once across modules and compilations. | configuration, project-model or command-line parsing | REQ-7514 | `tests::check_reports_one_missing_jdk_for_all_module_compilations` |
//! | CLI collection and class-file diagnostics skip inference for capped files. | property over generated input | REQ-8742 | `tests::capped_file_collection_never_forces_inference` |
//! | SARIF watch framing preserves the document and its text provenance. | a pure data structure or algorithm | REQ-9501 | `output::tests::watch_sarif_framing_preserves_provenance` |
//! | GitLab watch framing preserves the array and its text provenance. | a pure data structure or algorithm | REQ-9501 | `output::tests::watch_gitlab_framing_preserves_provenance` |
//! | Strict checks report invalid Java and Kotlin HIR arenas with their file and body. | an error path that no source file can reach | REQ-8408 | `strict::tests::strict_check_reports_injected_arena_violation_in_each_language` |
//! | Strict watch batches honor interruption and validate their selected sources. | concurrency or cancellation | REQ-8408 | `watch::session::tests::strict_check_watch_validates_selected_files` |
//! | Every CLI output format identifies partial analysis. | an error path that no source file can reach | REQ-1228 | `output::tests::cli_formats_surface_partial_analysis` |
//! | A partial view marks the merged CLI findings and removes their JSON fixes. | an error path that no source file can reach | REQ-1228 | `tests::one_partial_view_marks_cli_findings_and_clears_json_fixes` |
//! | Watch batches mark partial findings until the file recovers. | an error path that no source file can reach | REQ-1228 | `watch::session::tests::watch_batch_marks_partial_findings_in_json_until_analysis_recovers` |
//! | An edit on disk restarts a script on the whole new state. | incremental recomputation | REQ-0665 | `tests/it/script.rs::an_edit_on_disk_restarts_the_run_on_the_new_state` |
//! | A script cancelled in its parallel analysis leaves the workspace usable. | concurrency or cancellation | REQ-0788 | `tests/it/script.rs::a_run_cancelled_during_its_diagnostics_leaves_the_workspace_usable` |
//! | Cancelling a load gives no workspace. | concurrency or cancellation | REQ-0788 | `tests/it/script.rs::a_cancelled_load_gives_no_workspace` |
//! | Import organization leaves a file with a partial report untouched. | an error path that no source file can reach | REQ-9931 | `fmt::organize::tests::formatter_leaves_file_untouched_on_a_partial_report` |
//! | Inactive trace recording keeps max level OFF and records allowlisted spans when toggled on. | concurrency or cancellation | REQ-0775 | `daemon::trace::tests::inactive_trace_layer_keeps_max_level_off_and_records_when_active` |
//! | In-flight requests clamp cleanly across recordings and emit unfinished spans on stop. | concurrency or cancellation | REQ-0775 | `daemon::trace::tests::in_flight_request_clamps_across_recordings_and_emits_unfinished_at_stop` |
//! | Stopping recording and finishing a request preserve each lifecycle span exactly once. | concurrency or cancellation | REQ-0775 | `daemon::trace::tests::stopping_and_finishing_a_request_share_one_recording_boundary` |
//! | Range specs parse cursor and explicit positions across hyphens, drive letters, and Unicode columns, rejecting malformed or inverted bounds. | configuration, project-model or command-line parsing | REQ-6221 | `refactor::tests::parses_cursor_and_explicit_ranges_with_hyphens_and_drive_letters` |
//! | A disk change after snapshot preparation refuses the entire transaction. | concurrency or cancellation | REQ-6221 | `script::transaction::tests::transaction_conflict_after_snapshot_leaves_all_files_untouched` |
//! | Command-line parsing and usage errors work on a 1 MiB caller stack. | configuration, project-model or command-line parsing | REQ-0731 | `tests/it/main.rs::argument_parser_runs_on_a_one_mib_stack` |
//! | A write batch uses native paths for canonical filesystem targets. | a pure data structure or algorithm | REQ-6221 | `transaction::tests::conversion_restores_native_paths_from_logical_paths` |
//! | A staged rename, create, and delete resolve to their native paths without writing to disk in dry-run mode. | a pure data structure or algorithm | REQ-6221 | `tests/it/script.rs::staging_resource_operations_resolve_native_paths` |
//! | Handles on created and renamed sources resolve in later staged read turns. | incremental recomputation | REQ-6221 | `tests/it/script.rs::staged_resource_handles_resolve_in_later_turns` |
//! | A range-refactoring preview reports relative logical labels for file moves. | a pure data structure or algorithm | REQ-8755 | `refactor::tests::preview_renders_moves_alongside_edits` |
//! | The shared worktree store returns the same Java and Kotlin usage indexes as a cold start. | incremental recomputation | REQ-6223, REQ-8304 | `tests/it/worktrees.rs::synced_worktrees_open_one_store_and_read_what_a_cold_start_computes` |
//! | Single-file and project refreshes after a body edit skip untouched files and bodies past LRU caps. | incremental recomputation | REQ-7112, REQ-3913 | `tests/it/body_edit.rs::single_file_diagnostics_skips_untouched_files` |
//! | Kotlin expression-body, contract, Java signature, shifted related-location, and `J06010` edits refresh dependents. | incremental recomputation | REQ-3913 | `tests/it/body_edit.rs::java_source_path_miss_transfers_in_both_directions_and_on_parse_cap` |
//! | Output that spells a Windows daemon root in any of its forms names the client's root. | a pure data structure or algorithm | REQ-6222 | `output::path_translation::tests::translates_each_spelling_of_a_windows_root` |
//! | A POSIX client gets no backslash of a Windows daemon's path as part of a name. | a pure data structure or algorithm | REQ-6222 | `output::path_translation::tests::a_posix_client_gets_its_own_separators` |
//! | A mapped drive or filesystem root is joined to its paths with one separator. | a pure data structure or algorithm | REQ-6222 | `output::path_translation::tests::a_whole_drive_is_joined_with_one_separator` |
//! | A daemon log that can't be renamed starts over with its newest record. | an error path that no source file can reach | REQ-0764 | `daemon::log::tests::a_log_that_cannot_rotate_starts_over` |
//! | Partial session reports are not cached and retry on the next call. | an error path that no source file can reach | REQ-1228 | `session::tests::partial_report_is_not_cached_and_retries_on_next_call` |
//! | A daemon starts automatically, and concurrent clients share one process. | concurrency or cancellation | REQ-0761 | `../../tests/it/daemon.rs::clients_that_start_together_share_one_daemon_with_later_ones` |
//! | A daemon killed before its endpoint is removed is replaced. | concurrency or cancellation | REQ-0771 | `../../tests/it/daemon.rs::a_killed_daemon_is_replaced` |
//! | A connection keeps a daemon alive beyond its idle deadline. | concurrency or cancellation | REQ-0763 | `../../tests/it/daemon.rs::an_idle_daemon_leaves_and_a_connected_client_keeps_it` |
//! | Clients racing idle retirement still get an answer. | concurrency or cancellation | REQ-0763 | `../../tests/it/daemon.rs::clients_that_meet_a_leaving_daemon_are_answered_by_one` |
//! | Explicit shutdown drains running calls. | concurrency or cancellation | REQ-0761 | `../../tests/it/daemon/management.rs::daemon_management_stop_drains_a_running_check` |
//! | Different daemon builds and store formats coexist through an upgrade. | concurrency or cancellation | REQ-0772 | `../../tests/it/daemon/upgrade.rs::daemon_upgrade_coexistence` |
//! | An idle daemon exits after memory pressure regardless of its idle timeout. | concurrency or cancellation | REQ-0765 | `daemon::tests::a_warned_daemon_with_no_client_exits` |
//! | A termination signal is recorded as the reason for retirement. | concurrency or cancellation | — | `daemon::tests::a_termination_signal_records_its_reason` |
//! | Request records name the workspace selected by each command. | configuration, project-model or command-line parsing | REQ-0764 | `daemon::tests::a_request_names_the_workspace_of_its_command` |
//! | A warm workspace reflects disk changes. | incremental recomputation | REQ-0766 | `../../tests/it/daemon.rs::workspace_checks_stay_warm_and_see_disk_edits` |
//! | A panic discards only the affected workspace. | an error path that no source file can reach | REQ-0760 | `daemon::host::tests::a_panicked_workspace_is_rebuilt_and_others_stay_warm` |
//! | Only compatible launch environments share a daemon process. | configuration, project-model or command-line parsing | REQ-0768 | `daemon::host::tests::only_a_call_like_this_process_is_served` |
//! | Removing a worktree tears down its session and frees unique interner entries. | incremental recomputation | REQ-6223 | `daemon::host::tests::removing_a_worktree_tears_down_its_session_and_reclaims_unique_interner_entries` |
//! | Inspection and reclamation skip a locked session for a removed root. | concurrency or cancellation | REQ-6223 | `daemon::host::tests::inspection_and_reclaim_do_not_block_on_active_session_for_removed_root` |
//! | Root existence checks leave the registry available and teardown preserves replacement slots. | concurrency or cancellation | REQ-6223 | `daemon::host::tests::root_reclamation_checks_filesystem_outside_the_registry_lock` |
//! | Attachment resolves each missing repository group outside the registry lock, including roots retired during resolution. | concurrency or cancellation | REQ-6223 | `daemon::host::tests::attachment_resolves_newly_missing_roots_without_holding_the_registry` |
//! | Waiting for a workspace leaves background permits available. | concurrency or cancellation | REQ-0760 | `daemon::host::tests::maintenance_waiting_for_a_root_leaves_background_admission_free` |
//! | Parent watch registration and removal do not deadlock with events. | concurrency or cancellation | REQ-6223 | `daemon::root_watch::tests::concurrent_parent_events_do_not_deadlock_watch_and_teardown_unwatches` |
//! | Over-budget sessions hibernate least recently used first and reload cold. | incremental recomputation | — | `daemon::reclaim::tests::past_the_budget_the_least_recently_used_session_is_hibernated_first` |
//! | Idle sessions sweep before hibernating. | incremental recomputation | — | `daemon::reclaim::tests::an_idle_session_is_swept_and_later_hibernated` |
//! | A call holding admission or a session prevents degradation. | concurrency or cancellation | — | `daemon::reclaim::tests::a_session_a_call_holds_is_left_alone` |
//! | Use after candidate selection prevents degradation. | concurrency or cancellation | — | `daemon::reclaim::tests::a_session_used_since_it_was_chosen_is_left_alone` |
//! | A call between reclamation stages keeps its session. | concurrency or cancellation | — | `daemon::reclaim::tests::a_call_during_a_reclaim_keeps_its_session` |
//! | All decoded archives can leave only with no active database or batch. | concurrency or cancellation | — | `daemon::reclaim::tests::every_archive_goes_only_when_no_session_is_awake` |
//! | Memory relief reaches new and existing editors until the budget holds. | concurrency or cancellation | — | `daemon::reclaim::tests::each_editor_is_asked_for_memory_while_the_budget_is_passed` |
//! | The configured memory budget overrides half of physical memory; zero disables it. | configuration, project-model or command-line parsing | — | `daemon::reclaim::tests::the_budget_is_configured_or_half_of_physical_memory` |
//! | Linux PSI warnings use the some-stall count and one-tenth threshold. | configuration, project-model or command-line parsing | REQ-0765 | `daemon::pressure::linux::tests::a_tenth_of_the_time_stalled_is_a_warning` |
//! | A macOS pressure event sets the warning. | concurrency or cancellation | REQ-0765 | `daemon::pressure::macos::tests::a_pressure_event_sets_the_warning` |
//! | Other platforms do not watch memory pressure. | configuration, project-model or command-line parsing | REQ-0765 | `daemon::pressure::tests::no_pressure_is_watched` |
//! | A busy daemon finishes the call before retiring under pressure. | concurrency or cancellation | REQ-0765 | `../../tests/it/daemon/memory.rs::a_busy_daemon_finishes_its_call_before_it_exits` |
//! | The log rotates before a record exceeds the limit and retains three generations. | a pure data structure or algorithm | REQ-0764 | `daemon::log::tests::the_log_rotates_at_its_limit_and_keeps_three_files` |
//! | An oversized log record is truncated and an exact-size record fits. | a pure data structure or algorithm | REQ-0764 | `daemon::log::tests::no_record_takes_a_file_past_the_limit` |
//! | Relayed stderr is subject to log rotation. | a pure data structure or algorithm | REQ-0764 | `daemon::log::tests::relayed_output_rotates` |
//! | Concurrent log writers share rotation and do not tear records. | concurrency or cancellation | REQ-0764 | `daemon::log::tests::concurrent_writers_share_the_rotation` |
//! | The log relay outlives startup and ends with the daemon. | concurrency or cancellation | REQ-0764 | `../../tests/it/daemon/log.rs::the_log_relay_runs_as_long_as_the_daemon` |
//! | JSON log records retain the event fields and span context. | a pure data structure or algorithm | REQ-0764 | `logging::tests::json_records_carry_span_context` |
//! | Disabled log events follow the process log level. | configuration, project-model or command-line parsing | REQ-0764 | `logging::tests::disabled_events_respect_process_log_level` |
//! | Analysis failures are logged once even with phases or filtering off. | an error path that no source file can reach | REQ-0764 | `logging::tests::check_logs_panics_with_and_without_phases` |
//! | Mandatory daemon records survive filtering and exclude panic messages. | an error path that no source file can reach | REQ-0764 | `logging::tests::records_pass_every_filter_without_a_panic_message` |
//! | An inaccessible worker log is reported. | an error path that no source file can reach | REQ-0764 | `logging::tests::a_worker_without_the_daemon_log_reports_it` |
//! | An interrupted queued or active check releases its execution slot. | concurrency or cancellation | REQ-8265 | `../../tests/it/daemon/ends.rs::an_interrupt_ends_running_and_queued_daemon_checks` |
//! | An interrupted queued or active script releases its execution slot. | concurrency or cancellation | REQ-8265 | `../../tests/it/daemon/ends.rs::an_interrupt_ends_running_and_queued_daemon_scripts` |
//! | A cancelled script leaves its workspace usable and warm. | concurrency or cancellation | REQ-0760 | `../../tests/it/daemon/mcp.rs::a_cancelled_script_leaves_the_session_warm` |
//! | A stopped MCP stream releases a blocked reader or writer. | concurrency or cancellation | REQ-0760 | `daemon::mcp::stream::tests::a_stop_ends_a_blocked_read_and_a_blocked_write` |
//! | Build reports finish when the worker leaves even if its stream stays open. | concurrency or cancellation | REQ-0760 | `daemon::mcp::sync::tests::a_report_ends_while_its_stream_is_held_open` |
//! | A build report can finish after its stream has already ended. | concurrency or cancellation | REQ-0760 | `daemon::mcp::sync::tests::a_report_outlives_its_stream` |
//! | An editor that does not answer an overlay query remains registered. | concurrency or cancellation | REQ-0767 | `daemon::editors::tests::a_worker_that_does_not_answer_refuses_and_stays_registered` |
//! | Live endpoints select each distinct writer once, in registration order. | a pure data structure or algorithm | REQ-0650, REQ-0767 | `daemon::editors::tests::shared_editor_writers_are_selected_once_in_registration_order` |
//! | A malformed overlay answer is refused without removing the editor. | an error path that no source file can reach | REQ-0767 | `daemon::editors::tests::an_unreadable_answer_refuses_and_stays_registered` |
//! | An oversized overlay query is refused without removing the editor. | an error path that no source file can reach | REQ-0767 | `daemon::editors::tests::a_query_too_large_to_send_refuses_and_stays_registered` |
//! | An editor that disconnects holds no overlays. | concurrency or cancellation | REQ-0767 | `daemon::editors::tests::a_worker_that_leaves_holds_nothing` |
//! | A draining daemon asks editors for overlays until they leave. | concurrency or cancellation | REQ-0767 | `daemon::editors::tests::a_draining_daemon_still_asks_and_then_lets_go` |
//! | A listener conflict is reported. | an error path that no source file can reach | REQ-6222 | `../../tests/it/daemon/address.rs::a_listener_that_cannot_be_is_reported` |
//! | A foreground daemon serves its configured address. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address.rs::a_foreground_daemon_serves_its_address` |
//! | A worker inherits the caller terminal state. | configuration, project-model or command-line parsing | REQ-0768 | `daemon::worker::tests::worker_handoff_forwards_stdout_and_stderr_terminal_state` |
//! | A worker receives the same interrupt as a standalone command. | concurrency or cancellation | REQ-8265 | `../../tests/it/daemon/ends.rs::an_interrupt_ends_a_call_as_it_ends_a_run_without_the_daemon` |
//! | Fragmented LSP frames translate and round trip URI values and keys. | a pure data structure or algorithm | REQ-6222 | `daemon::path_stream::tests::translates_fragmented_messages_and_edit_keys` |
//! | A fragmented CLI output stream preserves multiline edit text. | a pure data structure or algorithm | REQ-6222 | `daemon::path_stream::tests::display_stream_keeps_multiline_edits_together` |
//! | Child trace spans are clamped to their parent when truncated. | a pure data structure or algorithm | REQ-0775 | `daemon::trace::tests::a_child_span_never_ends_after_its_parent_once_truncated` |
//! | Anonymous pipes preserve arbitrary bytes in both directions and deliver EOF. | concurrency or cancellation | REQ-0760 | `daemon::pipes::tests::pipes_transfer_binary_data_and_end_at_eof` |
//! | Nested stdout scopes restore the outer redirection on drop. | a pure data structure or algorithm | REQ-0760 | `streams::tests::nested_stdout_scopes_restore_the_original_writer` |
//! | A failed stdout write returns exit code 2. | an error path that no source file can reach | REQ-3227 | `streams::tests::a_closed_stdout_pipe_returns_the_failed_run_code` |
//! | Allocation resizing keeps alignment and prior bytes, and zeroed allocation is zeroed. | a pure data structure or algorithm | — | `allocator::tests::allocation_resize_preserves_alignment_and_contents` |
//! | Worker heap purging leaves live allocations intact. | concurrency or cancellation | — | `allocator::tests::purge_on_each_worker_preserves_live_allocations` |
//! | Per-file timing JSON round trips control characters and Unicode paths. | property over generated input | — | `timings::tests::timing_json_lines_round_trip_file_names` |
//! | An unreadable call output stream fails the command. | an error path that no source file can reach | REQ-3227 | `daemon::call::tests::unreadable_output_is_a_stream_failure` |
//! | PSI samples reject missing, negative and overflowing totals. | configuration, project-model or command-line parsing | REQ-0765 | `daemon::pressure::linux::tests::stall_totals_handle_boundaries_and_malformed_samples` |
//! | Serial file analysis subtracts stub decode and saturates at zero. | a pure data structure or algorithm | REQ-3910 | `tests::file_analysis_serial_subtracts_decode_and_saturates` |
//! | Pooled file analysis and throughput use wall time even when decode effort exceeds it. | a pure data structure or algorithm | REQ-3910 | `tests::file_analysis_parallel_preserves_wall_time` |
//! | The log relay retries interrupted reads, preserves the preceding output and propagates other failures. | an error path that no source file can reach | REQ-0764 | `daemon::log::tests::relay_retries_interrupted_reads_and_reports_other_read_errors` |
//! | The engine accepts only the documented invocation forms. | configuration, project-model or command-line parsing | REQ-0768 | `tests/it/main.rs::only_the_invocation_forms_run` |
//! | A mismatched client build executes no command. | configuration, project-model or command-line parsing | REQ-0768 | `tests/it/main.rs::a_client_of_another_build_runs_nothing` |
//! | A mismatched client build starts no daemon. | configuration, project-model or command-line parsing | REQ-0768 | `tests/it/main.rs::a_client_of_another_build_starts_no_daemon` |
//! | Malformed daemon startup options are refused. | configuration, project-model or command-line parsing | REQ-0761 | `tests/it/main.rs::a_malformed_daemon_start_is_refused` |
//! | Engine usage errors name the client program. | configuration, project-model or command-line parsing | REQ-0731 | `tests/it/main.rs::oneshot_reports_usage_errors_as_vlie` |
//! | A cancelled check exits 2 and reports a failure. | concurrency or cancellation | REQ-3227 | `main::tests::a_canceled_check_exits_2_with_an_error_line` |
//! | A worker panic exits 2 even if stderr writes fail. | an error path that no source file can reach | REQ-3227 | `main::tests::a_worker_panic_exits_2` |
//! | A worker that returns preserves the command exit code. | a pure data structure or algorithm | REQ-3227 | `main::tests::a_worker_that_returns_exits_with_its_code` |
//! | Watch exits 2 when either result stream fails. | an error path that no source file can reach | REQ-3227 | `main::tests::watch_exits_2_when_either_output_stream_fails` |
//! | All command usage errors exit 2. | configuration, project-model or command-line parsing | REQ-3227 | `../../tests/it/exit_codes.rs::a_usage_error_exits_2_in_every_command` |
//! | Text output uses one-indexed positions. | a pure data structure or algorithm | REQ-8867 | `output::tests::text_format_reports_one_indexed_line_and_col` |
//! | Compact output has eight plain fields with one-indexed positions. | a pure data structure or algorithm | REQ-3214 | `output::tests::compact_format_emits_one_indexed_eight_field_lines_with_no_ansi` |
//! | Compilation diagnostics maintain compact output shape. | a pure data structure or algorithm | REQ-3214, REQ-9996 | `output::tests::compact_format_preserves_shape_for_compilation_diagnostics` |
//! | Text compilation diagnostics name the module with no line. | a pure data structure or algorithm | REQ-9996 | `output::tests::a_compilation_diagnostic_prints_its_module_and_no_line` |
//! | JSON emits one valid object per diagnostic with zero-indexed positions. | a pure data structure or algorithm | REQ-3212, REQ-3213 | `output::tests::json_format_emits_one_valid_object_per_line_with_zero_indexed_range` |
//! | JSON diagnostic schema keys are stable. | a pure data structure or algorithm | REQ-3212 | `output::tests::json_schema_keys_are_pinned` |
//! | SARIF schema keys are stable. | a pure data structure or algorithm | REQ-3228 | `output::tests::sarif_schema_keys_are_pinned` |
//! | JSON and SARIF report unnecessary tags. | a pure data structure or algorithm | REQ-3212, REQ-3228 | `output::tests::json_and_sarif_carry_the_unnecessary_tag` |
//! | SARIF reports compilation module names. | a pure data structure or algorithm | REQ-9996, REQ-3228 | `output::tests::sarif_compilation_result_names_its_module` |
//! | SARIF fingerprints are stable across operating systems and versions. | a pure data structure or algorithm | REQ-3216 | `output::tests::sarif_fingerprint_is_version_and_os_stable` |
//! | Output positions follow UTF-16 for non-ASCII text. | a pure data structure or algorithm | REQ-3213, REQ-3214 | `output::tests::non_ascii_columns_use_utf16_code_units` |
//! | All formats preserve the stdin path. | a pure data structure or algorithm | REQ-3217 | `output::tests::stdin_path_is_preserved_across_all_formats` |
//! | All formats are independent of input diagnostic order. | a pure data structure or algorithm | REQ-3216 | `output::tests::all_formats_are_deterministic_regardless_of_input_order` |
//! | Format selection dispatches to the built-in formatter. | configuration, project-model or command-line parsing | REQ-8869 | `output::tests::output_format_render_dispatches_to_the_matching_formatter` |
//! | All format names parse in lowercase. | configuration, project-model or command-line parsing | REQ-8869 | `output::tests::output_format_value_enum_parses_lowercase_names` |
//! | All formats record source provenance including clean files. | a pure data structure or algorithm | REQ-0767 | `output::tests::check_provenance_covers_clean_files_in_every_format` |
//! | GitHub output maps severity and position and escapes properties and messages. | a pure data structure or algorithm | REQ-8857 | `output::tests::ci_formats::github_format_escapes_properties_and_multiline_messages` |
//! | GitLab schema and severity mapping include compilation diagnostics. | a pure data structure or algorithm | REQ-8857, REQ-9996 | `output::tests::ci_formats::gitlab_format_schema_keys_severities_and_compilation_diagnostics_are_pinned` |
//! | GitLab fingerprints distinguish same-range findings independently of their order. | a pure data structure or algorithm | REQ-3216, REQ-8857 | `output::tests::ci_formats::gitlab_fingerprints_are_unique_and_order_independent_on_same_range_same_code` |
//! | Doctor reports a missing JDK in an empty discovery environment. | an error path that no source file can reach | — | `doctor::tests::cli_report_finds_no_jdk_in_an_empty_search_environment` |
//! | The init template as written sets no configuration values. | configuration, project-model or command-line parsing | — | `init::tests::template_as_written_sets_nothing` |
//! | Uncommenting the init template yields the resolver defaults. | configuration, project-model or command-line parsing | — | `init::tests::template_defaults_match_the_resolver_defaults` |
//! | Init refuses to overwrite an existing configuration. | an error path that no source file can reach | — | `init::tests::write_refuses_to_overwrite` |
//! | Benchmark minima and spreads describe the measured sample. | a pure data structure or algorithm | — | `bench::tests::min_spread_reports_the_minimum_and_the_range_above_it` |
//! | Benchmark cache resetting preserves unrelated project data. | an error path that no source file can reach | — | `bench::tests::resetting_startup_caches_clears_previous_runs_and_preserves_other_project_data` |
//! | CST dump rejects undecodable binary input. | an error path that no source file can reach | — | `cst_dump::tests::binary_input_is_undecodable` |
//! | CST dump failures exit 2 without a partial output. | an error path that no source file can reach | REQ-3227 | `../../tests/it/check_cli.rs::dump_cst_failures_exit_two_with_an_error_and_no_output` |
//! | Script writer refusals identify the override and preserve sources. | an error path that no source file can reach | REQ-6221 | `script_cli::tests::writer_refusals_name_the_cli_override_and_preserve_sources` |
//! | Build model sync timing identifies every outcome. | a pure data structure or algorithm | — | `project_cli::tests::sync_timing_note_reflects_each_model_sync_outcome` |
//! | Trust errors include the underlying error chain. | an error path that no source file can reach | — | `project_cli::tests::format_error_chain_includes_underlying_trust_error_sources` |
//! | Navigation limits and answers agree in daemon and standalone runs. | incremental recomputation | REQ-0720, REQ-0722 | `../../tests/it/navigation_cli.rs::navigation_cli_limits_and_daemon_parity` |
//! | Missing fixes exit 3 without applying an edit. | an error path that no source file can reach | — | `../../tests/it/fix_cli.rs::fix_missing_identifier_or_non_diagnostic_position_exits_3` |
//! | A rejected rename of synthetic members does not modify source. | an error path that no source file can reach | REQ-6221 | `../../tests/it/rename_cli.rs::rename_refuses_synthetic_members_without_editing_their_source` |
//! | Standalone runs have no daemon editor buffers or provenance. | a pure data structure or algorithm | REQ-0767 | `worker_client::tests::standalone_workers_have_no_daemon_buffers` |
//! | Foreground settings parse in either order and reject duplicate and incomplete options. | configuration, project-model or command-line parsing | REQ-0761 | `invocation::tests::foreground_options_are_order_independent_and_reject_duplicates` |
//! | Timing output propagates write and flush failures to the reporting boundary. | an error path that no source file can reach | — | `timings::tests::timing_writer_reports_write_and_flush_failures` |
//! | A full trace queue cannot discard the final loss-count marker. | concurrency or cancellation | REQ-0775 | `daemon::trace::tests::trace_finish_delivers_the_loss_marker_after_a_full_queue` |
//! | LSP headers at the size limit accept every delimiter split and oversized headers fail. | property over generated input | REQ-6222 | `daemon::path_stream::tests::maximum_lsp_header_accepts_every_delimiter_split` |
//! | Text rendering of JSON findings converts the full unsigned position range without overflow. | a pure data structure or algorithm | REQ-8867 | `output::tests::text_of_json_handles_the_full_unsigned_position_range` |
//! | Concurrent calls write only to their own thread-local stdout. | concurrency or cancellation | REQ-0760 | `streams::tests::concurrent_stdout_scopes_keep_their_own_writers` |
//! | A protocol error refuses subsequent overlay queries while the worker remains registered. | an error path that no source file can reach | REQ-0767 | `daemon::editors::tests::a_protocol_error_refuses_every_later_query_while_the_worker_runs` |
//! | Delta-attached siblings persist item trees in their own workspace store. | incremental recomputation | REQ-6223 | `daemon::host::tests::delta_attached_sibling_persists_item_trees_to_its_workspace_store` |
//! | Confined mapped check and token scope select the requested workspace. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_check_and_scoped_token` |
//! | Confined overlays accept stdin and enforce their workspace paths. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_overlay_accepts_files_and_stdin_and_confines_targets` |
//! | Confined checks reject paths and symlinks outside the root. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_check_refuses_an_outside_file_and_symlink` |
//! | Confined LSP sessions map diagnostics, definitions and edits. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_lsp_diagnostics_definitions_and_edits` |
//! | Confined LSP sessions reject unmapped and symlink URIs. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_lsp_refuses_unmapped_and_symlink_uris` |
//! | Confined formatter lookup and writes stay within the workspace. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_formatter_keeps_project_lookup_inside_root_and_refuses_git` |
//! | Confined navigation targets are translated and policy checked. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_navigation_translates_and_confines_targets` |
//! | Confined transforms keep diff and apply targets within the root. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_transform_confines_diff_and_apply` |
//! | Semantic and exploration-only scripts trace admission, work and reply; analysis stages carry the request ID. | concurrency or cancellation | REQ-0775 | `../../tests/it/daemon/trace.rs::in_process_scripts_trace_admission_work_and_reply` |
//! | Generated LSP frames are independent of their chunk splits and retain escaped Unicode data. | property over generated input | REQ-6222 | `daemon::path_stream::tests::lsp_frame_parser_round_trips_generated_messages_at_all_splits` |
//! | Fragmented and coalesced LSP frames scan and decode each header once and compact the unread suffix once per push. | property over generated input | REQ-6222 | `daemon::path_stream::tests::lsp_framing_work_is_linear_across_chunk_boundaries` |
//! | Invalid lengths, malformed JSON, truncated frames and unterminated oversized headers fail. | configuration, project-model or command-line parsing | REQ-6222 | `daemon::path_stream::tests::lsp_frame_parser_rejects_malformed_and_truncated_frames` |
//! | LSP object keys that translate to the same URI are refused. | a pure data structure or algorithm | REQ-6222 | `daemon::path_stream::tests::lsp_translation_rejects_duplicate_translated_uri_keys` |
//! | Mapped text framing delivers ordinary bracketed lines and rejects invalid encoding. | an error path that no source file can reach | REQ-6222 | `daemon::path_stream::tests::display_stream_delivers_plain_bracketed_lines_and_rejects_invalid_utf8` |
//! | The CLI display record limit applies even when the record ends in the current chunk. | property over generated input | REQ-6222 | `daemon::path_stream::tests::display_stream_rejects_a_complete_record_past_its_limit` |
//! | Generated pretty and compact JSON records retain edit text and path translation across arbitrary chunks and are delivered before EOF. | property over generated input | REQ-6222 | `daemon::path_stream::tests::display_stream_preserves_generated_pretty_and_compact_records` |
//! | Listener grant roots are canonicalized and deduplicated and must be directories. | configuration, project-model or command-line parsing | REQ-6222 | `daemon::listen::tests::root_policy_canonicalizes_deduplicates_and_requires_directories` |
//! | Malformed listener addresses and token roots without TCP are refused. | configuration, project-model or command-line parsing | REQ-6222 | `daemon::listen::tests::listener_rejects_malformed_addresses_and_invalid_token_roots` |
//! | Worker buffer requests preserve typed replies and distinguish missing, unexpected and refused responses. | an error path that no source file can reach | REQ-0767 | `worker_client::tests::worker_buffer_requests_distinguish_success_refusal_and_unexpected_replies` |
//! | Timing summaries rank file costs, report concentration and omit a zero-time summary. | a pure data structure or algorithm | — | `timings::tests::timing_summary_orders_files_and_handles_zero_wall_time` |
//! | Phase timing reports include the forcing pass when enabled. | a pure data structure or algorithm | REQ-3912 | `../../tests/it/smoke.rs::check_reports_the_forcing_pass_under_vlie_phases` |
//! | Allocation reporting is opt-in and its empty or populated counts are finite. | configuration, project-model or command-line parsing | — | `allocator::tests::allocation_statistics_are_opt_in_and_finite` |
//! | Trace startup refuses a relative path, unwritable target and overlapping recording. | an error path that no source file can reach | REQ-0775 | `daemon::trace::tests::inactive_trace_layer_keeps_max_level_off_and_records_when_active` |
//! | Live trace requests correlate across clients, workers and concurrent cancellation. | concurrency or cancellation | REQ-0775 | `../../tests/it/daemon/trace.rs::concurrent_requests_correlate_across_client_daemon_and_trace` |
//! | Trace recording accepts existing LSP sessions and correlates their analysis stages. | concurrency or cancellation | REQ-0775 | `../../tests/it/daemon/trace.rs::in_process_lsp_session_traces_workspace_and_stage_spans` |
//! | Trace control handles lifecycle and argument edge cases. | configuration, project-model or command-line parsing | REQ-0775 | `../../tests/it/daemon/trace.rs::daemon_trace_lifecycle_and_edge_cases` |
//!
//! | Daemon startup reports early child exit and kills a child at its readiness deadline. | an error path that no source file can reach | REQ-0761 | `daemon::launch::tests::startup_reports_early_exit_and_expired_deadline` |
//! | A session retains the outcome or returns exit 2 when its sender closes. | an error path that no source file can reach | REQ-3227 | `daemon::session::tests::a_session_delivers_its_outcome_or_failed_run_when_sender_disappears` |
//! | Each session stop kind signals its owner, and repeated stops are harmless. | concurrency or cancellation | — | `daemon::session::tests::every_session_stop_variant_signals_its_owner_once` |
//! | A finite command that does not read input leaves the input of its caller alone. | concurrency or cancellation | REQ-0722 | `../../tests/it/daemon/parity.rs::a_command_leaves_input_it_does_not_read` |
//!
//! | Complete mapped JSON records preserve source and edit fields. | a pure data structure or algorithm | REQ-6222 | `output::path_translation::tests::translates_structured_paths_without_editing_source_content` |
//!
//! ## Review exclusions
//!
//! - Native process, runtime, thread, pipe, listener and filesystem
//!   creation failures in `daemon::launch`, `daemon::pipes`,
//!   `daemon::listen`, `daemon::worker`, `daemon::session` and
//!   `daemon::trace` propagate OS errors. The startup, listener conflict,
//!   crash replacement and drain integration tests cover the observable
//!   lifecycle. The launch test injects an expired readiness deadline and
//!   an exited child. Real OS handle or thread exhaustion and a twenty-
//!   second startup lock timeout are machine-dependent and have no
//!   separate unit fixture.
//! - The `listen` constructor receives token-file arguments only after
//!   invocation parsing checks their dependency on `--listen`. The
//!   parser tests pin the usage failure; a second validation is redundant.
//! - The counting allocator forwards layouts to mimalloc. Feature-enabled
//!   allocation counters and span attribution are tested in `vlie-common`;
//!   the engine's report test covers the opt-in boundary and finite output.
//! - `phase_spans` supplies the phase and counter totals. Their arithmetic
//!   is tested at its owner, while the CLI phase reporting is covered by
//!   the forcing-pass integration test above.
//! - In `path_stream`, header slices are bounded by a located delimiter
//!   and the body slice by the checked length and available bytes. The
//!   serialized `serde_json::Value` is finite, and encoding it into a
//!   vector has no independent I/O failure to inject. The record scanner
//!   only decrements nonzero JSON depth and resets at the outer delimiter.
//! - Trace writer read completion follows channel closure; the final loss
//!   count is emitted by that writer after the queue is drained. Operating
//!   system write failures propagate through the writer join. Trace tests
//!   exercise actual output and the startup error paths.
//! - `streams::report` and logging fallbacks deliberately discard a failed
//!   stderr write when there is nowhere else to report it. The stream and
//!   worker-exit tests pin failure status and the absence of a panic.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie::cli::OutputFormat;
use vlie_common::counters::WorkCount;
use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, Severity};
use vlie_def::persist::CheckoutStore;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::Vfs;

pub mod agent;
pub mod check_fix;
pub mod cst_dump;
pub mod editor_session;
pub mod fix;
pub mod fmt;
pub mod init;
pub mod navigation;
pub mod output;
mod overlay;
pub mod refactor;
mod scope;
mod session;
mod strict;
pub use overlay::read_overlays;
pub mod script;
pub use session::Session;
pub mod transaction;
mod worker_client;
pub use worker_client::{worker_editor_buffers, worker_text_sources};
mod workspace_session;
pub use scope::{
    ChangedMode, CheckScope, CheckScopeReport, STDIN_NAME, Surroundings, TextInput, WatchScope,
    read_source,
};
pub use workspace_session::{
    CallCancellation, EditorRun, QueryError, QueryResult, RunSource, SharingContext,
    WorkspaceSession, run_script_with_editor,
};
mod watch;

pub use watch::{WatchError, run_check_watch};

pub use vlie::version;

/// A diagnostic located in a specific file, for CLI reporting.
#[derive(Clone)]
pub struct FileDiagnostic {
    /// Absolute path to the source file.
    pub path: PathBuf,
    /// The file's full source text, for resolving the diagnostic's byte range
    /// to a line/character position (see [`output`]) and, for [`agent`], for
    /// re-parsing to a CST.
    pub source: Arc<str>,
    /// The file's language, for [`agent`] to pick the right re-parse entry
    /// point.
    pub language: Language,
    /// The diagnostic produced by the analysis pass.
    pub diagnostic: Diagnostic,
    /// A panic interrupted analysis of at least one view of this file.
    pub partial: bool,
    /// Quick fixes resolved against the same snapshot as this diagnostic.
    pub fixes: Vec<serde_json::Value>,
    /// The diagnostic's effective severity, resolved against
    /// [`DiagnosticsConfig`] (per-code/theme/category disable and override,
    /// falling back to the code's default) — never the code's bare
    /// `default_severity()`. A diagnostic disabled by config is filtered out
    /// before reaching [`FileDiagnostic`], so this is always the severity to
    /// display.
    pub severity: Severity,
    /// The diagnostic's related locations, each resolved to its file's path
    /// and text (REQ-3420). Empty for most diagnostics.
    pub related: Vec<RelatedLocation>,
    /// The compilations that report the diagnostic, for a file several
    /// compilations compile when only some of them report it (SPC-0240).
    /// Empty when every compilation of the file reports it, as for a file
    /// one compilation compiles.
    pub compilations: Vec<String>,
    /// The build module of a diagnostic of a compilation as a whole, which
    /// has no position (ADR-0545): `path` is then the module's build
    /// descriptor, and the formatters print no line. `None` for a diagnostic
    /// in a source file.
    pub module: Option<String>,
}

/// Merge the diagnostics of each file's views into one list per file
/// (ADR-0437): a diagnostic every view reports appears once, and one only
/// some views report appears once, labelled with their compilations.
///
/// `reported` pairs each diagnostic with the file id that reported it, in
/// report order, and the result keeps the order of each diagnostic's first
/// report.
fn render_merged_files(
    db: &VlieDatabase,
    vfs: &Vfs,
    reported: Vec<(FileId, FileDiagnostic)>,
) -> Vec<FileDiagnostic> {
    vlie_service::diagnostics::merge_reported_views(
        db,
        reported,
        |id| vfs.file_of(id),
        |file| vfs.ids_of(file),
        |d| vlie_service::diagnostics::FindingMetadata {
            diagnostic: &d.diagnostic,
            severity: d.severity,
            partial: d.partial,
        },
    )
    .into_iter()
    .map(|merged| {
        let mut diagnostic = merged.finding;
        diagnostic.compilations = merged.compilations;
        diagnostic.partial = merged.partial;
        if merged.partial {
            diagnostic.fixes.clear();
        }
        diagnostic
    })
    .collect()
}

/// A related location of a [`FileDiagnostic`], resolved for reporting.
#[derive(Clone)]
pub struct RelatedLocation {
    /// The location's file, relative to the project root like
    /// [`FileDiagnostic::path`].
    pub path: PathBuf,
    /// That file's full source text, for resolving `range` to a position.
    pub source: Arc<str>,
    /// The location's byte range in that file.
    pub range: rowan::TextRange,
    /// What the location is, such as "first declared here".
    pub message: String,
}

/// Resolves each of `diagnostic`'s related locations to a path and text; a
/// location whose file the database no longer holds is dropped.
fn resolve_related(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    diagnostic: &Diagnostic,
) -> Vec<RelatedLocation> {
    diagnostic
        .related()
        .iter()
        .filter_map(|r| {
            let sf = db.lookup_file(r.file)?;
            Some(RelatedLocation {
                path: relativize(vfs.file_path(r.file), project_root),
                source: sf.content(db).clone(),
                range: r.range,
                message: r.message.to_string(),
            })
        })
        .collect()
}

/// The `[analysis]` settings a check needs, as read from `.vlie.toml`.
///
/// `None` in either field means the key was absent, which is distinct from a
/// value that happens to match the default: absence defers to a
/// lower-precedence surface, a present value does not.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct AnalysisSettings {
    /// `[analysis] jobs`.
    pub jobs: Option<usize>,
    /// `[analysis] memo_scale`.
    pub memo_scale: Option<usize>,
    /// `[analysis] diet_trees`.
    pub diet_trees: Option<usize>,
    /// Closed-file resident memory threshold in MiB for editor sessions.
    pub memory_limit: Option<usize>,
}

/// Record each warning the classpath scan raised — a toolchain JDK whose
/// platform the check replaced with the detected JDK's (REQ-9471), or a
/// dependency archive left off the classpath — and deliver it immediately to
/// `on_warning` so a later configuration failure never drops it (REQ-8661).
fn record_classpath_warnings(
    scanned: &[vlie_workspace::ClasspathWarning],
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) {
    for warning in scanned {
        let message = warning.to_string();
        on_warning(&message);
        warnings.push(message);
    }
}

/// Record that the project model didn't load and the check fell back to
/// convention detection, or that a newer Vlie wrote it (REQ-1127), and
/// deliver it immediately to `on_warning`, which says it in the check's
/// output.
fn record_model_warning(
    report: &vlie_workspace::BootstrapReport,
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) {
    if let Some(warning) = &report.model_warning {
        let message = warning.to_string();
        on_warning(&message);
        warnings.push(message);
    }
}

/// Configuration and extension discovery results from loading a workspace.
struct CheckConfiguration {
    diagnostics: DiagnosticsConfig,
    analysis: AnalysisSettings,
    starlark: vlie_project::StarlarkSection,
    skipped_extensions: Vec<PathBuf>,
}

/// Report extension discovery results consistently for cold and warm checks.
fn record_extension_report(
    report: vlie_workspace::ExtensionReport,
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) -> Vec<PathBuf> {
    let vlie_workspace::ExtensionReport { refused, skipped } = report;
    if !skipped.is_empty() {
        let message = vlie_workspace::skipped_extensions_notice(
            &skipped,
            vlie_project::TrustPolicy::UserList,
        );
        on_warning(&message);
        warnings.push(message);
    }
    for refused in refused {
        let message = refused.to_string();
        on_warning(&message);
        warnings.push(message);
    }
    skipped
}

/// How a workspace load handles `[lint].baseline`.
#[derive(Clone, Default)]
pub(crate) enum BaselineLoad {
    /// Ignore `[lint].baseline` (for non-check commands such as queries and scripts).
    #[default]
    Ignore,
    /// Load `[lint].baseline` relative to `.vlie.toml` when configured.
    Configured,
    /// Use the CLI `--baseline` override and ignore `[lint].baseline`.
    Override(Arc<vlie_workspace::Baseline>),
}

/// Failure loading `.vlie.toml` or its configured baseline.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadConfigError {
    #[error(transparent)]
    Config(#[from] vlie_project::ConfigError),
    #[error(transparent)]
    Baseline(#[from] vlie_workspace::BaselineError),
}

impl From<LoadConfigError> for CheckError {
    fn from(error: LoadConfigError) -> Self {
        match error {
            LoadConfigError::Config(error) => Self::Config(error),
            LoadConfigError::Baseline(error) => Self::Baseline(error),
        }
    }
}

/// Resolves `[lint].baseline` relative to `config_path`'s directory and reads
/// it against `project_dir`, honoring any CLI `--baseline` override.
pub(crate) fn load_effective_baseline(
    project_dir: &Path,
    config_path: Option<&Path>,
    config: &vlie_project::Config,
    mode: BaselineLoad,
) -> Result<Option<Arc<vlie_workspace::Baseline>>, vlie_workspace::BaselineError> {
    match mode {
        BaselineLoad::Ignore => Ok(None),
        BaselineLoad::Override(baseline) => Ok(Some(baseline)),
        BaselineLoad::Configured => {
            let Some(config_path) = config_path else {
                return Ok(None);
            };
            let Some(baseline_path) = config.lint.baseline_path(config_path) else {
                return Ok(None);
            };
            vlie_workspace::read_baseline(&baseline_path, project_dir).map(|b| Some(Arc::new(b)))
        }
    }
}

/// Loads `.vlie.toml` — from `config_path` if given (`--config`), otherwise
/// searching upward from `project_dir`; fully permissive if none is found —
/// overrides `db`'s [`vlie_salsa::LanguageVersions`] default from its
/// `[project]` table, and builds the [`DiagnosticsConfig`] `vlie check`
/// resolves every diagnostic's severity against, with `min_severity` as its
/// floor.
///
/// The configuration is stored in `db` too, before any query runs, so each
/// stage can skip a check it turns off (REQ-3915).
///
/// `db` must already be bootstrapped ([`vlie_workspace::bootstrap_workspace`])
/// so the per-module version overrides it recorded survive the default
/// override. Malformed TOML or an invalid `[lint.*]`/`[project.*]` value
/// halts — see `project/specs/SPC-0770-vlie-toml-configuration.md`.
fn load_diagnostics_config(
    db: &mut VlieDatabase,
    project_dir: &Path,
    config_path: Option<&Path>,
    min_severity: Option<Severity>,
    baseline_load: BaselineLoad,
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<CheckConfiguration, LoadConfigError> {
    let resolved_config_path = config_path
        .map(Path::to_path_buf)
        .or_else(|| vlie_project::find_config_file(project_dir));
    let config = match &resolved_config_path {
        Some(path) => vlie_project::load(path)?,
        None => vlie_project::Config::default(),
    };
    let baseline = load_effective_baseline(
        project_dir,
        resolved_config_path.as_deref(),
        &config,
        baseline_load,
    )?;
    if config.daemon_ignored {
        let message = vlie_project::config::WORKSPACE_DAEMON_WARNING.to_owned();
        on_warning(&message);
        warnings.push(message);
    }
    for message in config
        .lint
        .unknown_group_warnings()
        .into_iter()
        .chain(config.starlark.unknown_key_warnings())
    {
        on_warning(&message);
        warnings.push(message);
    }
    vlie_workspace::apply_refactor_options(db, &config);
    vlie_workspace::apply_language_versions(db, &config);
    // Apply the shared extension loading rules under per-user trust,
    // recording refusals for the check's output (REQ-1457, REQ-1459).
    let report = vlie_workspace::apply_extensions(
        db,
        &config,
        project_dir,
        vlie_project::is_workspace_trusted(project_dir).into(),
    );
    let skipped_extensions = record_extension_report(report, warnings, on_warning);
    // The `[analysis]` keys ride along rather than getting their own read of the
    // same file: one parse, one set of errors to report.
    let analysis = AnalysisSettings {
        jobs: config.analysis.jobs,
        memo_scale: config.analysis.memo_scale,
        diet_trees: config.analysis.diet_trees,
        memory_limit: config.analysis.memory_limit,
    };
    let diagnostics =
        vlie_workspace::diagnostics_config(db, &config, project_dir, min_severity, baseline);
    db.set_diagnostics_config(diagnostics);
    Ok(CheckConfiguration {
        diagnostics,
        analysis,
        starlark: config.starlark,
        skipped_extensions,
    })
}

/// Why a check did not produce an answer.
///
/// Distinct from a clean run: a failed check analyzed nothing it can vouch for.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// A strict check found structural violations.
    #[error("structural violations:\n{0}")]
    Structural(String),
    /// Source discovery could not establish the contents of the workspace.
    #[error("could not read workspace source or directory: {0}")]
    IncompleteSources(PathBuf),
    /// A proposed source overlay could not be validated or read.
    #[error(transparent)]
    Overlay(#[from] std::io::Error),
    /// `.vlie.toml` or the project model could not be loaded.
    #[error(transparent)]
    Config(#[from] vlie_project::ConfigError),
    /// The configured baseline file could not be opened or decoded.
    #[error(transparent)]
    Baseline(#[from] vlie_workspace::BaselineError),
    /// Analysis was canceled before every file was checked.
    #[error(transparent)]
    Analysis(#[from] vlie_analysis::DriverError),
    /// A finite call could not read the editor workspace.
    #[error(transparent)]
    Editor(#[from] vlie_lsp::session::SessionError),
    /// A Git ref overlay could not be opened or was refused.
    #[error(transparent)]
    Git(#[from] vlie_workspace::GitFallback),
}

/// Wall-clock breakdown of a [`run_check`] pass.
///
/// No phase here covers a build-system invocation: any pre-answer build sync
/// when build files changed runs in [`vlie_project::ensure_model_current`]
/// before [`run_check_scoped`] begins, and [`run_check_scoped`] reads the
/// `.vlie/project.json` model on disk. The sum of the phases is the whole
/// cold-start analysis cost of the command.
pub struct CheckTimings {
    /// Whether this check reused an already loaded workspace.
    pub warm: bool,
    /// Reading `.vlie/project.json`, resolving modules and source roots,
    /// walking those roots, and interning every discovered file.
    pub workspace_bootstrap: std::time::Duration,
    /// Detecting the JDK image and Kotlin stdlib, hashing the dependency jars
    /// from the project model, and registering them as the classpath input.
    /// Decoding those jars into stubs is lazy, so that cost lands in
    /// [`Self::analysis`], not here — see [`Self::stub_decode`], which
    /// separates it out.
    pub classpath_bootstrap: std::time::Duration,
    /// Running the diagnostic catalog over every indexed file, *including* the
    /// lazy stub decoding it triggers. [`Self::stub_decode`] and
    /// [`Self::file_analysis`] split this into its two parts.
    pub analysis: std::time::Duration,
    /// Waiting for the classpath prefetch to finish, after whatever part of it
    /// overlapped the shared warm-up. Zero when the prefetch was not joined or
    /// the indexes were already warm on disk, which is the common case on a
    /// second run.
    pub classpath_prefetch: std::time::Duration,
    /// Whether the check waited for the classpath prefetch before analysis,
    /// which it does only when the analyzed source dominates the classpath and
    /// the check isn't of a single file (REQ-8884). When `false` it waited for
    /// nothing, any prefetch ran beside analysis, and
    /// [`Self::classpath_prefetch`] is zero.
    pub classpath_prefetch_joined: bool,
    /// Worker threads the analysis phase ran on. Decides whether
    /// [`Self::stub_decode`] can be subtracted from [`Self::analysis`] at all —
    /// see [`Self::file_analysis`].
    pub jobs: usize,
    /// Forcing the workspace-wide shared queries (module graph, type index)
    /// before per-file analysis begins.
    ///
    /// Not an optimization — total work is unchanged. It moves cost that would
    /// otherwise be billed to whichever file happened to force it first out of
    /// the per-file numbers, so those numbers describe files rather than
    /// iteration order. See [`FileTiming`].
    pub shared_warmup: std::time::Duration,
    /// The part of [`Self::analysis`] spent indexing archives and parsing
    /// `.class` files into stubs, rather than analyzing source.
    ///
    /// Decoding the classpath is demand-driven, so it happens *inside* the
    /// analysis phase and is otherwise invisible in it. Separating the two
    /// matters because they respond to completely different work: a project
    /// whose time is really stub decode gains nothing from parallelizing file
    /// analysis, and the ceiling on that parallelism is
    /// `file_analysis / total`. hikaricp analyzes 3.6× slower per line than
    /// disruptor on simpler code while carrying 3.6× the jars, which is what
    /// that confusion looks like from outside.
    pub stub_decode: std::time::Duration,
}

impl CheckTimings {
    /// Total wall-clock time of the check, bootstrap included.
    pub fn total(&self) -> std::time::Duration {
        self.workspace_bootstrap
            + self.classpath_bootstrap
            + self.shared_warmup
            + self.classpath_prefetch
            + self.analysis
    }

    /// The part of [`Self::analysis`] to charge source analysis with.
    ///
    /// Serially, decoding the classpath happens *inside* the analysis phase and
    /// nothing else runs while it does, so subtracting it isolates source
    /// analysis — without that, a classpath-heavy project reads as a slow
    /// analyzer.
    ///
    /// On a pool the subtraction stops being meaningful, and silently returning
    /// a near-zero would be worse than not splitting at all: [`Self::stub_decode`]
    /// is a sum of per-decode intervals, so concurrent decodes overlap each
    /// other *and* overlap source analysis, and the sum can exceed the phase's
    /// real duration. It measures decode **effort** there, not a share of wall
    /// time. So above one worker this reports the phase's wall time and leaves
    /// decode to be read on its own terms.
    pub fn file_analysis(&self) -> std::time::Duration {
        if self.jobs > 1 {
            return self.analysis;
        }
        self.analysis.saturating_sub(self.stub_decode)
    }
}

/// Size of the source the check actually analyzed, for throughput reporting.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceStats {
    /// Files interned into the Salsa workspace.
    pub files: usize,
    /// Lines across those files, counted as `\n` plus a final unterminated
    /// line — an empty file counts zero.
    pub lines: usize,
    /// Bytes of source text across those files.
    pub bytes: usize,
    /// Classpath jars registered for the run — the JDK image, the Kotlin
    /// stdlib, and every dependency jar named by the project model.
    pub jars: usize,
    /// Total on-disk size of those jars, for the jars that could be stat'd.
    pub jar_bytes: u64,
}

impl SourceStats {
    /// Lines analyzed per second over `elapsed`; zero for a zero duration.
    pub fn lines_per_second(&self, elapsed: std::time::Duration) -> f64 {
        let secs = elapsed.as_secs_f64();
        if secs <= 0.0 {
            return 0.0;
        }
        self.lines as f64 / secs
    }
}

/// What one file cost to analyze.
///
/// Whole-project throughput cannot distinguish *why* a project is slow. Two
/// projects can analyze at the same lines per second for opposite reasons: one
/// where a handful of large bodies dominate, and one where cost is spread
/// evenly across many files by a term that grows with project size. The shape
/// of this distribution separates them.
#[derive(Clone, Debug)]
pub struct FileTiming {
    /// Absolute path to the source file.
    pub path: PathBuf,
    /// Lines in the file.
    pub lines: usize,
    /// Function bodies lowered from it — the unit body-level parallelism
    /// (see the parallel-analysis plan, D4) would schedule.
    pub bodies: usize,
    /// Wall time spent in the diagnostic query for this file. Salsa memoizes
    /// across files, so a shared dependency's cost is charged to whichever
    /// file forced it first.
    pub wall: std::time::Duration,
}

/// Result of a single-pass `vlie check` run.
pub struct CheckOutcome {
    /// Number of source files interned into the Salsa workspace.
    pub files_indexed: usize,
    /// All diagnostics produced, grouped by file.
    pub diagnostics: Vec<FileDiagnostic>,
    /// The text source of files with unsaved editor buffers.
    pub text_sources: Vec<(PathBuf, vlie_lsp::session::TextSource)>,
    /// Per-phase wall-clock breakdown of the run.
    pub timings: CheckTimings,
    /// Size of the analyzed source.
    pub stats: SourceStats,
    /// What each analyzed file cost, in the order the files were given: the
    /// waves run in cost order, and this follows the caller's.
    pub file_timings: Vec<FileTiming>,
    /// Worker count the run used.
    pub jobs: vlie_analysis::Jobs,
    /// Which surface decided [`Self::jobs`]. Reported so a slow CI run explains
    /// itself from its own log rather than from a re-run.
    pub jobs_source: vlie_analysis::JobsSource,
    /// The work each phase counted over the whole run, as project totals
    /// (REQ-3912).
    pub work: Vec<WorkCount>,
    /// How many times each diagnostic's check ran over the whole run, for
    /// every descriptor whose check ran at least once (REQ-3916).
    pub checks: Vec<(vlie_common::DiagnosticKind, u64)>,
    /// What Salsa's memos hold once analysis ends, when the caller asked for
    /// it (REQ-3914).
    pub memos: Option<vlie_salsa::MemoUsage>,
    /// Toolchain, dependency-archive and extension warnings recorded while
    /// loading the project.
    pub warnings: Vec<String>,
    /// Workspace extension directories skipped because trust is absent.
    pub skipped_extensions: Vec<PathBuf>,
    /// What a scoped check selected, or why it fell back to the whole workspace.
    pub scope_report: Option<CheckScopeReport>,
    /// Effective baseline matcher from `--baseline` or `[lint].baseline`.
    pub baseline: Option<Arc<vlie_workspace::Baseline>>,
}

/// What a caller wants measured beyond the diagnostics of a check.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// Walk Salsa's memo tables once analysis ends and report their size.
    pub memos: bool,
}

/// Every descriptor's check-execution count, in descriptor order, for the
/// difference across a run.
fn check_snapshot() -> Vec<u64> {
    vlie_common::DiagnosticKind::ALL
        .iter()
        .map(|&kind| vlie_common::counters::check_executions(kind))
        .collect()
}

/// The checks that ran between two [`check_snapshot`]s, with their counts.
fn checks_since(before: &[u64]) -> Vec<(vlie_common::DiagnosticKind, u64)> {
    vlie_common::DiagnosticKind::ALL
        .iter()
        .zip(before)
        .map(|(&kind, &base)| {
            let now = vlie_common::counters::check_executions(kind);
            (kind, now.saturating_sub(base))
        })
        .filter(|&(_, count)| count > 0)
        .collect()
}

/// The source files `ids` name.
fn sources(db: &VlieDatabase, ids: &[FileId]) -> Vec<vlie_salsa::SourceFile> {
    ids.iter().filter_map(|&id| db.lookup_file(id)).collect()
}

#[cfg(test)]
thread_local! {
    static TEST_WORKSPACE_CACHE: tempfile::TempDir = tempfile::tempdir().expect("workspace test cache");
}

/// The workspace's persistent store, unless `VLIE_STORE=0` turns it off for
/// a measurement of the cold path.
pub fn open_store(project_root: &Path, model_fingerprint: u64) -> Option<Arc<CheckoutStore>> {
    if std::env::var("VLIE_STORE").as_deref() == Ok("0") {
        return None;
    }
    #[cfg(test)]
    let cache = TEST_WORKSPACE_CACHE.with(|cache| cache.path().to_path_buf());
    #[cfg(not(test))]
    let cache = vlie_common::user_cache_dir();
    vlie_def::persist::open_workspace_store_for_model_in(
        project_root,
        &cache,
        model_fingerprint,
        &vlie_service::workspace_indexes(),
    )
}

/// Background item-tree persistence handle that joins cleanly on drop so the
/// sibling workspace store finishes writing before daemon exit or reload.
#[derive(Default)]
struct PendingPersist(Option<std::thread::JoinHandle<()>>);

impl PendingPersist {
    fn join(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = handle.join();
        }
    }

    fn set(&mut self, handle: Option<std::thread::JoinHandle<()>>) {
        self.join();
        self.0 = handle;
    }
}

impl Drop for PendingPersist {
    fn drop(&mut self) {
        self.join();
    }
}

/// A project bootstrapped and configured, with its shared queries warm.
struct Loaded {
    db: VlieDatabase,
    vfs: Vfs,
    project_root: PathBuf,
    model_fingerprint: u64,
    source_roots: Vec<PathBuf>,
    layout: vlie_workspace::SourceLayout,
    working_set: vlie_workspace::WorkingSet,
    missing_archives: Vec<PathBuf>,
    files_indexed: Vec<FileId>,
    /// Root-relative generated-source directories retained for sibling-base
    /// refreshes after post-bootstrap disk updates.
    generated_roots_rel: Vec<PathBuf>,
    /// True until the initial post-attach item-tree persistence has run.
    delta_attached: bool,
    config: DiagnosticsConfig,
    jobs: vlie_analysis::Jobs,
    jobs_source: vlie_analysis::JobsSource,
    /// The workspace store the item trees came from, and go back to.
    store: Option<Arc<CheckoutStore>>,
    /// Background item-tree persistence spawned after a large delta attach so
    /// the first answer does not wait on LMDB writes while still warming the
    /// sibling's store before daemon exit or the next check.
    pending_persist: PendingPersist,
    /// Toolchain and extension warnings collected during project load.
    warnings: Vec<String>,
    skipped_extensions: Vec<PathBuf>,
    /// The budgets of a script run.
    starlark: vlie_project::StarlarkSection,
    /// The memo caps the pool runs with, which a rebuilt database takes too.
    memo_budget: vlie_common::MemoBudget,
    /// The user's diet-tree cap (REQ-9897).
    diet_trees: Option<usize>,
    /// The classpath prefetch, still running. Whoever holds it decides whether
    /// to wait for it; dropping it cancels what it has not claimed yet.
    prefetch: Option<vlie_stubs::Prefetch>,
}

/// How much more weight a byte of classpath archive carries than a byte of
/// analyzed source when deciding whether to wait for the classpath prefetch.
///
/// Decoding costs roughly this many times more per byte than analysis, so
/// analysis hides the decode of an archive only when the source it analyzes is
/// at least `1 / PREFETCH_ARCHIVE_WEIGHT` of the archive bytes. The two scale
/// with the worker count alike, so it cancels out of the comparison.
const PREFETCH_ARCHIVE_WEIGHT: u64 = 8;

/// What the check waits for before it starts analyzing.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PrefetchPolicy {
    /// Wait for the classpath prefetch: the decode is a small share of the
    /// run and waiting attributes it to the classpath rather than analysis.
    Join,
    /// Let the prefetch run beside analysis, which asks for the archives it
    /// needs.
    Background,
}

impl PrefetchPolicy {
    /// Join only when the analyzed source plainly dominates the classpath.
    ///
    /// Archive count says nothing about decode cost (it spans 380x per jar),
    /// so this compares bytes: `analyzed_bytes` of source against
    /// `classpath_bytes` of archives, weighted by [`PREFETCH_ARCHIVE_WEIGHT`].
    /// A single-file check never joins, and neither does a check with no
    /// classpath bytes, which has nothing to wait for.
    fn decide(single_file: bool, analyzed_bytes: u64, classpath_bytes: u64) -> Self {
        let covers = analyzed_bytes.saturating_mul(PREFETCH_ARCHIVE_WEIGHT) >= classpath_bytes;
        if single_file || classpath_bytes == 0 || !covers {
            Self::Background
        } else {
            Self::Join
        }
    }
}

/// Run `analyze` once `prefetch` is joined, or beside it, as `policy` says,
/// and return how long the join waited, if there was one.
///
/// Dropping a [`vlie_stubs::Prefetch`] cancels its queue, so an unjoined one
/// is held until `analyze` returns and only then dropped.
fn analyze_beside_prefetch<T>(
    prefetch: Option<vlie_stubs::Prefetch>,
    policy: PrefetchPolicy,
    analyze: impl FnOnce() -> T,
) -> (T, Option<std::time::Duration>) {
    match prefetch {
        Some(prefetch) if policy == PrefetchPolicy::Join => {
            let waiting = std::time::Instant::now();
            prefetch.join();
            let waited = waiting.elapsed();
            (analyze(), Some(waited))
        }
        running => {
            let out = analyze();
            drop(running);
            (out, None)
        }
    }
}

/// Size every LRU-bounded query for `budget`, with the user's diet-tree cap
/// `diet_trees` over the pool-derived one, because it is the user's memory
/// bound for closed files (REQ-9897).
fn size_memos(db: &mut VlieDatabase, budget: vlie_common::MemoBudget, diet_trees: Option<usize>) {
    vlie_analysis::set_memo_capacity(db, budget);
    if let Some(trees) = diet_trees {
        vlie_parser::queries::set_diet_capacity(db, trees);
    }
}

/// How long each step of [`load`] took.
#[derive(Default)]
struct LoadTimings {
    workspace_bootstrap: std::time::Duration,
    classpath_bootstrap: std::time::Duration,
    shared_warmup: std::time::Duration,
}

/// Sharing metadata produced by [`load_with_sharing`] when a daemon interner
/// is active.
pub(crate) struct LoadedSharing {
    pub(crate) repo_group: vlie_workspace::RepoGroupId,
    pub(crate) sibling_base: Arc<vlie_workspace::SiblingBase>,
    pub(crate) retention: vlie_workspace::SessionRetention,
    pub(crate) delta_files: Option<usize>,
}

/// Bootstrap a workspace and classpath at `project_dir`, load its
/// configuration (ignoring `[lint].baseline`), and warm the workspace-wide
/// queries, so analysis can start.
fn load(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    min_severity: Option<Severity>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), vlie_project::ConfigError> {
    load_with_baseline(
        project_dir,
        config_path,
        jobs_flag,
        min_severity,
        BaselineLoad::Ignore,
        on_warning,
    )
    .map_err(|error| match error {
        LoadConfigError::Config(error) => error,
        LoadConfigError::Baseline(error) => {
            unreachable!("BaselineLoad::Ignore never loads a baseline: {error}")
        }
    })
}

/// Options controlling `.vlie.toml`, worker count, severity floor, and
/// baseline loading for a workspace load.
#[derive(Clone, Default)]
pub(crate) struct LoadOptions<'a> {
    pub(crate) config_path: Option<&'a Path>,
    pub(crate) jobs_flag: Option<usize>,
    pub(crate) min_severity: Option<Severity>,
    pub(crate) baseline_load: BaselineLoad,
}

/// [`load`], also loading or overriding `[lint].baseline` according to
/// `baseline_load`.
fn load_with_baseline(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    min_severity: Option<Severity>,
    baseline_load: BaselineLoad,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), LoadConfigError> {
    let (loaded, timings, _) = load_with_sharing(
        project_dir,
        LoadOptions {
            config_path,
            jobs_flag,
            min_severity,
            baseline_load,
        },
        Sources::Project,
        None,
        on_warning,
    )?;
    Ok((loaded, timings))
}

/// Which source files a load reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sources {
    /// Every source file of the project.
    Project,
    /// None: only the classpath and configuration are loaded.
    Unread,
}

/// [`load`], optionally sharing unchanged texts, item trees, and word filters
/// with sibling worktrees in the same `(TenantId, RepoGroupId)`.
pub(crate) fn load_with_sharing(
    project_dir: &Path,
    options: LoadOptions<'_>,
    sources_read: Sources,
    sharing: Option<&SharingContext>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings, Option<LoadedSharing>), LoadConfigError> {
    let LoadOptions {
        config_path,
        jobs_flag,
        min_severity,
        baseline_load,
    } = options;
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    // Canonicalized to match how the VFS stores each indexed file's path
    // (`bootstrap_workspace`), so relativizing against it (REQ-3217) strips
    // the whole prefix rather than leaving a `../` trail from a relative
    // `project_dir` that disagrees with the canonical form.
    let project_root = project_dir
        .canonicalize()
        .unwrap_or_else(|_| project_dir.to_path_buf());

    let started = std::time::Instant::now();
    // A load that reads no source has none to share with or take from a sibling.
    let sharing = sharing.filter(|_| sources_read == Sources::Project);
    let (report, loaded_sharing, uncached_files) = if let Some(sharing) = sharing {
        let repo_group = vlie_workspace::repo_group_id(&project_root);
        let partition = vlie_workspace::InternerPartition::new(sharing.tenant, repo_group);
        let attached = match (sharing.find_sibling)(partition, &project_root) {
            Some(base) => vlie_workspace::attach_sibling_workspace(
                &mut db,
                &mut vfs,
                &base,
                &project_root,
                &sharing.interner,
                partition,
            ),
            None => vlie_workspace::bootstrap_workspace_interned(
                &mut db,
                &mut vfs,
                &project_root,
                &sharing.interner,
                partition,
            ),
        };
        let state = LoadedSharing {
            repo_group,
            sibling_base: attached.sibling_base,
            retention: attached.retention,
            delta_files: attached.delta_files,
        };
        (
            attached.bootstrap,
            Some(state),
            Some(attached.uncached_files),
        )
    } else {
        let bootstrap = match sources_read {
            Sources::Project => vlie_workspace::bootstrap_workspace,
            Sources::Unread => vlie_workspace::bootstrap_without_sources,
        };
        (bootstrap(&mut db, &mut vfs, &project_root), None, None)
    };
    let delta_attached = loaded_sharing
        .as_ref()
        .is_some_and(|state| state.delta_files.is_some());
    let generated_roots_rel = loaded_sharing
        .as_ref()
        .map(|state| state.sibling_base.generated_roots_rel().to_vec())
        .unwrap_or_default();
    let mut warnings = Vec::new();
    record_model_warning(&report, &mut warnings, on_warning);
    // A warm store gives each unchanged file its item tree without a parse
    // (REQ-9895); the results are the same either way (REQ-8304). When a
    // sibling already supplied in-memory item trees via the interner, probe
    // only files whose shared entry lacks a cached item tree.
    let store = match sources_read {
        Sources::Project => open_store(&project_root, report.model_fingerprint),
        Sources::Unread => None,
    };
    if let Some(store) = &store {
        let indexed = sources(&db, &report.files_indexed);
        let declaration_indexes = [
            vlie_def::persist::erased::<vlie_def::persist::ItemTreeIndex>(),
            vlie_def::persist::erased::<vlie_def::persist::TypeIndexPersist>(),
        ];
        // Before the probe, so no sibling reclaims what this run is about to
        // read, and a cancelled run has recorded its files too.
        store.hold_files(&db, &indexed);
        let uncached = match &uncached_files {
            Some(ids) => sources(&db, ids),
            None => indexed,
        };
        if !uncached.is_empty() {
            vlie_def::persist::load(&mut db, store, &uncached, &declaration_indexes);
        }
    }
    let workspace_bootstrap = started.elapsed();
    let (loaded, timings) = finish_load(
        db,
        vfs,
        LoadContext {
            project_dir,
            project_root,
            config_path,
            jobs_flag,
            min_severity,
            baseline_load,
        },
        LoadBootstrap {
            report,
            warnings,
            workspace_bootstrap,
            store,
            generated_roots_rel,
            delta_attached,
            uncached_files,
        },
        on_warning,
    )?;
    Ok((loaded, timings, loaded_sharing))
}

/// Request-level configuration for [`finish_load`].
struct LoadContext<'a> {
    project_dir: &'a Path,
    project_root: PathBuf,
    config_path: Option<&'a Path>,
    jobs_flag: Option<usize>,
    min_severity: Option<Severity>,
    baseline_load: BaselineLoad,
}

/// Inputs produced by workspace bootstrap before shared classpath, config, and
/// warm-up initialization in [`finish_load`].
struct LoadBootstrap {
    report: vlie_workspace::BootstrapReport,
    warnings: Vec<String>,
    workspace_bootstrap: std::time::Duration,
    store: Option<Arc<CheckoutStore>>,
    generated_roots_rel: Vec<PathBuf>,
    delta_attached: bool,
    uncached_files: Option<Vec<FileId>>,
}

/// Shared post-bootstrap initialization for [`load_with_sharing`] and
/// [`load_ref_overlay`]: classpath wiring, `.vlie.toml` configuration, memo
/// sizing, archive prefetch, and shared query warm-up.
fn finish_load(
    mut db: VlieDatabase,
    vfs: Vfs,
    context: LoadContext<'_>,
    bootstrap: LoadBootstrap,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), LoadConfigError> {
    let LoadContext {
        project_dir,
        project_root,
        config_path,
        jobs_flag,
        min_severity,
        baseline_load,
    } = context;
    let LoadBootstrap {
        report,
        mut warnings,
        workspace_bootstrap,
        store,
        generated_roots_rel,
        delta_attached,
        uncached_files,
    } = bootstrap;

    let started = std::time::Instant::now();
    let scanned = vlie_workspace::bootstrap_classpath(&mut db, &project_root);
    let classpath_bootstrap = started.elapsed();
    record_classpath_warnings(&scanned, &mut warnings, on_warning);
    let missing_archives = scanned
        .iter()
        .filter_map(|warning| match warning {
            vlie_workspace::ClasspathWarning::UnresolvedArchive(
                vlie_project::UnresolvedArchive::NotFound { path }
                | vlie_project::UnresolvedArchive::Unreadable { path, .. },
            ) => Some(path.clone()),
            _ => None,
        })
        .collect();

    let CheckConfiguration {
        diagnostics: config,
        analysis: analysis_settings,
        starlark,
        skipped_extensions,
    } = load_diagnostics_config(
        &mut db,
        project_dir,
        config_path,
        min_severity,
        baseline_load,
        &mut warnings,
        on_warning,
    )?;
    let (jobs, jobs_source) = vlie_analysis::resolve_jobs(jobs_flag, analysis_settings.jobs);
    // Size the memo caps for the pool that is about to run. `MemoBudget::Pool`
    // sets a query's capacity only where the pool's threads times the query's
    // per-worker allowance pass its declared `lru`, times `memo_scale`: up to
    // 16 threads at the default scale every query keeps its declared size, so
    // nothing is set, and past 16 threads or with `memo_scale` above 1 the
    // caps widen (`vlie_common::MemoBudget` records the measurement behind it).
    let (threads, scale) = (
        jobs.threads(),
        analysis_settings
            .memo_scale
            .unwrap_or(vlie_common::config_defaults::MEMO_SCALE),
    );
    let memo_budget = vlie_common::MemoBudget::Pool { threads, scale };
    size_memos(&mut db, memo_budget, analysis_settings.diet_trees);

    // Warm the classpath indexes on a small I/O pool while the rest of startup
    // runs. Starting early costs nothing, and the demand path is unchanged, so
    // there is nothing to get wrong either: an archive the prefetch has not
    // reached is built on demand, and one it is midway through is waited on
    // rather than built twice.
    //
    // Classpath order is priority order: the JDK image and the Kotlin stdlib are
    // pushed first by `bootstrap_classpath` and are needed by essentially every
    // file, while a test-scope jar may never be touched.
    let prefetch = db.classpath().map(|classpath| {
        let archives = classpath.jars(&db).to_vec();
        vlie_stubs::prefetch_archives(archives, jobs.threads())
    });

    // Warm the workspace-wide shared queries before anything is measured or
    // scheduled.
    let started = std::time::Instant::now();
    if delta_attached {
        // Unchanged files already hold their ItemTrees in the daemon interner;
        // parse only the delta files before warming shared queries.
        if let Some(ids) = &uncached_files {
            for &id in ids {
                vlie_common::cancellation::checkpoint();
                if let Some(file) = db.lookup_file(id) {
                    vlie_def::queries::item_tree(&db, file);
                }
            }
        }
    } else {
        let (full_waves, _) = report.files_indexed.as_chunks::<{ Waves::CHECK_SIZE }>();
        for wave in full_waves {
            let mut parsed_any = false;
            for &id in wave {
                vlie_common::cancellation::checkpoint();
                if let Some(file) = db.lookup_file(id) {
                    if !has_cached_item_tree(&db, file) {
                        parsed_any = true;
                    }
                    vlie_def::queries::item_tree(&db, file);
                }
            }
            if parsed_any {
                sweep_wave(&mut db);
            }
        }
    }
    warm_shared_queries(&mut db);
    if delta_attached {
        vlie_common::memory::purge();
    }
    let shared_warmup = started.elapsed();

    Ok((
        Loaded {
            db,
            vfs,
            project_root,
            model_fingerprint: report.model_fingerprint,
            source_roots: report.source_roots,
            layout: report.layout,
            working_set: report.working_set,
            missing_archives,
            files_indexed: report.files_indexed,
            generated_roots_rel,
            delta_attached,
            config,
            jobs,
            jobs_source,
            store,
            pending_persist: PendingPersist::default(),
            warnings,
            skipped_extensions,
            starlark,
            memo_budget,
            diet_trees: analysis_settings.diet_trees,
            prefetch,
        },
        LoadTimings {
            workspace_bootstrap,
            classpath_bootstrap,
            shared_warmup,
        },
    ))
}

/// Load a second, read-only workspace view for Git ref `reference`, sharing
/// unchanged working-tree texts when `working_tree` is available and never
/// opening or writing the persistent store.
fn load_ref_overlay(
    project_dir: &Path,
    options: LoadOptions<'_>,
    reference: &str,
    working_tree: Option<&vlie_workspace::WorkingTreeSnapshot>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), CheckError> {
    let LoadOptions {
        config_path,
        jobs_flag,
        min_severity,
        baseline_load,
    } = options;
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let project_root = project_dir
        .canonicalize()
        .unwrap_or_else(|_| project_dir.to_path_buf());

    let started = std::time::Instant::now();
    let overlay = vlie_workspace::bootstrap_ref_overlay(
        &mut db,
        &mut vfs,
        &project_root,
        reference,
        working_tree,
    )?;
    let report = overlay.bootstrap;
    let mut warnings = Vec::new();
    record_model_warning(&report, &mut warnings, on_warning);
    let workspace_bootstrap = started.elapsed();

    finish_load(
        db,
        vfs,
        LoadContext {
            project_dir,
            project_root,
            config_path,
            jobs_flag,
            min_severity,
            baseline_load,
        },
        LoadBootstrap {
            report,
            warnings,
            workspace_bootstrap,
            // Ref overlays never write the store's path-sensitive tables.
            store: None,
            generated_roots_rel: Vec::new(),
            delta_attached: false,
            uncached_files: None,
        },
        on_warning,
    )
    .map_err(CheckError::from)
}

/// [`load_ref_overlay`] for `call`, given up with
/// [`vlie_analysis::DriverError::Cancelled`] once `call` is cancelled.
fn load_ref_overlay_until(
    call: &Arc<CallCancellation>,
    project_dir: &Path,
    config_path: Option<&Path>,
    reference: &str,
    on_warning: &mut dyn FnMut(&str),
) -> Result<Loaded, CheckError> {
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call.scoped(|| {
            vlie_common::cancellation::checkpoint();
            load_ref_overlay(
                project_dir,
                LoadOptions {
                    config_path,
                    jobs_flag: None,
                    min_severity: None,
                    baseline_load: BaselineLoad::Ignore,
                },
                reference,
                None,
                on_warning,
            )
        })
    }));
    let (mut loaded, _) = match loaded {
        Ok(loaded) => loaded?,
        Err(payload) if call.is_cancelled() && is_interruption(payload.as_ref()) => {
            return Err(vlie_analysis::DriverError::Cancelled.into());
        }
        Err(payload) => std::panic::resume_unwind(payload),
    };
    loaded.db.set_call(None);
    if call.finish() {
        return Err(vlie_analysis::DriverError::Cancelled.into());
    }
    Ok(loaded)
}

fn has_cached_item_tree(db: &VlieDatabase, file: vlie_salsa::SourceFile) -> bool {
    let hash = file.content_hash(db);
    let language = file.language(db);
    file.shared(db)
        .and_then(|shared| shared.matching(hash, language).cloned())
        .is_some_and(|artifacts| artifacts.item_tree().is_some())
}

/// [`load`] for `call`, given up with [`vlie_analysis::DriverError::Cancelled`]
/// once `call` is cancelled.
///
/// An interrupted load unwinds from a query or a checkpoint and drops its
/// database, so nothing sees it half warm. Any other panic goes on.
fn load_until(
    call: &Arc<CallCancellation>,
    project_dir: &Path,
    config_path: Option<&Path>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<Loaded, CheckError> {
    // The database is the closure's own and goes with the unwind; `on_warning`
    // only delivers what was found before it.
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call.scoped(|| {
            vlie_common::cancellation::checkpoint();
            load(project_dir, config_path, None, None, on_warning)
        })
    }));
    let (mut loaded, _) = match loaded {
        Ok(loaded) => loaded?,
        Err(payload) if call.is_cancelled() && is_interruption(payload.as_ref()) => {
            return Err(vlie_analysis::DriverError::Cancelled.into());
        }
        Err(payload) => std::panic::resume_unwind(payload),
    };
    loaded.db.set_call(None);
    if call.finish() {
        return Err(vlie_analysis::DriverError::Cancelled.into());
    }
    Ok(loaded)
}

/// Whether an unwind is how a cancelled call leaves its work.
fn is_interruption(payload: &(dyn std::any::Any + Send)) -> bool {
    payload.is::<salsa::Cancelled>() || vlie_common::cancellation::is_checkpoint(payload)
}

/// Evict LRU entries and release the free pages of the completed wave.
fn sweep_wave(db: &mut VlieDatabase) {
    db.gc_sweep();
    vlie_common::memory::purge();
}

/// Force the workspace-wide queries every file's analysis reads, then drop
/// the syntax trees extracting the item trees left behind (REQ-9897).
fn warm_shared_queries(db: &mut VlieDatabase) {
    vlie_common::cancellation::checkpoint();
    vlie_analysis::warm_shared_queries(db);
    db.gc_sweep();
}

/// Count files, lines, and bytes across every interned file, plus the
/// classpath jars registered for the run.
fn source_stats(db: &VlieDatabase, file_ids: &[FileId]) -> SourceStats {
    let mut stats = SourceStats::default();
    for &file_id in file_ids {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let text = sf.content(db);
        stats.files += 1;
        stats.bytes += text.len();
        stats.lines += text.lines().count();
    }
    if let Some(classpath) = db.classpath() {
        let jars = classpath.jars(db);
        stats.jars = jars.len();
        stats.jar_bytes = jars
            .iter()
            .filter_map(|j| std::fs::metadata(&j.path).ok())
            .map(|m| m.len())
            .sum();
    }
    stats
}

/// Bootstraps a Salsa workspace at `project_dir` and runs the full diagnostic
/// catalog (every pipeline stage, via [`vlie_analysis::all_diagnostics`]) over
/// every indexed file.
///
/// `config_path` is an explicit `.vlie.toml` location (`--config`); `None`
/// searches upward from `project_dir`.
///
/// # Errors
///
/// Returns `Err` if `.vlie.toml` is present but malformed or has an invalid
/// `[lint.*]`/`[project.*]` value, source discovery cannot read a file or
/// directory, or analysis is canceled before every file is checked.
pub fn run_check(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
) -> Result<CheckOutcome, CheckError> {
    run_check_scoped(
        project_dir,
        config_path,
        jobs_flag,
        None,
        None,
        Measure::default(),
        |warning| tracing::warn!("{warning}"),
    )
}

/// [`run_check`], optionally analyzing a single file instead of the project.
///
/// `only` names one source file to analyze. The workspace is still indexed in
/// full — that is what makes the file's dependency cone resolvable, and it is
/// what an editor does on open — but analysis runs for that file alone.
///
/// This is the *time to first diagnostic* an editor user experiences: load the
/// project, open one file, wait. It is a different question from "how long does
/// checking the whole project take", and the two have different answers on
/// classpath-heavy projects, where the fixed cost dominates and analyzing one
/// file is nearly free.
///
/// `min_severity` is the least severe level reported. `Severity` orders
/// most-severe-first, so `Error` keeps only errors and `Hint` keeps
/// everything. It is part of the configuration each stage reads, so a check
/// whose diagnostic falls below it doesn't run (REQ-3915).
///
/// `measure` names the figures to take beyond the diagnostics. Each classpath
/// or extension warning discovered while loading the project is delivered
/// immediately to `on_warning` (so a later configuration error never drops it,
/// REQ-8661) and also returned in [`CheckOutcome::warnings`].
///
/// # Errors
///
/// As [`run_check`]. A `only` path that matches no indexed file analyzes
/// nothing and reports zero diagnostics rather than failing: the file may
/// legitimately be excluded from the workspace, and that is a finding, not an
/// error.
pub fn run_check_scoped(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    only: Option<&Path>,
    min_severity: Option<vlie_common::Severity>,
    measure: Measure,
    on_warning: impl FnMut(&str),
) -> Result<CheckOutcome, CheckError> {
    run_check_for_output(
        project_dir,
        config_path,
        jobs_flag,
        only.map_or(CheckScope::WorkingSet, CheckScope::File),
        min_severity,
        CheckReporting {
            strict: false,
            measure,
            format: OutputFormat::Text,
        },
        on_warning,
    )
}

/// Measurements and diagnostic output requested for a scoped check.
#[derive(Copy, Clone, Debug)]
pub struct CheckReporting {
    /// Validate structural invariants before semantic analysis.
    pub strict: bool,
    /// Measurements to collect during the check.
    pub measure: Measure,
    /// The format the caller will use for diagnostics.
    pub format: OutputFormat,
}

/// Inputs of a check issued against a retained or throwaway workspace.
#[derive(Copy, Clone, Debug)]
pub struct CheckRequest<'a> {
    /// Workspace root named by the caller.
    pub project_dir: &'a Path,
    /// Explicit configuration path, when supplied.
    pub config_path: Option<&'a Path>,
    /// Explicit worker count, when supplied.
    pub jobs_flag: Option<usize>,
    /// The files to analyze.
    pub scope: CheckScope<'a>,
    /// Least severe diagnostic to report.
    pub min_severity: Option<Severity>,
    /// Measurements and output format requested by the caller.
    pub reporting: CheckReporting,
}

/// Runs a scoped check, resolving code actions only for JSON consumers.
///
/// # Errors
/// Returns the same errors as [`run_check_scoped`].
pub fn run_check_for_output(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    scope: CheckScope<'_>,
    min_severity: Option<vlie_common::Severity>,
    reporting: CheckReporting,
    on_warning: impl FnMut(&str),
) -> Result<CheckOutcome, CheckError> {
    WorkspaceSession::default().check(
        CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        },
        on_warning,
    )
}

impl WorkspaceSession {
    /// Check dependent paths with only the edited files restored to their
    /// earlier contents.
    pub fn check_hook_baseline(
        &self,
        request: CheckRequest<'_>,
        before: &[(PathBuf, Arc<str>)],
    ) -> Option<CheckOutcome> {
        self.check_overlays(request, before, |_| {}).ok()
    }

    /// Check a Git ref through a read-only overlay without mutating the
    /// working tree, retained session state, editor overlays, or the store's
    /// path-sensitive tables.
    ///
    /// # Errors
    /// Returns a Git refusal/failure, configuration error, or analysis error.
    pub fn check_base(
        &self,
        request: CheckRequest<'_>,
        reference: &str,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let working_tree = self.working_tree_snapshot(project_dir);
        let (mut loaded, load_timings) = load_ref_overlay(
            project_dir,
            LoadOptions {
                config_path,
                jobs_flag,
                min_severity,
                baseline_load: self.baseline_load(),
            },
            reference,
            working_tree.as_ref(),
            &mut on_warning,
        )?;
        loaded.db.set_call(self.cancellation.clone());
        run_loaded_check(
            &mut loaded,
            LoadedCheckContext {
                project_dir,
                config_path,
                scope,
                reporting,
                load_timings: &load_timings,
                warm: false,
                cancellation: self.cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources: Vec::new(),
                selected: None,
            },
        )
    }

    /// Check a workspace using the analysis already held by this session.
    ///
    /// # Errors
    /// Returns a source discovery, configuration or analysis error as
    /// [`run_check_for_output`] does.
    pub fn check(
        &mut self,
        request: CheckRequest<'_>,
        on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        if !matches!(request.scope, CheckScope::Text(_)) {
            return self.check_scope(request, on_warning);
        }
        // A database that holds the text is used for this check alone: a
        // session of its own leaves this one's warm analysis as it was, also
        // when the check unwinds.
        let mut session = Self::default();
        session.cancellation.clone_from(&self.cancellation);
        session.probe = self.probe.take();
        session
            .baseline_override
            .clone_from(&self.baseline_override);
        session.check_scope(request, on_warning)
    }

    fn check_scope(
        &mut self,
        request: CheckRequest<'_>,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        let mut fallback_sources = Vec::new();
        if let Some(editor) = &self.editor {
            let mut restarts = workspace_session::editor::Restarts::default();
            let result = loop {
                match workspace_session::editor::snapshot_result(
                    self.cancellation.as_ref(),
                    |reads| self.check_editor(request, reads),
                ) {
                    Err(CheckError::Editor(error)) if restarts.allow(&error) => {}
                    result => break result,
                }
            };
            match result {
                Ok(outcome) => {
                    for warning in &outcome.warnings {
                        on_warning(warning);
                    }
                    return Ok(outcome);
                }
                Err(CheckError::Editor(error)) if error.can_fallback() => {
                    let root = Vfs::canonical_path(request.project_dir);
                    fallback_sources = editor
                        .unsaved_paths()
                        .into_iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| {
                            (
                                relativize(&path, &root),
                                vlie_lsp::session::TextSource::Disk,
                            )
                        })
                        .collect();
                }
                Err(error) => return Err(error),
            }
        }
        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;
        let sources_read = match scope {
            CheckScope::Text(text) if text.surroundings == Surroundings::Alone => Sources::Unread,
            _ => Sources::Project,
        };
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let cancellation = self.cancellation.clone();
        let probe = self.probe.take();
        let workspace_session::Prepared {
            loaded,
            timings: load_timings,
            warm,
        } = self.prepare_with_baseline(
            project_dir,
            LoadOptions {
                config_path,
                jobs_flag,
                min_severity,
                baseline_load: self.baseline_load(),
            },
            sources_read,
            &mut on_warning,
        )?;
        match probe {
            Some(vlie::cli::SessionProbe::Panic) => panic!("injected workspace check panic"),
            Some(vlie::cli::SessionProbe::Wait) => {
                on_warning("session probe entered");
                loop {
                    vlie_common::cancellation::checkpoint();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            Some(vlie::cli::SessionProbe::Drain) => {
                on_warning("session probe entered");
                let release = project_dir.join(".vlie-probe-release");
                while !release.is_file() {
                    vlie_common::cancellation::checkpoint();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            Some(vlie::cli::SessionProbe::Saturate) => {
                workspace_session::saturate_batch(
                    project_dir,
                    loaded.jobs,
                    cancellation.as_ref(),
                    &mut on_warning,
                );
            }
            None => {}
        }
        run_loaded_check(
            loaded,
            LoadedCheckContext {
                project_dir,
                config_path,
                scope,
                reporting,
                load_timings: &load_timings,
                warm,
                cancellation: cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources,
                selected: None,
            },
        )
    }
}

/// Shared execution inputs for [`run_loaded_check`].
struct LoadedCheckContext<'a> {
    project_dir: &'a Path,
    config_path: Option<&'a Path>,
    scope: CheckScope<'a>,
    reporting: CheckReporting,
    load_timings: &'a LoadTimings,
    warm: bool,
    cancellation: Option<&'a Arc<CallCancellation>>,
    work_before: &'a [WorkCount],
    checks_before: &'a [u64],
    fallback_sources: Vec<(PathBuf, vlie_lsp::session::TextSource)>,
    selected: Option<Vec<FileId>>,
}

fn ensure_complete_sources(layout: &vlie_workspace::SourceLayout) -> Result<(), CheckError> {
    match layout.unread_paths().next() {
        Some(path) => Err(CheckError::IncompleteSources(path.to_path_buf())),
        None => Ok(()),
    }
}

fn run_loaded_check(
    loaded: &mut Loaded,
    context: LoadedCheckContext<'_>,
) -> Result<CheckOutcome, CheckError> {
    ensure_complete_sources(&loaded.layout)?;
    let LoadedCheckContext {
        project_dir,
        config_path,
        scope,
        reporting,
        load_timings,
        warm,
        cancellation,
        work_before,
        checks_before,
        fallback_sources,
        selected,
    } = context;
    let CheckReporting {
        measure,
        format,
        strict,
    } = reporting;
    let Loaded {
        db,
        vfs,
        project_root,
        working_set,
        files_indexed,
        delta_attached,
        config,
        jobs,
        jobs_source,
        store,
        pending_persist,
        warnings,
        skipped_extensions,
        memo_budget,
        diet_trees,
        prefetch,
        ..
    } = loaded;
    pending_persist.join();
    let (was_delta_attached, config, jobs, jobs_source, memo_budget, diet_trees) = (
        *delta_attached,
        *config,
        *jobs,
        *jobs_source,
        *memo_budget,
        *diet_trees,
    );
    let prefetch = prefetch.take();

    // Read the decode counter across the analysis phase rather than from
    // process start: the classpath bootstrap may already have decoded (jar
    // hashing, JDK detection), and that time belongs to its own phase.
    let decode_before = vlie_stubs::stub_decode_elapsed();
    let started = std::time::Instant::now();
    // Scoping happens here rather than at indexing: the whole workspace must be
    // interned for the opened file's imports to resolve at all.
    let (analyzed, scope_report): (Vec<FileId>, Option<CheckScopeReport>) =
        if let Some(selected) = selected {
            (selected, None)
        } else {
            match scope {
                // Added after the load, so the workspace store never records it.
                CheckScope::Text(text) => (
                    vlie_workspace::add_text_file(
                        db,
                        vfs,
                        &text.path,
                        text.language,
                        Arc::clone(&text.content),
                    )
                    .into_iter()
                    .collect(),
                    None,
                ),
                other => scope::select_targets(
                    db,
                    vfs,
                    project_dir,
                    files_indexed,
                    config,
                    working_set,
                    other,
                ),
            }
        };
    if strict {
        strict::validate_files(db, vfs, project_root, &analyzed)?;
    }
    let costs = store.as_ref().and_then(|store| {
        vlie_analysis::StoreCosts::new(store.shared().clone())
            .inspect_err(|e| tracing::warn!("measured costs unavailable: {e}"))
            .ok()
    });
    let selecting = started.elapsed();
    // Decide what to wait for now that the files to analyze are known. The
    // prefetch's decode work belongs to the classpath, so waiting keeps it out
    // of the analysis phase, but a small source tree over a fat classpath, or a
    // single file, would only block on archives analysis never asks for.
    // Sizing the sources and the wait are outside the analysis time.
    let stats = source_stats(db, &analyzed);
    let policy = PrefetchPolicy::decide(
        !matches!(scope, CheckScope::WorkingSet),
        stats.bytes as u64,
        stats.jar_bytes,
    );
    let waves = Waves {
        formats: vlie_project::FormatConfigs::new(config_path)?,
        fixes: matches!(
            format,
            OutputFormat::Text | OutputFormat::Json | OutputFormat::Agent
        ),
        size: Waves::CHECK_SIZE,
        store: store.as_ref(),
        costs: costs.as_ref(),
        files: files_indexed,
        memo_budget,
        diet_trees,
        ceiling: RebuildCeiling::CHECK,
        text: match scope {
            CheckScope::Text(_) => analyzed.first().copied(),
            _ => None,
        },
        working_set,
    };
    let (analyzed_run, waited) = analyze_beside_prefetch(prefetch, policy, || {
        let started = std::time::Instant::now();
        collect_with_timings_sweeping(db, vfs, project_root, &analyzed, config, jobs, &waves)
            .map(|(diagnostics, file_timings)| (diagnostics, file_timings, started.elapsed()))
    });
    // A check wave can rebuild Salsa, replacing its input handles.
    loaded.config = db.diagnostics_config().unwrap_or(config);
    if cancellation.is_some_and(|cancellation| cancellation.is_cancelled()) {
        return Err(vlie_analysis::DriverError::Cancelled.into());
    }
    let (diagnostics, file_timings, analyzing) = analyzed_run?;
    let analysis = selecting + analyzing;
    let stub_decode = vlie_stubs::stub_decode_elapsed().saturating_sub(decode_before);
    let declaration_indexes = [
        vlie_def::persist::erased::<vlie_def::persist::ItemTreeIndex>(),
        vlie_def::persist::erased::<vlie_def::persist::TypeIndexPersist>(),
    ];
    if let Some(store) = store.as_ref() {
        if was_delta_attached && files_indexed.len() > Waves::CHECK_SIZE {
            let db_snapshot = db.clone();
            let store_clone = Arc::clone(store);
            let ids = files_indexed.clone();
            let handle = std::thread::Builder::new()
                .name("vlie-persist".to_owned())
                .spawn(move || {
                    let declaration_indexes = [
                        vlie_def::persist::erased::<vlie_def::persist::ItemTreeIndex>(),
                        vlie_def::persist::erased::<vlie_def::persist::TypeIndexPersist>(),
                    ];
                    let files = sources(&db_snapshot, &ids);
                    if let Err(e) = vlie_def::persist::persist(
                        &db_snapshot,
                        &store_clone,
                        &files,
                        &declaration_indexes,
                    ) {
                        tracing::warn!("could not persist the file indexes: {e}");
                    }
                    store_clone.hold_files(&db_snapshot, &files);
                    store_clone.reclaim_if_due();
                })
                .ok();
            pending_persist.set(handle);
        } else {
            let files = sources(db, files_indexed);
            if let Err(e) = vlie_def::persist::persist(db, store, &files, &declaration_indexes) {
                tracing::warn!("could not persist the file indexes: {e}");
            }
            // An edit since the load changed what the files hold.
            store.hold_files(db, &files);
            store.reclaim_if_due();
        }
    }
    *delta_attached = false;
    // The next check reads the stubs this one parsed (REQ-3114).
    vlie_stubs::flush_stub_cache();
    if was_delta_attached {
        db.gc_sweep();
        vlie_common::memory::purge();
    }

    let work = vlie_common::counters::delta(work_before, &vlie_analysis::counters::work_counts());
    let checks = checks_since(checks_before);
    let memos = measure.memos.then(|| vlie_salsa::memo_usage(db));

    Ok(CheckOutcome {
        files_indexed: files_indexed.len(),
        diagnostics,
        text_sources: fallback_sources,
        timings: CheckTimings {
            warm,
            workspace_bootstrap: load_timings.workspace_bootstrap,
            classpath_bootstrap: load_timings.classpath_bootstrap,
            analysis,
            stub_decode,
            shared_warmup: load_timings.shared_warmup,
            classpath_prefetch: waited.unwrap_or_default(),
            classpath_prefetch_joined: waited.is_some(),
            jobs: jobs.threads(),
        },
        jobs,
        jobs_source,
        stats,
        file_timings,
        work,
        checks,
        memos,
        warnings: warnings.clone(),
        skipped_extensions: skipped_extensions.clone(),
        scope_report,
        baseline: config.baseline(db),
    })
}

/// The working-set module selection for `project_dir` (`REQ-9907`).
///
/// Unrestricted when no project model is present, the model fails to load
/// (workspace load already warned), or `working_set` is empty.
pub(crate) fn working_set_of(project_dir: &Path) -> vlie_workspace::WorkingSet {
    match vlie_project::load_project_config(project_dir) {
        Ok(Some(model)) => vlie_workspace::WorkingSet::from_config(&model),
        _ => vlie_workspace::WorkingSet::unrestricted(),
    }
}

/// Filter `files` to those whose module is admitted by `working_set`
/// (`REQ-9907`).
pub(crate) fn in_working_set_with(
    db: &VlieDatabase,
    working_set: &vlie_workspace::WorkingSet,
    files: &[FileId],
) -> Vec<FileId> {
    if working_set.is_unrestricted() {
        return files.to_vec();
    }
    let Some(assignments) = db.module_assignments() else {
        return files.to_vec();
    };
    files
        .iter()
        .copied()
        .filter(|&file| working_set.includes_module(assignments.module_of(db, file).as_deref()))
        .collect()
}
/// The files of `files` whose module is in the project model's working set
/// (REQ-9907).
///
/// Every file stays indexed, so names resolve into modules outside the set;
/// only their bodies and diagnostics are skipped. With no working set, or no
/// project model, every file is in it. A file with no module, which only the
/// workspace root's catch-all found, belongs to no named module, so a working
/// set leaves it out. A model that doesn't load names no working set; the
/// workspace load already warned of it.
fn in_working_set(db: &VlieDatabase, project_dir: &Path, files: &[FileId]) -> Vec<FileId> {
    in_working_set_with(db, &working_set_of(project_dir), files)
}

/// Select the ordinary batch check's working set, including its severity shortcut.
fn working_set_for_check(
    db: &VlieDatabase,
    project_dir: &Path,
    files: &[FileId],
    config: DiagnosticsConfig,
) -> Vec<FileId> {
    let mut set = in_working_set(db, project_dir, files);
    // REQ-9760 strips every default-Error diagnostic on unbuilt catch-all
    // files. Under an error floor with no promoted rule, they cannot report.
    if config.min_severity(db) == Some(Severity::Error)
        && !promotes_non_error_to_error(db, config)
        && let Some(build) = db.default_build()
    {
        set.retain(|&id| build.builds(db, id));
    }
    set
}

/// Options for [`run_check_watch`].
#[derive(Clone, Debug)]
pub struct WatchOptions<'a> {
    /// Validate structural invariants on each check.
    pub strict: bool,
    /// Recorded diagnostic occurrences, restored for each watch report.
    pub baseline: Option<&'a vlie_workspace::Baseline>,
    /// Parent daemon process, when a watch runs as a worker.
    pub daemon_process: Option<u32>,
    /// Explicit `.vlie.toml` location (`--config`); `None` searches upward from
    /// the project root.
    pub config_path: Option<&'a Path>,
    /// Diagnostic output format.
    pub format: OutputFormat,
    /// Whether to emit ANSI color (consulted only by `text`).
    pub color: bool,
    /// Destination file for rendered diagnostics (`--output`); `None` writes
    /// to stdout.
    pub output_path: Option<&'a Path>,
    /// Suppress non-error status lines on stderr (`--quiet`).
    pub quiet: bool,
    /// Analysis worker threads (`--jobs`); `None` defers to `VLIE_JOBS` and
    /// `[analysis].jobs`.
    pub jobs: Option<usize>,
    /// Limits each check to this scope (`--all`, `[PATHS...]`, `--file`, or
    /// changed files + dependents by default); the workspace stays fully
    /// indexed.
    pub scope: WatchScope,
    /// Whether a build-model sync ran immediately before starting the watch.
    pub synced: bool,
    /// The least severe level reported (`--min-severity`).
    pub min_severity: Option<Severity>,
    /// The most diagnostics one batch lists (`--limit`, resolved by
    /// [`output::limit::result_limit`]); `None` lists every one.
    pub limit: Option<std::num::NonZeroUsize>,
    /// The build files changed since the last sync, when no sync brought the
    /// model up to date: the initial batch says the model is stale (REQ-1132).
    pub stale_build_files: &'a [PathBuf],
}

/// Writes one batch's rendered diagnostics to `output_path`, or to `stdout`
/// when there is none.
fn emit_watch_output(
    rendered: &str,
    output_path: Option<&Path>,
    stdout: &mut dyn std::io::Write,
) -> Result<(), WatchError> {
    match output_path {
        Some(path) => output::write_report(path, rendered).map_err(|source| WatchError::Output {
            path: path.to_path_buf(),
            source,
        }),
        None => {
            write!(stdout, "{rendered}")?;
            stdout.flush()?;
            Ok(())
        }
    }
}

/// `path` as a report names it: relative to `project_root` where it lies
/// below it.
#[must_use]
pub fn relativize(path: &Path, project_root: &Path) -> PathBuf {
    // Text read from stdin is named alone, whatever directory it is checked in.
    if path.file_name().is_some_and(|name| name == STDIN_NAME) {
        return PathBuf::from(STDIN_NAME);
    }
    path.strip_prefix(project_root)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| path.to_path_buf())
}

/// What turns a file's diagnostics into reported ones: the database and the
/// VFS that name each file, the root each path is reported relative to
/// (`REQ-3217`), and the configuration that decides each severity.
#[derive(Clone, Copy)]
struct Reporter<'a> {
    fixes: bool,
    db: &'a VlieDatabase,
    vfs: &'a Vfs,
    project_root: &'a Path,
    config: DiagnosticsConfig,
    /// Resolves the format settings that lay out a quick fix's text.
    formats: &'a vlie_project::FormatConfigs,
}

impl Reporter<'_> {
    /// Resolves display severity and locations for a driver's file report.
    fn append(&self, report: &vlie_analysis::UnitReport, out: &mut Vec<(FileId, FileDiagnostic)>) {
        if report.diagnostics.is_empty() {
            return;
        }
        let sf = report.unit;
        let file_id = sf.file_id(self.db);
        let path = relativize(self.vfs.file_path(file_id), self.project_root);
        let source = sf.content(self.db).clone();
        let language = sf.language(self.db);
        let start = out.len();
        for (diagnostic, severity) in
            vlie_service::diagnostics::report_view(self.db, report, Some(self.config))
        {
            let reported = FileDiagnostic {
                path: path.clone(),
                source: source.clone(),
                language,
                related: resolve_related(self.db, self.vfs, self.project_root, &diagnostic),
                fixes: Vec::new(),
                diagnostic,
                partial: report.partial,
                severity,
                compilations: Vec::new(),
                module: None,
            };
            out.push((file_id, reported));
        }
        let shown = &mut out[start..];
        if self.fixes && !report.partial && !report.capped && !shown.is_empty() {
            let options =
                fmt::options_or_default(self.formats, self.vfs.file_path(file_id), language);
            let fixes = output::quick_fixes(
                self.db,
                sf,
                shown.iter().map(|(_, d)| &d.diagnostic),
                &options,
            );
            for ((_, diagnostic), fixes) in shown.iter_mut().zip(fixes) {
                diagnostic.fixes = fixes;
            }
            if path == Path::new(STDIN_NAME) {
                let document = vlie_lsp::uri::from_path(self.vfs.file_path(file_id)).0;
                for (_, diagnostic) in shown {
                    name_stdin_edits(&mut diagnostic.fixes, &document);
                }
            }
        }
    }
}

/// Keys each quick fix's edits of the text read from stdin, converted for
/// `document`, the URI of the path it was checked at, by [`STDIN_NAME`]
/// (`REQ-3225`).
fn name_stdin_edits(fixes: &mut [serde_json::Value], document: &str) {
    for fix in fixes {
        if let Some(changes) = fix
            .pointer_mut("/edit/changes")
            .and_then(serde_json::Value::as_object_mut)
            && let Some(edits) = changes.remove(document)
        {
            changes.insert(STDIN_NAME.to_owned(), edits);
        }
    }
}

/// Shared collection loop for unit tests that drive [`Reporter::append`]
/// and [`render_merged_files`] with a stub per-file diagnostic query.
#[cfg(test)]
fn collect_with(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    file_ids: &[FileId],
    config: DiagnosticsConfig,
    query: impl Fn(&VlieDatabase, vlie_salsa::SourceFile) -> vlie_common::DiagnosticReport,
) -> Vec<FileDiagnostic> {
    let reporter = Reporter {
        fixes: false,
        db,
        vfs,
        project_root,
        config,
        formats: &vlie_project::FormatConfigs::default(),
    };
    let mut diagnostics = Vec::new();
    for &file_id in file_ids {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let report = query(db, sf);
        reporter.append(
            &vlie_analysis::UnitReport {
                unit: sf,
                diagnostics: report.diagnostics,
                partial: report.partial,
                capped: report.capped,
                elapsed: std::time::Duration::ZERO,
            },
            &mut diagnostics,
        );
    }
    render_merged_files(db, vfs, diagnostics)
}

/// [`collect_with`], additionally returning what each file cost.
///
/// The per-file cost is what distinguishes hypotheses that whole-project
/// throughput cannot. vavr and jackson-databind analyze at the same lines per
/// second despite vavr's files being 2.2× larger, which rules *out* body-size
/// super-linearity acting alone: vavr would have to be slower. Whether the
/// real cause is a second term that grows with project size (symbol index,
/// resolution candidate sets, `DeclProvider` lookups — jackson has 5.3× the
/// files), or generic-instantiation depth as its own axis (vavr's `Function0..8`
/// / `Tuple1..8` hierarchies), shows up in the *shape* of this distribution:
/// cost concentrated in a handful of files points at per-body cost, cost spread
/// evenly across every file points at the per-project term.
///
/// Collected unconditionally — one `Instant::now()` per file is noise against
/// millisecond-scale analysis — and reported only when asked for.
/// Run the analysis driver over `file_ids` and shape its reports into the
/// CLI's own diagnostic and timing records.
///
/// The driver owns the loop — scheduling, cancellation and per-unit cost are its
/// concerns, not the CLI's — so `vlie check`, the LSP and the MCP server cannot
/// drift apart on any of them.
/// Whether `config` promotes any diagnostic whose default severity is below
/// `Error` up to `Error`.
fn promotes_non_error_to_error(db: &VlieDatabase, config: DiagnosticsConfig) -> bool {
    config.lint_default_severity(db) == Some(Severity::Error)
        || config
            .severity_overrides(db)
            .values()
            .any(|&s| s == Severity::Error)
        || config
            .category_overrides(db)
            .values()
            .any(|&s| s == Severity::Error)
        || config
            .group_overrides(db)
            .values()
            .any(|&s| s == Some(Severity::Error))
        || config
            .path_lints(db)
            .overrides()
            .iter()
            .any(|entry| entry.levels.sets_error())
}

/// The Salsa table sizes past which a batch check rebuilds its database
/// between two waves (REQ-9897).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct RebuildCeiling {
    /// Salsa structs, interned types foremost, which Salsa never frees.
    structs: usize,
    /// Memos, the fixpoint ones foremost, which no LRU bounds.
    memos: usize,
}

impl RebuildCeiling {
    /// Allow 500,000 structs and 200,000 memos before paying to warm a new
    /// database. Interned types are numerous and small, while a memo can
    /// retain a whole analysis result. Lower limits repeat more shared
    /// work and higher limits retain more memory between waves.
    const CHECK: Self = Self {
        structs: 500_000,
        memos: 200_000,
    };

    /// Whether `usage` passes this ceiling, or twice `baseline`, what the
    /// database held right after its last rebuild, if that is higher: a
    /// workspace whose shared state alone comes near the ceiling then
    /// rebuilds once it has doubled, not after every wave.
    fn passed_by(self, usage: vlie_salsa::MemoUsage, baseline: vlie_salsa::MemoUsage) -> bool {
        usage.structs > self.structs.max(baseline.structs.saturating_mul(2))
            || usage.memos > self.memos.max(baseline.memos.saturating_mul(2))
    }
}

/// How a batch check splits its files into waves, and what it needs to give
/// memory back between them.
struct Waves<'a> {
    formats: vlie_project::FormatConfigs,
    fixes: bool,
    /// The files of one wave, at most.
    size: usize,
    /// The workspace store, which a rebuild writes the item trees to and
    /// reads them back from; with none they are kept in memory.
    store: Option<&'a Arc<CheckoutStore>>,
    /// The measured costs of earlier runs, which order the files across
    /// waves and the bodies within one, and which this run adds to. With none
    /// the order is the files' own and the bodies' expression counts.
    costs: Option<&'a vlie_analysis::StoreCosts>,
    /// Every indexed file, each of whose item trees a rebuild keeps.
    files: &'a [FileId],
    /// The memo caps a rebuilt database takes.
    memo_budget: vlie_common::MemoBudget,
    /// The user's diet-tree cap, which a rebuilt database takes.
    diet_trees: Option<usize>,
    /// When to rebuild.
    ceiling: RebuildCeiling,
    /// The file of a checked source text, which limits the compilation
    /// diagnostics to its module's and the workspace-wide ones.
    text: Option<FileId>,
    /// The active working-set module selection (`REQ-9907`).
    working_set: &'a vlie_workspace::WorkingSet,
}

impl Waves<'_> {
    /// A batch of 512 files keeps workers supplied while limiting how many
    /// files accumulate syntax trees before a sweep. Smaller waves pay for
    /// more sweeps and larger waves increase peak memory.
    const CHECK_SIZE: usize = 512;
}

/// Replace `db` with one built from its inputs, which drops every interned
/// value and fixpoint memo Salsa never evicts, keeping each file's item
/// tree through its persisted input so no file is parsed again for its
/// declarations, and warm the shared queries again. Returns the new
/// database's diagnostic configuration, which replaces the old database's
/// handle.
fn rebuild_between_waves(db: &mut VlieDatabase, waves: &Waves<'_>) -> DiagnosticsConfig {
    *db = db.rebuild_into(VlieDatabase::new());
    size_memos(db, waves.memo_budget, waves.diet_trees);
    warm_shared_queries(db);
    vlie_common::memory::purge();
    db.diagnostics_config()
        .expect("invariant: load sets the configuration and rebuild_into copies it")
}

/// The order the waves of `batch` run in, as indices into it: with `costs`,
/// the most expensive file first, so the files that dominate the run are in
/// the first waves rather than behind the last wave's barrier; without, the
/// caller's.
fn wave_order(
    db: &VlieDatabase,
    batch: &[FileId],
    costs: Option<&vlie_analysis::StoreCosts>,
) -> Vec<usize> {
    let Some(costs) = costs else {
        return (0..batch.len()).collect();
    };
    let units: Vec<vlie_salsa::SourceFile> =
        batch.iter().filter_map(|&id| db.lookup_file(id)).collect();
    vlie_analysis::order_by_cost(db, &units, costs)
}

/// Wave-batched collector for `vlie check`:
/// processes files in bounded waves so Salsa's LRU eviction (`gc_sweep`) runs
/// between waves and caps peak AST/HIR/diagnostic residency (REQ-9897), while
/// collecting completed class files per wave so `class_file_diagnostics` does
/// not re-parse evicted files at the end.
///
/// After each wave's sweep the allocator returns its free pages, and past
/// the ceiling of `waves` the database is rebuilt from its inputs before
/// the next wave (REQ-9897). Every report is owned data and every file is
/// named by its [`FileId`], which a rebuild keeps, so the run reports what
/// it would without one.
fn collect_with_timings_sweeping(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    file_ids: &[FileId],
    config: DiagnosticsConfig,
    jobs: vlie_analysis::Jobs,
    waves: &Waves<'_>,
) -> Result<(Vec<FileDiagnostic>, Vec<FileTiming>), vlie_analysis::DriverError> {
    let mut baseline = None;
    collect_with_waves(
        db,
        WaveInput {
            vfs,
            project_root,
            file_ids,
        },
        config,
        jobs,
        waves,
        |db, mut config, more| {
            sweep_wave(db);
            if more {
                let usage = vlie_salsa::memo_usage(db);
                if waves.ceiling.passed_by(usage, baseline.unwrap_or_default()) {
                    tracing::info!(
                        structs = usage.structs,
                        memos = usage.memos,
                        "rebuilding the database from its inputs between check waves"
                    );
                    if baseline.is_none() {
                        let files = sources(db, waves.files);
                        vlie_def::persist::carry_item_trees(db, waves.store, &files);
                    }
                    config = rebuild_between_waves(db, waves);
                    baseline = Some(vlie_salsa::memo_usage(db));
                }
            }
            Ok(config)
        },
    )
}

#[derive(Clone, Copy)]
struct WaveInput<'a> {
    vfs: &'a Vfs,
    project_root: &'a Path,
    file_ids: &'a [FileId],
}

/// The common diagnostic wave loop. The owner chooses how each completed
/// wave releases its memos and obtains the next revision handle.
fn collect_with_waves<E: From<vlie_analysis::DriverError>>(
    db: &mut VlieDatabase,
    input: WaveInput<'_>,
    config: DiagnosticsConfig,
    jobs: vlie_analysis::Jobs,
    waves: &Waves<'_>,
    mut next_wave: impl FnMut(
        &mut VlieDatabase,
        DiagnosticsConfig,
        bool,
    ) -> Result<DiagnosticsConfig, E>,
) -> Result<(Vec<FileDiagnostic>, Vec<FileTiming>), E> {
    let WaveInput {
        vfs,
        project_root,
        file_ids,
    } = input;
    let mut config = config;
    let mut completed = vlie_analysis::CompletedClassFiles::new();
    // Files without a source in the database are not analyzed, and each
    // analyzed file keeps its place in `file_ids`: the waves run in cost
    // order, the report is in caller order. Only ids are kept across waves,
    // since a rebuild replaces the database and every handle with it.
    let batch: Vec<FileId> = file_ids
        .iter()
        .copied()
        .filter(|&id| db.lookup_file(id).is_some())
        .collect();
    let order = wave_order(db, &batch, waves.costs);
    let mut diagnostics_of: Vec<Vec<_>> = batch.iter().map(|_| Vec::new()).collect();
    let mut timings_of: Vec<Option<FileTiming>> = batch.iter().map(|_| None).collect();
    let wave_count = batch.len().div_ceil(waves.size);

    for (number, wave) in order.chunks(waves.size).enumerate() {
        vlie_common::cancellation::checkpoint();
        let wave: Vec<(usize, FileId, vlie_salsa::SourceFile)> = wave
            .iter()
            .filter_map(|&at| db.lookup_file(batch[at]).map(|unit| (at, batch[at], unit)))
            .collect();
        let units: Vec<vlie_salsa::SourceFile> = wave.iter().map(|&(_, _, unit)| unit).collect();
        let result = match waves.costs {
            Some(costs) => vlie_analysis::diagnostics_for_costed(db, &units, jobs, costs),
            None => vlie_analysis::diagnostics_for(
                db,
                &units,
                &vlie_analysis::Schedule::LongestFirst,
                jobs,
            ),
        };
        // A canceled wave did not check its files, so the run is not clean.
        let reports = result?;
        let reporter = Reporter {
            fixes: waves.fixes,
            db,
            vfs,
            project_root,
            config,
            formats: &waves.formats,
        };
        for (report, &(at, file_id, sf)) in reports.iter().zip(&wave) {
            completed.record_report(db, report);
            timings_of[at] = Some(FileTiming {
                path: vfs.file_path(file_id).to_path_buf(),
                lines: sf.content(db).lines().count(),
                bodies: if report.partial || report.capped {
                    0
                } else {
                    vlie_hir::file_functions(db, sf).len()
                },
                wall: report.elapsed,
            });
            reporter.append(report, &mut diagnostics_of[at]);
        }
        drop(reports);
        config = next_wave(db, config, number + 1 < wave_count)?;
    }
    let diagnostics: Vec<_> = diagnostics_of.into_iter().flatten().collect();
    let timings: Vec<FileTiming> = timings_of.into_iter().flatten().collect();

    let class_file_diags = completed.into_diagnostics(db);
    let compilation = compilation_reports_with_class_files(
        db,
        project_root,
        diagnostics.iter().map(|(file, d)| (*file, d)),
        class_file_diags,
        waves.text,
        waves.working_set,
    );
    let mut diagnostics = render_merged_files(db, vfs, diagnostics);
    diagnostics.extend(compilation);
    Ok((diagnostics, timings))
}

/// The info diagnostic that the project model of `project_root` is stale
/// (REQ-1132), on the first diagnostic anchor. `changed` includes changed
/// build files or the model path for missing hashes or an older feature
/// level. `None` when no stale anchor exists or `min_severity` filters it.
pub fn stale_model_diagnostic(
    project_root: &Path,
    changed: &[PathBuf],
    min_severity: Option<Severity>,
) -> Option<FileDiagnostic> {
    let kind = DiagnosticKind::ProjectModelStale;
    let severity = kind.default_severity();
    if min_severity.is_some_and(|least| severity > least) {
        return None;
    }
    let anchor = vlie_project::stale_anchors(project_root, changed)
        .into_iter()
        .next()?;
    Some(FileDiagnostic {
        path: relativize(&anchor, project_root),
        source: Arc::from(""),
        language: Language::Java,
        diagnostic: Diagnostic::of_compilation(kind, []),
        severity,
        related: Vec::new(),
        fixes: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
    })
}

fn compilation_reports_with_class_files<'a>(
    db: &VlieDatabase,
    project_root: &Path,
    reported: impl IntoIterator<Item = (FileId, &'a FileDiagnostic)>,
    class_file_diags: Vec<vlie_analysis::CompilationDiagnostic>,
    text: Option<FileId>,
    working_set: &vlie_workspace::WorkingSet,
) -> Vec<FileDiagnostic> {
    vlie_service::diagnostics::report_compilations(
        db,
        reported
            .into_iter()
            .map(|(file, d)| (file, d.diagnostic.kind, d.severity)),
        Some(class_file_diags),
        text,
        |module, _| working_set.includes_module(module),
    )
    .into_iter()
    .map(|report| {
        let descriptor = report
            .descriptor
            .unwrap_or_else(|| project_root.join(".vlie/project.json"));
        FileDiagnostic {
            path: relativize(&descriptor, project_root),
            source: Arc::from(""),
            language: Language::Java,
            diagnostic: report.diagnostic,
            severity: report.severity,
            related: Vec::new(),
            fixes: Vec::new(),
            compilations: Vec::new(),
            partial: false,
            module: Some(
                report
                    .module
                    .map_or_else(|| "default".to_string(), |m| m.to_string()),
            ),
        }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use vlie_common::{Category, DiagnosticKind};
    use vlie_salsa::Db as _;
    use vlie_vfs::{ChangeKind, ChangePipeline, FileDurability, SourceRootId, SourceRootRegistry};

    use super::*;

    fn sample_check_timings(jobs: usize) -> CheckTimings {
        use std::time::Duration;

        CheckTimings {
            warm: false,
            workspace_bootstrap: Duration::ZERO,
            classpath_bootstrap: Duration::ZERO,
            analysis: Duration::from_secs(5),
            classpath_prefetch: Duration::ZERO,
            classpath_prefetch_joined: false,
            jobs,
            shared_warmup: Duration::ZERO,
            stub_decode: Duration::from_secs(2),
        }
    }

    #[test]
    fn file_analysis_serial_subtracts_decode_and_saturates() {
        use std::time::Duration;

        let mut timings = sample_check_timings(1);
        assert_eq!(timings.file_analysis(), Duration::from_secs(3));
        timings.stub_decode = timings.analysis;
        assert_eq!(timings.file_analysis(), Duration::ZERO);
        timings.stub_decode += Duration::from_secs(1);
        assert_eq!(timings.file_analysis(), Duration::ZERO);
    }

    #[test]
    fn file_analysis_parallel_preserves_wall_time() {
        use std::time::Duration;

        for jobs in [2, 16] {
            let mut timings = sample_check_timings(jobs);
            assert_eq!(timings.file_analysis(), timings.analysis);
            timings.stub_decode = Duration::from_secs(20);
            assert_eq!(timings.file_analysis(), timings.analysis);
            let stats = SourceStats {
                lines: 100,
                ..SourceStats::default()
            };
            assert_eq!(stats.lines_per_second(timings.file_analysis()), 20.0);
        }
    }

    #[test]
    fn cli_lsp_source_reporting_parity() {
        for count in [1, 2] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let write = |path: &str, text: &str| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            write("pom.xml", "<project/>");
            write("src/p/Helper.java", "package p; public class Helper {}\n");
            write(
                "src/q/Written.java",
                "package q; import p.Helper; class Written {}\n",
            );
            write(
                "target/generated-sources/annotations/q/Emitted.java",
                "package q; import p.Helper; class Emitted {}\n",
            );
            write(
                "target/generated-sources/annotations/q/Broken.java",
                "package q; class Broken { int field = ; }\n",
            );
            write(
                ".vlie.toml",
                &format!(
                    "[lint.rules]\n\"{}\" = \"warning\"\n",
                    DiagnosticKind::UnusedImport.code()
                ),
            );
            let roots = ["src", "target/generated-sources/annotations"];
            let compilations: Vec<_> = (0..count)
                .map(|index| {
                    serde_json::json!({
                        "name": format!("view{index}"),
                        "source_roots": roots,
                        "scopes": []
                    })
                })
                .collect();
            write(
                ".vlie/project.json",
                &serde_json::json!({
                    "version": 2, "build_system": "maven",
                    "modules": [{"id": ":app", "path": ".", "source_roots": [
                        {"path": roots[0], "kind": "source", "language": "java"},
                        {"path": roots[1], "kind": "source", "language": "java", "generated": true}
                    ], "compilations": compilations}]
                })
                .to_string(),
            );
            let (mut loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
            loaded
                .db
                .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
            let session = Session::from_loaded(loaded);
            let cli = session.diagnostics(session.files()).unwrap();
            let mut loaded = session.into_loaded();
            let db = &loaded.db;
            for path in [
                "src/q/Written.java",
                "target/generated-sources/annotations/q/Emitted.java",
                "target/generated-sources/annotations/q/Broken.java",
            ] {
                let id = loaded
                    .files_indexed
                    .iter()
                    .copied()
                    .find(|&id| loaded.vfs.file_path(id).ends_with(path))
                    .unwrap();
                let ids = loaded.vfs.ids_of(loaded.vfs.file_of(id));
                assert_eq!(ids.len(), count);
                let views: Vec<_> = ids.iter().map(|&id| db.lookup_file(id).unwrap()).collect();
                let lsp = vlie_lsp::diagnostics::file_diagnostics(
                    db,
                    &views,
                    Default::default(),
                    &vlie_lsp::server::UriMapper::default(),
                );
                let mut cli: Vec<_> = cli
                    .iter()
                    .filter(|d| d.path.ends_with(path))
                    .map(|d| (d.diagnostic.code(), format!("{:?}", d.severity)))
                    .collect();
                let mut lsp: Vec<_> = lsp
                    .sources
                    .iter()
                    .zip(&lsp.items)
                    .map(|(d, item)| {
                        assert_eq!(
                            serde_json::to_value(&item.code).unwrap(),
                            serde_json::json!(d.code())
                        );
                        (d.code(), format!("{:?}", item.severity.unwrap()))
                    })
                    .collect();
                cli.sort();
                lsp.sort();
                assert_eq!(cli, lsp, "{count} views of {path}");
                assert_eq!(
                    cli.iter().any(
                        |(code, severity)| *code == DiagnosticKind::UnusedImport.code()
                            && severity == "Warning"
                    ),
                    path.ends_with("Written.java")
                );
                if path.ends_with("Broken.java") {
                    assert!(cli.iter().any(|(_, severity)| severity == "Error"));
                }
            }
            let cp = vlie_salsa::ClasspathInput::new(&loaded.db, Vec::new().into());
            loaded.db.set_classpath(cp);
            let cli = compilation_reports_with_class_files(
                &loaded.db,
                &loaded.project_root,
                [],
                Vec::new(),
                None,
                &loaded.working_set,
            );
            let lsp = vlie_lsp::diagnostics::compilation_reports(&loaded.db, Default::default());
            let mut lsp: Vec<_> = lsp
                .iter()
                .flat_map(|(_, report)| report.sources.iter().zip(&report.items))
                .map(|(d, item)| (d.code(), format!("{:?}", item.severity.unwrap())))
                .collect();
            let mut cli: Vec<_> = cli
                .iter()
                .map(|d| (d.diagnostic.code(), format!("{:?}", d.severity)))
                .collect();
            cli.sort();
            lsp.sort();
            assert!(
                cli.iter()
                    .any(|(code, _)| *code == DiagnosticKind::MissingPlatformLibrary.code())
            );
            assert_eq!(cli, lsp, "compilation reports with {count} views");
        }
    }

    #[test]
    fn check_reports_one_missing_jdk_for_all_module_compilations() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        std::fs::write(root.join("build.gradle.kts"), "").unwrap();
        let mut modules = Vec::new();
        for module in ["one", "two"] {
            let mut roots = Vec::new();
            for (scope, class) in [("main", "Main"), ("test", "Test")] {
                let path = format!("{module}/src/{scope}/java");
                std::fs::create_dir_all(root.join(&path)).unwrap();
                std::fs::write(
                    root.join(&path).join(format!("{module}{class}.java")),
                    format!("class {module}{class} {{}}"),
                )
                .unwrap();
                roots.push(serde_json::json!({"path": path, "kind": if scope == "test" { "test" } else { "source" }, "language": "java"}));
            }
            modules.push(serde_json::json!({"id": module, "path": module, "source_roots": roots, "dependencies": []}));
        }
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            serde_json::json!({"version": 2, "build_system": "maven", "modules": modules})
                .to_string(),
        )
        .unwrap();
        let (mut loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
        let cp = vlie_salsa::ClasspathInput::new(&loaded.db, Vec::new().into());
        loaded.db.set_classpath(cp);
        assert_eq!(
            loaded
                .db
                .file_compilations()
                .unwrap()
                .by_file(&loaded.db)
                .values()
                .collect::<BTreeSet<_>>()
                .len(),
            4
        );
        let reports = compilation_reports_with_class_files(
            &loaded.db,
            &loaded.project_root,
            [],
            Vec::new(),
            None,
            &loaded.working_set,
        );
        let missing: Vec<_> = reports
            .iter()
            .filter(|report| report.diagnostic.kind == DiagnosticKind::MissingPlatformLibrary)
            .collect();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].path, Path::new("pom.xml"));
        assert!(missing[0].diagnostic.message().contains("JDK"));
        loaded
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let lsp = vlie_lsp::diagnostics::compilation_reports(&loaded.db, Default::default());
        let lsp_missing: Vec<_> = lsp
            .iter()
            .flat_map(|(_, report)| report.sources.iter().zip(&report.items))
            .filter(|(d, _)| d.kind == DiagnosticKind::MissingPlatformLibrary)
            .collect();
        assert_eq!(lsp_missing.len(), 1);
        assert_eq!(
            format!("{:?}", lsp_missing[0].1.severity.unwrap()),
            format!("{:?}", missing[0].severity)
        );
    }

    #[test]
    fn version_follows_semver() {
        let v = version();
        let parts: Vec<&str> = v.split('-').next().unwrap().split('.').collect();
        assert_eq!(parts.len(), 3, "version must have 3 numeric components");
        for part in &parts {
            part.parse::<u32>()
                .expect("version component must be numeric");
        }
    }

    #[test]
    fn run_check_indexes_files_and_reports_syntax_errors() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();
        std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();

        assert_eq!(outcome.files_indexed, 2);
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|d| d.path.ends_with("Bad.java")),
            "expected a diagnostic for the malformed file"
        );
    }

    /// A large shared index raises the next rebuild threshold independently
    /// for structs and memos (REQ-9897).
    #[test]
    fn rebuild_waits_until_usage_exceeds_both_the_ceiling_and_twice_the_baseline() {
        let ceiling = RebuildCeiling {
            structs: 100,
            memos: 50,
        };
        let usage = |structs, memos| vlie_salsa::MemoUsage {
            structs,
            memos,
            bytes: 0,
        };
        let small = usage(20, 10);
        assert!(!ceiling.passed_by(usage(99, 49), small));
        assert!(!ceiling.passed_by(usage(100, 50), small));
        assert!(ceiling.passed_by(usage(101, 49), small));
        assert!(ceiling.passed_by(usage(99, 51), small));

        let large = usage(75, 40);
        assert!(!ceiling.passed_by(usage(110, 60), large));
        assert!(!ceiling.passed_by(usage(150, 80), large));
        assert!(ceiling.passed_by(usage(151, 60), large));
        assert!(ceiling.passed_by(usage(110, 81), large));
    }

    // Isolate the allocator hook, counters and store switch from other tests.
    fn in_wave_test_process(name: &str) -> bool {
        if std::env::var_os("VLIE_WAVE_TEST").is_some() {
            return true;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!("tests::{name}"))
            .env("VLIE_WAVE_TEST", "1")
            .env("VLIE_STORE", "0")
            .status()
            .unwrap();
        assert!(status.success());
        false
    }

    fn item_trees() -> u64 {
        vlie_def::counters::snapshot()
            .into_iter()
            .find(|count| count.name == "item_trees")
            .unwrap()
            .value
    }

    /// REQ-9897: the cold index releases syntax before it reaches the
    /// last file, and the shared queries reuse the declarations.
    #[test]
    fn cold_start_sweeps_each_full_wave_of_declarations() {
        if !in_wave_test_process("cold_start_sweeps_each_full_wave_of_declarations") {
            return;
        }
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        static SWEEPS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
        static SWEEP_COUNT: AtomicUsize = AtomicUsize::new(0);
        vlie_common::memory::set_purge(|| {
            let index = SWEEP_COUNT.fetch_add(1, Ordering::Relaxed);
            SWEEPS[index].store(item_trees(), Ordering::Relaxed);
        });
        let tmp = tempfile::TempDir::new().unwrap();
        let wave = Waves::CHECK_SIZE;
        for i in 0..=2 * wave {
            std::fs::write(
                tmp.path().join(format!("C{i}.java")),
                format!("class C{i} {{}}"),
            )
            .unwrap();
        }
        let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
        assert_eq!(loaded.files_indexed.len(), 2 * wave + 1);
        assert_eq!(SWEEP_COUNT.load(Ordering::Relaxed), SWEEPS.len());
        assert_eq!(
            SWEEPS.each_ref().map(|count| count.load(Ordering::Relaxed)),
            [wave as u64, (2 * wave) as u64]
        );
        assert_eq!(item_trees(), loaded.files_indexed.len() as u64);
    }

    /// REQ-9897: rebuilding between waves preserves reports and timing
    /// attribution without extracting any item tree twice.
    #[test]
    fn a_check_rebuilt_between_waves_reports_what_an_unrebuilt_one_does() {
        if !in_wave_test_process("a_check_rebuilt_between_waves_reports_what_an_unrebuilt_one_does")
        {
            return;
        }
        // Use.java alone reads Gate, one major version past javac's.
        // Its compilation warning must survive every later wave.
        let tmp = gate_project(70, 25);
        for i in 0..5 {
            std::fs::write(
                tmp.path().join(format!("src/main/java/app/C{i}.java")),
                format!(
                    "class C{i} {{ C{i} self() {{ C{i} x = new C{i}(); return x; }} \
                     int bad() {{ return \"s\"; }} }}"
                ),
            )
            .unwrap();
        }
        struct Run {
            reported: Vec<String>,
            shape: Vec<(String, usize, usize)>,
            carried: usize,
            usage: vlie_salsa::MemoUsage,
            files: usize,
        }
        let check = |ceiling: RebuildCeiling| {
            let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
            let Loaded {
                mut db,
                vfs,
                project_root,
                working_set,
                mut files_indexed,
                config,
                jobs,
                memo_budget,
                diet_trees,
                ..
            } = loaded;
            files_indexed.sort_by_key(|&id| !vfs.file_path(id).ends_with("Use.java"));
            let waves = Waves {
                formats: vlie_project::FormatConfigs::default(),
                fixes: false,
                size: 2,
                store: None,
                costs: None,
                files: &files_indexed,
                memo_budget,
                diet_trees,
                ceiling,
                text: None,
                working_set: &working_set,
            };
            let before = item_trees();
            let (diagnostics, timings) = collect_with_timings_sweeping(
                &mut db,
                &vfs,
                &project_root,
                &files_indexed,
                config,
                jobs,
                &waves,
            )
            .unwrap();
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion),
                "lost the first wave's class-file warning"
            );
            assert_eq!(
                item_trees(),
                before,
                "the wave loop re-extracted item trees"
            );
            Run {
                reported: diagnostics
                    .iter()
                    .map(|d| {
                        format!(
                            "{} {:?} {:?} {:?} {:?}",
                            d.path.display(),
                            d.diagnostic.kind,
                            d.diagnostic.range,
                            d.diagnostic.args,
                            d.severity
                        )
                    })
                    .collect(),
                shape: timings
                    .iter()
                    .map(|t| (t.path.display().to_string(), t.lines, t.bodies))
                    .collect(),
                carried: files_indexed
                    .iter()
                    .filter_map(|&id| db.lookup_file(id))
                    .filter(|&file| file.persisted(&db).is_some())
                    .count(),
                usage: vlie_salsa::memo_usage(&mut db),
                files: files_indexed.len(),
            }
        };
        let plain = check(RebuildCeiling {
            structs: usize::MAX,
            memos: usize::MAX,
        });
        let rebuilt = check(RebuildCeiling {
            structs: 0,
            memos: 0,
        });
        assert_eq!(plain.files, 6);
        assert!(!plain.reported.is_empty(), "each file reports its return");
        assert_eq!(rebuilt.reported, plain.reported);
        assert_eq!(rebuilt.shape, plain.shape);
        assert_eq!(
            plain.carried, 0,
            "a check that never rebuilds carries nothing"
        );
        assert_eq!(
            rebuilt.carried, rebuilt.files,
            "every tree survives the rebuild"
        );
        assert!(rebuilt.usage.structs < plain.usage.structs);
        assert!(rebuilt.usage.memos < plain.usage.memos);
    }

    /// Waves run most expensive file first, and the report still follows the
    /// caller's order, with the files' costs unseen, recalled, and through a
    /// database rebuild between every wave.
    #[test]
    fn waves_run_in_cost_order_and_report_in_caller_order() {
        use vlie_analysis::CostLedger;

        let tmp = tempfile::TempDir::new().unwrap();
        // The files grow with their number, so the unseen cost order is the
        // reverse of the caller's.
        let mut texts = Vec::new();
        for i in 0..6 {
            let text = format!(
                "class C{i} {{ int bad() {{ return \"s\"; }} {} }}",
                "int pad() { return 1; } ".repeat(i * 4)
            );
            std::fs::write(tmp.path().join(format!("C{i}.java")), &text).unwrap();
            texts.push(text);
        }
        let store_dir = tempfile::TempDir::new().unwrap();
        let store = vlie_store::Store::shared(store_dir.path()).unwrap();
        let ledger = vlie_analysis::StoreCosts::new(store).unwrap();
        let rebuild_every_wave = RebuildCeiling {
            structs: 0,
            memos: 0,
        };
        let never_rebuild = RebuildCeiling {
            structs: usize::MAX,
            memos: usize::MAX,
        };
        let check = |costs: Option<&vlie_analysis::StoreCosts>, ceiling: RebuildCeiling| {
            let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
            let Loaded {
                mut db,
                vfs,
                project_root,
                working_set,
                files_indexed,
                config,
                jobs,
                memo_budget,
                diet_trees,
                ..
            } = loaded;
            let waves = Waves {
                formats: vlie_project::FormatConfigs::default(),
                fixes: false,
                size: 2,
                store: None,
                costs,
                files: &files_indexed,
                memo_budget,
                diet_trees,
                ceiling,
                text: None,
                working_set: &working_set,
            };
            let (diagnostics, timings) = collect_with_timings_sweeping(
                &mut db,
                &vfs,
                &project_root,
                &files_indexed,
                config,
                jobs,
                &waves,
            )
            .unwrap();
            let reported: Vec<String> = diagnostics
                .iter()
                .map(|d| {
                    format!(
                        "{} {:?} {:?}",
                        d.path.display(),
                        d.diagnostic.kind,
                        d.diagnostic.range
                    )
                })
                .collect();
            let paths: Vec<_> = timings.iter().map(|t| t.path.clone()).collect();
            let caller: Vec<_> = files_indexed
                .iter()
                .map(|&id| vfs.file_path(id).to_path_buf())
                .collect();
            assert_eq!(paths, caller, "timings follow the caller's order");
            (reported, paths, db, files_indexed)
        };

        let (plain, plain_paths, db, ids) = check(None, never_rebuild);
        assert_eq!(plain_paths.len(), 6);
        assert!(!plain.is_empty());
        let by_name = |i: usize| {
            ids.iter()
                .position(|&id| {
                    db.lookup_file(id).is_some() && {
                        let sf = db.lookup_file(id).unwrap();
                        sf.content(&db).as_ref() == texts[i]
                    }
                })
                .unwrap()
        };
        let (rebuilt, _, _, _) = check(None, rebuild_every_wave);
        assert_eq!(rebuilt, plain);

        // Unseen files are ordered by size, largest first.
        let expected_unseen: Vec<usize> = (0..6).rev().map(by_name).collect();
        assert_eq!(wave_order(&db, &ids, Some(&ledger)), expected_unseen);

        // Recorded costs outrank size: pin C0 the slowest and C5 the fastest.
        let costs: Vec<_> = (0..6)
            .map(|i| {
                (
                    vlie_analysis::CostKey::File(vlie_common::ContentHash::of(&texts[i])),
                    std::time::Duration::from_millis(100 - 10 * i as u64),
                )
            })
            .collect();
        ledger.record(&costs);
        let expected_recalled: Vec<usize> = (0..6).map(by_name).collect();
        assert_eq!(wave_order(&db, &ids, Some(&ledger)), expected_recalled);

        for ceiling in [never_rebuild, rebuild_every_wave] {
            let (costed, costed_paths, _, _) = check(Some(&ledger), ceiling);
            assert_eq!(costed, plain);
            assert_eq!(costed_paths, plain_paths);
        }
    }

    /// ADR-0437: a common source set two targets compile is analyzed once per
    /// target, so a class only the `jvmMain` classpath has is unresolved for
    /// `jsMain` alone, and `vlie check` reports it once, labelled `jsMain`.
    #[test]
    fn run_check_labels_a_diagnostic_only_one_target_reports() {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["commonMain", "jvmMain", "jsMain"] {
            std::fs::create_dir_all(tmp.path().join(format!("src/{dir}/java"))).unwrap();
        }
        std::fs::write(
            tmp.path().join("src/commonMain/java/Common.java"),
            "package app;\nimport com.example.Gate;\nclass Common { Gate gate; }\n",
        )
        .unwrap();
        let jar = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let root = |dir: &str| {
            format!(r#"{{"path": "src/{dir}/java", "kind": "source", "language": "java"}}"#)
        };
        let model = format!(
            r#"{{
  "version": 2,
  "build_system": "gradle",
  "modules": [{{
    "id": ":kmp",
    "source_roots": [{}, {}, {}],
    "dependencies": [{{
      "id": "fixtures", "group": "g", "artifact": "fixtures", "version": "1",
      "path": "{}", "scope": "jvm"
    }}],
    "compilations": [
      {{"name": "jvmMain", "source_roots": ["src/commonMain/java", "src/jvmMain/java"], "scopes": ["jvm"]}},
      {{"name": "jsMain", "source_roots": ["src/commonMain/java", "src/jsMain/java"], "scopes": ["js"]}}
    ]
  }}]
}}"#,
            root("commonMain"),
            root("jvmMain"),
            root("jsMain"),
            jar.display()
        );
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();

        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
        let common: Vec<&FileDiagnostic> = outcome
            .diagnostics
            .iter()
            .filter(|d| d.path.ends_with("Common.java"))
            .collect();
        let seen: Vec<(&str, &[String])> = common
            .iter()
            .map(|d| (d.diagnostic.code(), d.compilations.as_slice()))
            .collect();
        let unresolved: Vec<&FileDiagnostic> = common
            .iter()
            .copied()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::UnresolvedImport)
            .collect();
        assert_eq!(unresolved.len(), 1, "got {seen:?}");
        assert_eq!(unresolved[0].compilations, ["jsMain"]);
        assert!(
            common.iter().all(|d| d.compilations != ["jvmMain"]),
            "the jvmMain view resolves the import, got {seen:?}"
        );
    }

    /// The bytes of an empty public class `com.example.Gate` of class-file
    /// major version `major`. An unused constant as long as `major` gives
    /// each version its own size, so the stub cache, which fingerprints a
    /// class directory by its files' names, sizes and times, never serves one
    /// version's stub for another.
    fn gate_class(major: u16) -> Vec<u8> {
        let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
        bytes.extend_from_slice(&major.to_be_bytes());
        bytes.extend_from_slice(&6u16.to_be_bytes());
        let padding = "v".repeat(usize::from(major));
        for (tag, value) in [
            (7u8, None),
            (1, Some("com/example/Gate")),
            (7, None),
            (1, Some("java/lang/Object")),
            (1, Some(padding.as_str())),
        ] {
            bytes.push(tag);
            match value {
                Some(text) => {
                    bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
                    bytes.extend_from_slice(text.as_bytes());
                }
                None => {
                    let index: u16 = if bytes.len() < 20 { 2 } else { 4 };
                    bytes.extend_from_slice(&index.to_be_bytes());
                }
            }
        }
        // public super, this #1, super #3, no interfaces, fields, methods
        // or attributes.
        for word in [0x0021u16, 1, 3, 0, 0, 0, 0] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes
    }

    fn gate_project(major: u16, toolchain: u16) -> tempfile::TempDir {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(tmp.path().join("src/main/java/app")).unwrap();
        std::fs::write(
            tmp.path().join("src/main/java/app/Use.java"),
            "package app;\nimport com.example.Gate;\nclass Use { Gate gate; }\n",
        )
        .unwrap();
        let classes = tmp.path().join("deps/classes");
        std::fs::create_dir_all(classes.join("com/example")).unwrap();
        std::fs::write(classes.join("com/example/Gate.class"), gate_class(major)).unwrap();
        // A JDK home its build names, whose image Vlie needn't read: the
        // version its javac reads is the version of the JDK.
        let home = tmp.path().join(format!("jdk-{toolchain}"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{toolchain}\"\n"),
        )
        .unwrap();
        let model = format!(
            r#"{{
  "version": 2,
  "build_system": "maven",
  "modules": [{{
    "id": ":app",
    "source_roots": [{{"path": "src/main/java", "kind": "source", "language": "java"}}],
    "dependencies": [{{
      "id": "gate", "group": "g", "artifact": "gate", "version": "1",
      "path": "{}", "scope": "compile"
    }}],
    "compilations": [
      {{"name": "main", "source_roots": ["src/main/java"], "scopes": ["compile"],
        "java_source": 17, "java_home": "{}"}}
    ]
  }}]
}}"#,
            classes.display(),
            home.display()
        );
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();
        tmp
    }

    /// The unreadable-class diagnostics `vlie check` gives for a source that
    /// imports a class of major version `major`, in a compilation its build
    /// compiles with the toolchain JDK of feature version `toolchain`.
    fn gate_unreadable_on_toolchain(major: u16, toolchain: u16) -> Vec<String> {
        let tmp = gate_project(major, toolchain);
        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
        outcome
            .diagnostics
            .iter()
            .filter(|d| d.path.ends_with("Use.java"))
            .filter(|d| {
                matches!(
                    d.diagnostic.kind,
                    DiagnosticKind::ClassFileUnreadable | DiagnosticKind::UnresolvedImport
                )
            })
            .map(|d| d.diagnostic.code().to_string())
            .collect()
    }

    /// REQ-6916, REQ-6917, REQ-6956: the legacy builds of the Java corpus
    /// compile on the JDK their build runs, which accepts their source and
    /// target, so they report neither J33013 nor J33014; the same module
    /// pinned to JDK 25 reports what javac 25 rejects on its own build file.
    /// Reduced from joda-time's `pom.xml` (source and target 1.5),
    /// cglib's `cglib/pom.xml` (1.6), reactive-streams-jvm's
    /// `api/build.gradle` (`sourceCompatibility = 1.6` on Gradle 6.0.1, whose
    /// unforked compile runs on Gradle's JDK 8), and a Maven test-only module
    /// whose `test` compilation alone states level 7.
    #[test]
    fn corpus_legacy_builds_check_levels_against_their_own_compiler() {
        let jdks = tempfile::tempdir().unwrap();
        for (jdk, version) in [("8", "1.8.0_292"), ("25", "25.0.5")] {
            let home = jdks.path().join(jdk);
            std::fs::create_dir(&home).unwrap();
            std::fs::write(home.join("release"), format!("JAVA_VERSION=\"{version}\"")).unwrap();
        }
        let jdk = |version: &str| jdks.path().join(version);
        let legacy = |level: u8| {
            serde_json::json!({"java_source": level,
                               "java_compiler_args": ["-target", format!("1.{level}")]})
        };
        let pinned = |mut task: serde_json::Value, version: &str| {
            task["java_home"] = serde_json::json!(jdk(version));
            task
        };
        let none = serde_json::json!({});
        // Build system, module directory, build file, the module's compiler
        // settings, its one compilation's name and settings, and how many
        // of the two codes it reports.
        let cases = [
            // joda-time: the root module, unpinned, at 1.5.
            (
                "maven",
                ".",
                "pom.xml",
                Some(legacy(5)),
                "main",
                none.clone(),
                0,
            ),
            // cglib: a child module, unpinned, at 1.6.
            (
                "maven",
                "cglib",
                "cglib/pom.xml",
                Some(legacy(6)),
                "main",
                none,
                0,
            ),
            // reactive-streams-jvm: Gradle's JDK 8 compiles 1.6.
            (
                "gradle",
                "api",
                "api/build.gradle",
                None,
                "main",
                pinned(legacy(6), "8"),
                0,
            ),
            (
                "gradle",
                "api",
                "api/build.gradle",
                None,
                "main",
                pinned(legacy(6), "25"),
                2,
            ),
            // A test-only module with no options and no compiler at 7.
            ("maven", "it", "it/pom.xml", None, "test", legacy(7), 0),
            (
                "maven",
                "it",
                "it/pom.xml",
                None,
                "test",
                pinned(legacy(7), "25"),
                2,
            ),
        ];
        for (case, (build, path, descriptor, compiler, name, mut task, expected)) in
            cases.into_iter().enumerate()
        {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let source_root = if path == "." {
                "src".to_string()
            } else {
                format!("{path}/src")
            };
            std::fs::create_dir_all(root.join(&source_root)).unwrap();
            std::fs::write(root.join(descriptor), "").unwrap();
            std::fs::write(root.join(&source_root).join("A.java"), "class A {}").unwrap();
            task["name"] = serde_json::json!(name);
            task["source_roots"] = serde_json::json!([source_root]);
            task["scopes"] = serde_json::json!([]);
            let mut module = serde_json::json!({
                "id": format!(":m{case}"), "path": path,
                "source_roots": [{"path": source_root, "kind": "source", "language": "java"}],
                "compilations": [task]
            });
            if let Some(compiler) = compiler {
                module["compiler"] = compiler;
            }
            std::fs::create_dir(root.join(".vlie")).unwrap();
            let model =
                serde_json::json!({"version": 2, "build_system": build, "modules": [module]});
            std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
            let outcome = run_check(root, None, Some(1)).unwrap();
            let removed: Vec<_> = outcome
                .diagnostics
                .iter()
                .filter(|d| matches!(d.diagnostic.code(), "J33013" | "J33014"))
                .collect();
            assert_eq!(
                removed.len(),
                expected,
                "case {case}: {:?}",
                removed
                    .iter()
                    .map(|d| d.diagnostic.code())
                    .collect::<Vec<_>>()
            );
            for diagnostic in removed {
                assert_eq!(diagnostic.path, Path::new(descriptor), "case {case}");
            }
        }
    }

    /// Two tasks can share every flag while only one compiler rejects them.
    #[test]
    fn legacy_options_follow_the_task_compiler_and_report_on_the_relative_pom() {
        let tmp = tempfile::tempdir_in(".").unwrap();
        let root = Path::new(".").join(tmp.path().file_name().unwrap());
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(root.join("pom.xml"), "").unwrap();
        for (dir, version) in [("main", 8), ("test", 25)] {
            std::fs::create_dir(root.join(dir)).unwrap();
            std::fs::write(
                root.join(dir).join("release"),
                format!("JAVA_VERSION=\"{version}\""),
            )
            .unwrap();
            std::fs::write(
                root.join(dir).join("A.java"),
                format!("package {dir}; class A {{}}"),
            )
            .unwrap();
        }
        let home = root.canonicalize().unwrap();
        for (compiler, expected) in [(None, 0), (Some(home.join("test")), 2)] {
            let model = serde_json::json!({
                "version": 2, "build_system": "maven",
                "modules": [{"id": ":app", "path": ".",
                    "compiler": {"java_source": 7, "java_compiler_args": ["-target", "1.7"]},
                    "source_roots": [
                        {"path": "main", "kind": "source", "language": "java"},
                        {"path": "test", "kind": "test", "language": "java"}
                    ],
                    "compilations": [
                        {"name": "main", "source_roots": ["main"], "scopes": [],
                         "java_home": home.join("main")},
                        {"name": "test", "source_roots": ["test"], "scopes": [],
                         "java_home": compiler}
                    ]
                }]
            });
            std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
            let outcome = run_check(&root, None, Some(1)).unwrap();
            let errors: Vec<_> = outcome
                .diagnostics
                .iter()
                .filter(|d| matches!(d.diagnostic.code(), "J33013" | "J33014"))
                .collect();
            assert_eq!(errors.len(), expected, "compiler {compiler:?}");
            for error in errors {
                assert_eq!(error.path.as_os_str(), "pom.xml");
            }
        }
    }

    /// The Java 8 tests of httpcomponents-client import the Java 7 base
    /// class of a multi-release archive while a Java 17 compilation reads
    /// its Java 16 variant, and each compilation judges only the copy it
    /// reads: a truncated copy is J04005 (REQ-4304) and one of a version its
    /// compiler can't read J06009 (REQ-6040), for that compilation alone.
    #[test]
    fn multi_release_imports_use_the_compilations_own_class_files() {
        // The archives' inputs stay outside each workspace, which would
        // otherwise index them as sources.
        let inputs = tempfile::tempdir().unwrap();
        let build = inputs.path();
        let tool = |name: &str, args: &[&std::ffi::OsStr]| {
            std::process::Command::new(name)
                .current_dir(build)
                .args(args)
                .status()
        };
        // A release file alone would leave the Java 8 compiler reading
        // java.lang.Object from the host JDK's newer runtime image.
        std::fs::write(
            build.join("Object.java"),
            "package java.lang; public class Object {}",
        )
        .unwrap();
        let javac = tool(
            "javac",
            &["--release", "8", "-d", "runtime", "Object.java"].map(std::ffi::OsStr::new),
        );
        if javac.is_err() && std::env::var_os("CI").is_none() {
            return;
        }
        assert!(javac.unwrap().success());
        std::fs::write(build.join("manifest"), "Multi-Release: true\n\n").unwrap();
        let truncated = gate_class(51)[..8].to_vec();
        let cases = [
            (gate_class(51), gate_class(60), &[][..]),
            (
                truncated.clone(),
                gate_class(60),
                &[("legacy", "J04005")][..],
            ),
            (gate_class(51), truncated, &[("modern", "J04005")][..]),
            (gate_class(51), gate_class(70), &[("modern", "J06009")][..]),
        ];
        for (case, (base, versioned, expected)) in cases.into_iter().enumerate() {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let classes = build.join(format!("classes{case}"));
            for (prefix, bytes) in [("", base), ("META-INF/versions/16", versioned)] {
                let dir = classes.join(prefix).join("com/example");
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("Gate.class"), bytes).unwrap();
            }
            let gate = root.join("gate.jar");
            let rt = root.join("legacy/jre/lib/rt.jar");
            std::fs::create_dir_all(rt.parent().unwrap()).unwrap();
            let os = std::ffi::OsStr::new;
            for (args, contents) in [
                (
                    vec![os("cfm"), gate.as_os_str(), os("manifest")],
                    classes.as_os_str(),
                ),
                (vec![os("cf"), rt.as_os_str()], os("runtime")),
            ] {
                let args = [&args[..], &[os("-C"), contents, os(".")]].concat();
                assert!(tool("jar", &args).unwrap().success());
            }
            let mut modules = Vec::new();
            for (name, jdk, release) in [("legacy", 8, None), ("modern", 17, Some(17))] {
                let dir = root.join(name);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("release"), format!("JAVA_VERSION=\"{jdk}\"")).unwrap();
                std::fs::write(
                    dir.join("Proxy.java"),
                    format!(
                        "package {name};\nimport com.example.Gate;\nclass Proxy {{ Gate socket; }}"
                    ),
                )
                .unwrap();
                modules.push(serde_json::json!({
                    "id": name, "path": name,
                    "source_roots": [{"path": name, "kind": "source", "language": "java"}],
                    "dependencies": [{"id": "gate", "group": "g", "artifact": "gate",
                                      "version": "1", "path": gate, "scope": "compile"}],
                    "compilations": [{"name": "main", "source_roots": [name],
                                      "scopes": ["compile"], "java_source": 8,
                                      "java_release": release, "java_home": dir}]
                }));
            }
            std::fs::create_dir(root.join(".vlie")).unwrap();
            let model =
                serde_json::json!({"version": 2, "build_system": "maven", "modules": modules});
            std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
            let outcome = run_check(root, None, Some(1)).unwrap();
            assert_eq!(outcome.files_indexed, 2, "case {case}");
            let errors: BTreeSet<(String, &str)> = outcome
                .diagnostics
                .iter()
                .filter(|d| d.severity == vlie_common::Severity::Error)
                .map(|d| {
                    let module = d.path.iter().next().unwrap().to_string_lossy().into_owned();
                    (module, d.diagnostic.code())
                })
                .collect();
            let expected: BTreeSet<(String, &str)> = expected
                .iter()
                .map(|&(module, code)| (module.to_string(), code))
                .collect();
            assert_eq!(errors, expected, "case {case}");
        }
    }

    /// REQ-9472: a compilation its build compiles with JDK 27's javac reads
    /// class files up to major version 71 and one past it, as that javac
    /// does, and still can't read one above.
    #[test]
    fn a_toolchain_jdk_reads_its_own_class_file_versions() {
        assert_eq!(gate_unreadable_on_toolchain(71, 27), Vec::<String>::new());
        assert_eq!(gate_unreadable_on_toolchain(72, 27), Vec::<String>::new());
        assert_eq!(gate_unreadable_on_toolchain(73, 27), ["J06009", "J06009"]);
    }

    /// BUG-1011 / REQ-9472: a compilation on an older toolchain JDK with
    /// `--release 8` reads JDK classes from the detected JDK's `ct.sym`
    /// without rejecting their host-JDK header version as `J06009` or
    /// warning `J33045`, while still rejecting a dependency class file
    /// newer than the toolchain's javac reads.
    #[test]
    fn older_toolchain_reads_ct_sym_release_without_version_rejection() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(tmp.path().join("src/main/java/app")).unwrap();
        std::fs::write(
            tmp.path().join("src/main/java/app/Use.java"),
            "package app;\nimport com.example.Gate;\nclass Use {\n    String name = \"ok\";\n    Gate gate;\n}\n",
        )
        .unwrap();
        let home = tmp.path().join("jdk-11");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("release"), "JAVA_VERSION=\"11.0.28\"\n").unwrap();

        let check = |major: u16| -> Vec<String> {
            let classes = tmp.path().join(format!("deps-{major}/classes"));
            std::fs::create_dir_all(classes.join("com/example")).unwrap();
            std::fs::write(classes.join("com/example/Gate.class"), gate_class(major)).unwrap();
            let model = format!(
                r#"{{
  "version": 2,
  "build_system": "maven",
  "modules": [{{
    "id": ":app",
    "source_roots": [{{"path": "src/main/java", "kind": "source", "language": "java"}}],
    "dependencies": [{{
      "id": "gate", "group": "g", "artifact": "gate", "version": "1",
      "path": "{}", "scope": "compile"
    }}],
    "compilations": [
      {{"name": "main", "source_roots": ["src/main/java"], "scopes": ["compile"],
        "java_release": 8, "java_home": "{}"}}
    ]
  }}]
}}"#,
                classes.display(),
                home.display()
            );
            std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
            std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();

            let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
            outcome
                .diagnostics
                .iter()
                .filter(|d| d.path.ends_with("Use.java"))
                .filter(|d| {
                    matches!(
                        d.diagnostic.kind,
                        DiagnosticKind::ClassFileUnreadable
                            | DiagnosticKind::ClassFileBigMajorVersion
                            | DiagnosticKind::UnresolvedImport
                    )
                })
                .map(|d| d.diagnostic.code().to_string())
                .collect()
        };

        // Java 8 dependency class (major 52) and `ct.sym` JDK classes both
        // read cleanly under JDK 11's javac.
        assert_eq!(check(52), Vec::<String>::new());
        // A real Java 25 dependency class (major 69) is still rejected by JDK 11's javac.
        assert_eq!(check(69), ["J06009", "J06009"]);
    }

    /// BUG-1012: a module that patches `java.base` through per-compilation
    /// `--patch-module` must receive `ModulePlacement::Patch` (no `J25016`),
    /// and a sibling module with no edge to `java.base` must resolve string
    /// literals, boxed primitives, `.class` literals, and implicit `Object`
    /// supertypes to the JDK platform types rather than leaking the patched
    /// module's `DeclOrigin::Source` `java.lang.*` declarations.
    #[test]
    fn per_compilation_patch_module_and_isolated_java_lang_identity() {
        let tmp = tempfile::TempDir::new().unwrap();
        let base_root = tmp.path().join("src/java.base/share/classes");
        let locale_root = tmp.path().join("src/jdk.localedata/share/classes");
        std::fs::create_dir_all(base_root.join("java/lang")).unwrap();
        std::fs::create_dir_all(locale_root.join("sun/text")).unwrap();
        std::fs::write(
            base_root.join("java/lang/Object.java"),
            "package java.lang;\npublic class Object {}\n",
        )
        .unwrap();
        std::fs::write(
            base_root.join("java/lang/String.java"),
            "package java.lang;\npublic final class String {}\n",
        )
        .unwrap();
        std::fs::write(
            locale_root.join("sun/text/MyBundle.java"),
            r#"package sun.text;
public class MyBundle {
    Object[][] getContents() {
        Object o = "hello";
        Integer n = 42;
        Class<?> c = MyBundle.class;
        return new Object[][] { { "k", "v" }, { o, n }, { c, this } };
    }
}
"#,
        )
        .unwrap();
        let model = serde_json::json!({
            "version": 2,
            "build_system": "openjdk",
            "module_edges_complete": true,
            "modules": [
                {
                    "id": "java.base",
                    "source_roots": [{
                        "path": base_root.display().to_string(),
                        "kind": "source",
                        "language": "java"
                    }],
                    "compilations": [{
                        "name": "main",
                        "source_roots": [base_root.display().to_string()],
                        "scopes": [],
                        "java_source": 17,
                        "java_compiler_args": [
                            "--patch-module",
                            format!("java.base={}", base_root.display())
                        ]
                    }]
                },
                {
                    "id": "jdk.localedata",
                    "source_roots": [{
                        "path": locale_root.display().to_string(),
                        "kind": "source",
                        "language": "java"
                    }],
                    "compilations": [{
                        "name": "main",
                        "source_roots": [locale_root.display().to_string()],
                        "scopes": [],
                        "java_source": 17,
                        "java_compiler_args": [
                            "--patch-module",
                            format!("jdk.localedata={}", locale_root.display())
                        ]
                    }]
                }
            ]
        });
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(
            tmp.path().join(".vlie/project.json"),
            serde_json::to_string_pretty(&model).unwrap(),
        )
        .unwrap();

        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
        let errors: Vec<(String, String)> = outcome
            .diagnostics
            .iter()
            .filter(|d| d.severity == vlie_common::Severity::Error)
            .map(|d| {
                (
                    d.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    format!("{}: {}", d.diagnostic.code(), d.diagnostic.message()),
                )
            })
            .collect();
        assert_eq!(
            errors,
            Vec::<(String, String)>::new(),
            "expected zero errors in isolated patched OpenJDK-like modules"
        );
    }

    #[test]
    fn run_check_reads_lint_rules_from_vlie_toml() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        std::fs::write(
            tmp.path().join(".vlie.toml"),
            "[project]\njava_version = 21\n",
        )
        .unwrap();

        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
        assert_eq!(outcome.files_indexed, 1);
    }

    /// A generated file reports its compilation errors always and its
    /// configurable diagnostics only where `[lint].generated` is on, as a
    /// hand-written file reports them, in the same run.
    #[test]
    fn run_check_reports_generated_files_errors_and_lints_only_on_request() {
        let tmp = tempfile::TempDir::new().unwrap();
        let write = |rel: &str, text: &str| {
            let path = tmp.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "src/p/Helper.java",
            "package p;\n\npublic class Helper {}\n",
        );
        // The two differ, as byte-identical files are one indexed file.
        let unused =
            |class: &str| format!("package q;\n\nimport p.Helper;\n\nclass {class} {{}}\n");
        write("src/q/Written.java", &unused("Written"));
        write(
            "target/generated-sources/annotations/q/Emitted.java",
            &unused("Emitted"),
        );
        write(
            "target/generated-sources/annotations/q/Broken.java",
            "package q;\n\nclass Broken {\n    int field = ;\n}\n",
        );
        let reported = |toml: &str| {
            std::fs::write(tmp.path().join(".vlie.toml"), toml).unwrap();
            let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
            let mut found: Vec<(String, Severity)> = outcome
                .diagnostics
                .iter()
                .map(|d| {
                    let file = d.path.file_stem().unwrap().to_string_lossy().into_owned();
                    (format!("{file}:{}", d.diagnostic.code()), d.severity)
                })
                .collect();
            found.sort();
            found
        };
        let unused_import = DiagnosticKind::UnusedImport.code();
        let default = reported("");
        assert!(
            default.contains(&(format!("Written:{unused_import}"), Severity::Information)),
            "{default:?}"
        );
        assert!(
            default
                .iter()
                .any(|(name, severity)| name.starts_with("Broken:") && *severity == Severity::Error),
            "a generated file's compilation error is reported: {default:?}"
        );
        assert!(
            !default.iter().any(|(name, _)| name.starts_with("Emitted:")),
            "a generated file's lint is off by default: {default:?}"
        );

        for toml in [
            "[lint]\ngenerated = false\n",
            &format!("[lint.rules]\n\"{unused_import}\" = \"warning\"\n"),
        ] {
            let found = reported(toml);
            assert!(
                !found.iter().any(|(name, _)| name.starts_with("Emitted:")),
                "{toml}"
            );
            assert!(
                found.iter().any(|(name, _)| name.starts_with("Broken:")),
                "{toml}: {found:?}"
            );
        }
        let opted_in = reported("[lint]\ngenerated = true\n");
        assert!(
            opted_in.contains(&(format!("Emitted:{unused_import}"), Severity::Information)),
            "{opted_in:?}"
        );
        assert!(opted_in.iter().any(|(name, _)| name.starts_with("Broken:")));
    }

    /// Leaves a write pending on `db`'s revision, so every query on it or a
    /// clone unwinds as canceled until all handles but the returned writer's
    /// are dropped. Join the writer after dropping them.
    fn cancel_pending_write(db: &VlieDatabase) -> std::thread::JoinHandle<()> {
        use salsa::Database;

        let mut writer_db = db.clone();
        let writer = std::thread::spawn(move || writer_db.trigger_cancellation());
        while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            db.unwind_if_revision_cancelled();
        }))
        .is_ok()
        {
            std::thread::yield_now();
        }
        writer
    }

    fn canceled_project() -> (tempfile::TempDir, Loaded) {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        let (loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_: &str| {}).unwrap();
        (tmp, loaded)
    }

    #[test]
    fn capped_file_collection_never_forces_inference() {
        let tmp = tempfile::TempDir::new().unwrap();
        let text = format!(
            "class A {{ void f() {{ {} }} int bad = true; }}",
            "int x = ; ".repeat(101)
        );
        std::fs::write(tmp.path().join("A.java"), text).unwrap();
        let (mut loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
        let logs = Arc::new(parking_lot::Mutex::new(None));
        loaded.db = loaded
            .db
            .rebuild_into(VlieDatabase::with_logs(logs.clone()));
        loaded.config = loaded.db.diagnostics_config().unwrap();
        let files = loaded.files_indexed.clone();
        let waves = Waves {
            formats: vlie_project::FormatConfigs::default(),
            fixes: false,
            size: Waves::CHECK_SIZE,
            store: None,
            costs: None,
            files: &files,
            memo_budget: loaded.memo_budget,
            diet_trees: loaded.diet_trees,
            ceiling: RebuildCeiling::CHECK,
            text: None,
            working_set: &loaded.working_set,
        };
        *logs.lock() = Some(Vec::new());
        let (findings, timings) = collect_with_timings_sweeping(
            &mut loaded.db,
            &loaded.vfs,
            &loaded.project_root,
            &files,
            loaded.config,
            loaded.jobs,
            &waves,
        )
        .unwrap();
        assert!(!findings.is_empty());
        assert!(timings.iter().all(|timing| timing.bodies == 0));
        let session = Session::from_loaded(loaded);
        let session_findings = session.diagnostics(session.files()).unwrap();
        assert!(!session_findings.is_empty());
        assert!(vlie_analysis::class_file_diagnostics(session.database()).is_empty());
        let queries = logs.lock().take().unwrap().join("\n");
        assert!(!queries.contains("inference("), "{queries}");
    }

    /// A canceled batch checked nothing, so the collector `vlie check` runs
    /// fails with the cancellation instead of returning an empty, clean
    /// result (REQ-3227).
    #[test]
    fn a_canceled_check_batch_is_an_error_not_a_clean_run() {
        let (_tmp, loaded) = canceled_project();
        let Loaded {
            mut db,
            vfs,
            project_root,
            working_set,
            files_indexed: files,
            config,
            jobs,
            memo_budget,
            diet_trees,
            ..
        } = loaded;
        let writer = cancel_pending_write(&db);
        let waves = Waves {
            formats: vlie_project::FormatConfigs::default(),
            fixes: false,
            size: Waves::CHECK_SIZE,
            store: None,
            costs: None,
            files: &files,
            memo_budget,
            diet_trees,
            ceiling: RebuildCeiling::CHECK,
            text: None,
            working_set: &working_set,
        };
        let result = collect_with_timings_sweeping(
            &mut db,
            &vfs,
            &project_root,
            &files,
            config,
            jobs,
            &waves,
        );
        drop(db);
        writer.join().unwrap();
        assert!(matches!(result, Err(vlie_analysis::DriverError::Cancelled)));
    }

    /// The session's collector fails the same way on a canceled batch.
    #[test]
    fn a_canceled_session_batch_is_an_error_not_a_clean_run() {
        let (_tmp, loaded) = canceled_project();
        let session = Session::from_loaded(loaded);
        let writer = cancel_pending_write(session.database());
        let result = session.diagnostics(session.files());
        drop(session);
        writer.join().unwrap();
        assert!(matches!(result, Err(vlie_analysis::DriverError::Cancelled)));
    }

    #[test]
    fn run_check_halts_on_malformed_vlie_toml() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        std::fs::write(tmp.path().join(".vlie.toml"), "this is not valid toml [[[").unwrap();

        let Err(err) = run_check(tmp.path(), None, Some(1)) else {
            panic!("expected run_check to fail on malformed/invalid .vlie.toml");
        };
        assert!(matches!(
            err,
            CheckError::Config(vlie_project::ConfigError::Toml { .. })
        ));
    }

    #[test]
    fn run_check_halts_on_invalid_lint_rule_setting() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        std::fs::write(
            tmp.path().join(".vlie.toml"),
            "[lint.rules]\n\"J08001\" = \"not-a-severity\"\n",
        )
        .unwrap();

        let Err(err) = run_check(tmp.path(), None, Some(1)) else {
            panic!("expected run_check to fail on malformed/invalid .vlie.toml");
        };
        assert!(matches!(
            err,
            CheckError::Config(vlie_project::ConfigError::Invalid {
                setting: vlie_project::InvalidSetting::InvalidRuleSetting { .. },
                ..
            })
        ));
    }

    #[test]
    fn one_partial_view_marks_cli_findings_and_clears_json_fixes() {
        use vlie_vfs::FileLanguage;

        let mut vfs = Vfs::new();
        let path = Path::new("/project/A.java");
        let primary = vfs.intern_file(path, FileLanguage::from_path(path));
        let secondary = vfs.add_view(primary);
        let mut db = VlieDatabase::new();
        db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let text = "import java.util.List;\n\nclass A {}\n";
        let sources = [primary, secondary].map(|id| {
            let file = vlie_salsa::SourceFile::new(
                &db,
                id,
                vlie_salsa::SourceText::from(text),
                vlie_common::ContentHash::of(text),
                Language::Java,
                "/project/A.java".into(),
            );
            db.insert_file(id, file);
            file
        });
        let config = vlie_workspace::diagnostics_config(
            &db,
            &Default::default(),
            Path::new("."),
            None,
            None,
        );
        let reporter = Reporter {
            fixes: true,
            db: &db,
            vfs: &vfs,
            project_root: Path::new("/project"),
            config,
            formats: &vlie_project::FormatConfigs::default(),
        };
        let range = rowan::TextRange::up_to(22.into());
        let mut findings = Vec::new();
        reporter.append(
            &vlie_analysis::UnitReport {
                unit: sources[0],
                diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::UnusedImport, range)]),
                partial: false,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            },
            &mut findings,
        );
        assert_eq!(
            findings[0].1.fixes.len(),
            1,
            "the complete view offers an import removal"
        );
        reporter.append(
            &vlie_analysis::UnitReport {
                unit: sources[1],
                diagnostics: Arc::from([
                    Diagnostic::new(DiagnosticKind::UnusedImport, range),
                    Diagnostic::new(DiagnosticKind::JInternalError, range),
                ]),
                partial: true,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            },
            &mut findings,
        );
        assert!(
            findings
                .iter()
                .filter(|(id, _)| *id == secondary)
                .all(|(_, d)| d.fixes.is_empty())
        );
        let findings = render_merged_files(&db, &vfs, findings);
        assert_eq!(findings.len(), 2);
        let json = output::format_json(&findings);
        for line in json.lines() {
            let item: serde_json::Value = serde_json::from_str(line).unwrap();
            assert!(
                item["message"]
                    .as_str()
                    .unwrap()
                    .ends_with("[partial analysis]")
            );
            assert_eq!(item["fixes"], serde_json::json!([]));
        }
    }

    /// [`SeverityOverrides::resolve`](vlie_common::SeverityOverrides::resolve) wiring: a category
    /// disable filters the diagnostic out of the collected results entirely, and
    /// a per-code severity override changes the resolved [`Severity`] a
    /// [`FileDiagnostic`] carries — not just in isolation (already covered by
    /// `vlie-salsa`'s own tests), but through `collect_with`, the function
    /// `run_check`/`run_check_watch` actually call.
    ///
    /// Uses `KNullableTypeMultiple` (`K12012`) as the stub diagnostic, not an
    /// `E`-coded one — only a *configurable* code can be disabled/overridden at
    /// all (see [`DiagnosticKind::configurable`]); a hard compiler error would
    /// ignore every mechanism this test exercises.
    #[test]
    fn collect_with_applies_config_disable_and_severity_override() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let file_ids = report.files_indexed;

        // A stub stage query, so the test is independent of what actually
        // triggers KNullableTypeMultiple in real inference.
        let stub_query =
            |_db: &VlieDatabase, _sf: vlie_salsa::SourceFile| vlie_common::DiagnosticReport {
                diagnostics: Arc::from([Diagnostic::new(
                    DiagnosticKind::KNullableTypeMultiple,
                    rowan::TextRange::new(0.into(), 1.into()),
                )]),
                ..Default::default()
            };

        let default_config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        let with_default =
            collect_with(&db, &vfs, tmp.path(), &file_ids, default_config, stub_query);
        assert_eq!(with_default.len(), 1);
        assert_eq!(with_default[0].severity, Severity::Warning);

        let mut disabled_categories = BTreeSet::new();
        disabled_categories.insert(Category::Nullability);
        let disabling_config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            disabled_categories,
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        let with_disabled = collect_with(
            &db,
            &vfs,
            tmp.path(),
            &file_ids,
            disabling_config,
            stub_query,
        );
        assert!(
            with_disabled.is_empty(),
            "category-disabled diagnostic must not reach FileDiagnostic"
        );

        let mut severity_overrides = BTreeMap::new();
        severity_overrides.insert("K12012".to_string(), Severity::Hint);
        let overriding_config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            severity_overrides,
            BTreeMap::new(),
            true,
            None,
            None,
        );
        let with_override = collect_with(
            &db,
            &vfs,
            tmp.path(),
            &file_ids,
            overriding_config,
            stub_query,
        );
        assert_eq!(with_override.len(), 1);
        assert_eq!(
            with_override[0].severity,
            Severity::Hint,
            "per-code override must change the resolved severity without changing the code"
        );
        assert_eq!(with_override[0].diagnostic.code(), "K12012");
    }

    /// REQ-3418, REQ-3425: a diagnostic whose level depends on a Kotlin
    /// language feature is reported, and fails the run, at the level the
    /// file's features give it. `K01066` is a warning the configuration can
    /// turn off in a file without `ForbidParenthesizedLhsInAssignments`, and
    /// an error it can't turn off in one with it.
    #[test]
    fn a_feature_gated_level_follows_the_files_features() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("Main.kt"),
            "fun f() {\n    var x = 1\n    (x) = 2\n}\n",
        )
        .unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let file_ids = report.files_indexed;
        let query = |db: &VlieDatabase, sf: vlie_salsa::SourceFile| {
            vlie_analysis::compute_file_diagnostics(
                db,
                sf,
                vlie_salsa::AvailabilityLevel::FullSemantic,
            )
        };
        let config = |db: &VlieDatabase, disabled: &[&str]| {
            DiagnosticsConfig::new(
                db,
                disabled.iter().map(|code| code.to_string()).collect(),
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                true,
                None,
                None,
            )
        };
        let wrapped = |found: &[FileDiagnostic]| -> Vec<Severity> {
            found
                .iter()
                .filter(|d| d.diagnostic.kind == DiagnosticKind::KWrappedLhsInAssignment)
                .map(|d| d.severity)
                .collect()
        };

        let plain = config(&db, &[]);
        let found = collect_with(&db, &vfs, tmp.path(), &file_ids, plain, query);
        assert_eq!(wrapped(&found), [Severity::Warning]);
        let off = config(&db, &["K01066"]);
        let found = collect_with(&db, &vfs, tmp.path(), &file_ids, off, query);
        assert!(wrapped(&found).is_empty(), "a warning can be turned off");

        let versions = vlie_common::TargetVersions {
            kotlin_features: vlie_common::KotlinFeatures::default()
                .with("ForbidParenthesizedLhsInAssignments", true),
            ..vlie_common::TargetVersions::default()
        };
        let versions = vlie_salsa::LanguageVersions::new(&db, BTreeMap::new(), versions);
        db.set_language_versions(versions);
        let plain = config(&db, &[]);
        let found = collect_with(&db, &vfs, tmp.path(), &file_ids, plain, query);
        assert_eq!(wrapped(&found), [Severity::Error]);
        let off = config(&db, &["K01066"]);
        let found = collect_with(&db, &vfs, tmp.path(), &file_ids, off, query);
        assert_eq!(
            wrapped(&found),
            [Severity::Error],
            "a compiler error can't be turned off"
        );
    }

    /// REQ-3217, issue #530: every output format must print a path relative
    /// to the project root, so the same project checked from two different
    /// checkouts gives the same output. `collect_with` is where every
    /// `FileDiagnostic::path` is filled, from the VFS's canonicalized
    /// absolute path.
    #[test]
    fn collect_with_reports_paths_relative_to_the_project_root() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        // `tmp.path()` is not itself canonical (`/var` is a symlink to
        // `/private/var` on macOS), while the VFS stores each indexed file's
        // canonicalized path — the same mismatch `run_check_scoped` and
        // `run_check_watch` canonicalize `project_dir` to avoid.
        let root = tmp.path().canonicalize().unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
        let file_ids = report.files_indexed;

        let stub_query =
            |_db: &VlieDatabase, _sf: vlie_salsa::SourceFile| vlie_common::DiagnosticReport {
                diagnostics: Arc::from([Diagnostic::new(
                    DiagnosticKind::KNullableTypeMultiple,
                    rowan::TextRange::new(0.into(), 1.into()),
                )]),
                ..Default::default()
            };
        let config = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );

        let diagnostics = collect_with(&db, &vfs, &root, &file_ids, config, stub_query);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            diagnostics[0].path,
            std::path::PathBuf::from("Foo.java"),
            "path must be relative to the project root, not {}",
            diagnostics[0].path.display()
        );
    }

    /// REQ-3217: `<stdin>` is preserved verbatim by `relativize`.
    #[test]
    fn relativize_preserves_stdin_verbatim() {
        assert_eq!(
            relativize(Path::new("<stdin>"), Path::new("/tmp/project")),
            PathBuf::from("<stdin>")
        );
        assert_eq!(
            relativize(Path::new("<stdin>"), Path::new("<stdin>")),
            PathBuf::from("<stdin>")
        );
    }

    /// `emit_watch_output` writes rendered diagnostics to `--output` and
    /// replaces the file contents cleanly on subsequent watch batches.
    #[test]
    fn emit_watch_output_writes_and_overwrites_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let out_path = tmp.path().join("watch.compact");

        emit_watch_output(
            "A.java:1:1:1:6: error: J01001: first\n",
            Some(&out_path),
            &mut std::io::sink(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&out_path).unwrap(),
            "A.java:1:1:1:6: error: J01001: first\n"
        );

        emit_watch_output(
            "B.java:2:1:2:4: error: J01001: second\n",
            Some(&out_path),
            &mut std::io::sink(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&out_path).unwrap(),
            "B.java:2:1:2:4: error: J01001: second\n"
        );
    }

    /// `emit_watch_output` and `run_check_watch` surface unwritable `--output`
    /// paths as `WatchError::Output` (failing on the initial pass before
    /// entering the watch loop).
    #[test]
    fn watch_output_returns_output_error_when_path_is_unwritable() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
        let bad_path = tmp.path().join("missing-dir/watch.compact");

        let err = emit_watch_output("payload\n", Some(&bad_path), &mut std::io::sink())
            .expect_err("unwritable output path must return WatchError::Output");
        assert!(std::error::Error::source(&err).is_some());
        let WatchError::Output { path, source } = err else {
            panic!("expected WatchError::Output, got {err:?}");
        };
        assert_eq!(path, bad_path);
        assert_eq!(source.kind(), std::io::ErrorKind::NotFound);

        let watch_err = run_check_watch(
            tmp.path(),
            &WatchOptions {
                strict: false,
                baseline: None,
                daemon_process: None,
                stale_build_files: &[],
                config_path: None,
                format: OutputFormat::Compact,
                color: false,
                output_path: Some(&bad_path),
                quiet: true,
                jobs: None,
                scope: WatchScope::All,
                synced: false,
                min_severity: None,
                limit: None,
            },
            &mut std::io::sink(),
            &mut std::io::sink(),
        )
        .expect_err("run_check_watch must fail on initial pass for unwritable --output");
        let WatchError::Output { path, source } = watch_err else {
            panic!("expected WatchError::Output, got {watch_err:?}");
        };
        assert_eq!(path, bad_path);
        assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
    }

    /// A project whose model names a dependency archive that doesn't exist,
    /// with one syntax error so the check has a diagnostic to write.
    fn project_missing_an_archive() -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Bad.java"), "class Bad {").unwrap();
        let missing = tmp.path().join("libs/missing-1.0.jar");
        let model = serde_json::json!({
            "version": 2,
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{
                    "path": src.to_string_lossy(),
                    "kind": "source",
                    "language": "java",
                    "generated": false
                }],
                "dependencies": [{
                    "id": "g:missing:1.0",
                    "group": "g",
                    "artifact": "missing",
                    "version": "1.0",
                    "path": missing.to_string_lossy(),
                    "scope": "compile"
                }]
            }]
        });
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(tmp.path().join(".vlie/project.json"), model.to_string()).unwrap();
        (tmp, missing)
    }

    /// A writer whose every write fails, as a closed pipe's does.
    struct FailingWriter;

    impl std::io::Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }
    }

    /// `check --watch` names the dependency archive its classpath left off on
    /// stderr, and stops with the write error once its diagnostics can't be
    /// delivered, rather than watch on and deliver nothing.
    #[test]
    fn watch_warns_of_a_missing_archive_and_stops_when_output_fails() {
        let (tmp, missing) = project_missing_an_archive();
        let mut stderr = Vec::new();
        let result = run_check_watch(
            tmp.path(),
            &WatchOptions {
                strict: false,
                baseline: None,
                daemon_process: None,
                stale_build_files: &[],
                config_path: None,
                format: OutputFormat::Json,
                color: false,
                output_path: None,
                quiet: false,
                jobs: None,
                scope: WatchScope::All,
                synced: false,
                min_severity: None,
                limit: None,
            },
            &mut FailingWriter,
            &mut stderr,
        );
        assert!(
            matches!(result, Err(WatchError::Stream(ref e)) if e.kind() == std::io::ErrorKind::BrokenPipe),
            "{result:?}"
        );
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(
            stderr.contains(&format!("warning: JAR not found: {}", missing.display())),
            "{stderr}"
        );
    }

    /// REQ-8661: classpath warnings discovered before `.vlie.toml` is parsed
    /// are delivered immediately, so a configuration error never drops them in
    /// `run_check_scoped`, `run_check_watch`, or `Session::open`.
    #[test]
    fn missing_archive_warnings_survive_config_errors_and_session_open() {
        let (tmp, missing) = project_missing_an_archive();
        let expected = format!("JAR not found: {}", missing.display());

        let mut session_warnings = Vec::new();
        let session = Session::open(tmp.path(), None, Some(1), |w| {
            session_warnings.push(w.to_owned());
        })
        .unwrap();
        assert_eq!(session_warnings, [expected.as_str()]);
        assert_eq!(session.warnings(), [expected.as_str()]);

        // Write a malformed `.vlie.toml` after confirming clean `Session::open`.
        std::fs::write(tmp.path().join(".vlie.toml"), "invalid toml [[[").unwrap();

        let mut check_warnings = Vec::new();
        let check_res = run_check_scoped(
            tmp.path(),
            None,
            Some(1),
            None,
            None,
            Measure::default(),
            |w| check_warnings.push(w.to_owned()),
        );
        assert!(matches!(
            check_res,
            Err(CheckError::Config(vlie_project::ConfigError::Toml { .. }))
        ));
        assert_eq!(check_warnings, [expected.as_str()]);

        let mut reopen_warnings = Vec::new();
        let reopen_res = Session::open(tmp.path(), None, Some(1), |w| {
            reopen_warnings.push(w.to_owned());
        });
        assert!(matches!(
            reopen_res,
            Err(vlie_project::ConfigError::Toml { .. })
        ));
        assert_eq!(reopen_warnings, [expected.as_str()]);

        let mut watch_stdout = Vec::new();
        let mut watch_stderr = Vec::new();
        let watch_res = run_check_watch(
            tmp.path(),
            &WatchOptions {
                strict: false,
                baseline: None,
                daemon_process: None,
                stale_build_files: &[],
                config_path: None,
                format: OutputFormat::Text,
                color: false,
                output_path: None,
                quiet: false,
                jobs: None,
                scope: WatchScope::All,
                synced: false,
                min_severity: None,
                limit: None,
            },
            &mut watch_stdout,
            &mut watch_stderr,
        );
        assert!(matches!(
            watch_res,
            Err(WatchError::Config(vlie_project::ConfigError::Toml { .. }))
        ));
        let watch_stderr = String::from_utf8(watch_stderr).unwrap();
        assert!(
            watch_stderr.contains(&format!("warning: {expected}")),
            "{watch_stderr}"
        );
    }

    /// Change propagation path: mock watcher events → Salsa invalidation.
    ///
    /// Sends raw disk events via the pipeline's bounded channel (same path a real
    /// NativeWatcher would use) and verifies that apply_validated_changes propagates
    /// content updates into the Salsa database.
    #[test]
    fn change_propagation_mock_watcher_to_salsa() {
        use vlie_vfs::{ChangeEvent, RawFileEvent};

        let tmp = tempfile::TempDir::new().unwrap();
        let src_path = tmp.path().join("Foo.java");
        std::fs::write(&src_path, "class Foo {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        assert_eq!(report.files_indexed.len(), 1);
        let file_id = report.files_indexed[0];

        let sf = db.lookup_file(file_id).unwrap();
        assert_eq!(sf.content(&db).as_ref(), "class Foo {}");
        let diags_before = vlie_parser::queries::syntax_diagnostics(&db, sf);
        assert!(diags_before.is_empty(), "no initial diagnostics");

        // Wire up the pipeline (as run_check_watch would)
        let mut registry = SourceRootRegistry::new();
        registry.add(
            tmp.path().to_path_buf(),
            SourceRootId::new(0),
            FileDurability::Medium,
        );
        let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

        // Simulate watcher: overwrite file on disk, then submit a disk Modified event
        std::fs::write(&src_path, "class Foo {").unwrap(); // broken syntax
        let canonical = src_path.canonicalize().unwrap();
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: canonical,
            kind: ChangeKind::Modified,
        }));

        let changes = pipeline.drain();
        assert!(
            !changes.is_empty(),
            "pipeline should have produced a change"
        );

        let summary = vlie_workspace::apply_validated_changes(
            &mut db,
            pipeline.vfs_mut(),
            &report.layout,
            changes,
        );
        assert!(summary.removed.is_empty());
        assert!(summary.added.is_empty());

        // Salsa should now see the updated content
        let sf_after = db.lookup_file(file_id).unwrap();
        assert_eq!(sf_after.content(&db).as_ref(), "class Foo {");

        let diags_after = vlie_parser::queries::syntax_diagnostics(&db, sf_after);
        assert!(
            !diags_after.is_empty(),
            "broken file should produce parse diagnostics after update"
        );
    }

    /// New file created on disk is added to the Salsa workspace via the pipeline.
    #[test]
    fn change_propagation_new_file_added_to_workspace() {
        use vlie_vfs::{ChangeEvent, RawFileEvent};

        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Existing.java"), "class Existing {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        assert_eq!(report.files_indexed.len(), 1);

        let mut registry = SourceRootRegistry::new();
        registry.add(
            tmp.path().to_path_buf(),
            SourceRootId::new(0),
            FileDurability::Medium,
        );
        let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

        // Write a new file and simulate a Created watcher event
        let new_path = tmp.path().join("New.java");
        std::fs::write(&new_path, "class New {}").unwrap();
        let canonical = new_path.canonicalize().unwrap();
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: canonical,
            kind: ChangeKind::Created,
        }));

        let changes = pipeline.drain();
        let summary = vlie_workspace::apply_validated_changes(
            &mut db,
            pipeline.vfs_mut(),
            &report.layout,
            changes,
        );

        assert_eq!(summary.added.len(), 1, "new file should be in added list");
        let new_id = summary.added[0];

        let workspace = db.workspace().unwrap();
        let files: rustc_hash::FxHashSet<FileId> = workspace.files(&db).iter().copied().collect();
        assert!(
            files.contains(&new_id),
            "new file should appear in workspace"
        );

        let sf = db.lookup_file(new_id).unwrap();
        assert_eq!(sf.content(&db).as_ref(), "class New {}");
    }

    /// Deleted file on disk is removed from the Salsa workspace via the pipeline.
    #[test]
    fn change_propagation_deleted_file_removed_from_workspace() {
        use vlie_vfs::{ChangeEvent, RawFileEvent};

        let tmp = tempfile::TempDir::new().unwrap();
        let keep_path = tmp.path().join("Keep.java");
        let del_path = tmp.path().join("Delete.java");
        std::fs::write(&keep_path, "class Keep {}").unwrap();
        std::fs::write(&del_path, "class Delete {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        assert_eq!(report.files_indexed.len(), 2);

        // Canonicalize while the file still exists; canonicalize fails once it is gone.
        let del_canonical = del_path.canonicalize().unwrap();
        let del_id = vfs.lookup(&del_canonical).unwrap();

        let mut registry = SourceRootRegistry::new();
        registry.add(
            tmp.path().to_path_buf(),
            SourceRootId::new(0),
            FileDurability::Medium,
        );
        let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

        std::fs::remove_file(&del_path).unwrap();
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: del_canonical,
            kind: ChangeKind::Deleted,
        }));

        let changes = pipeline.drain();
        let summary = vlie_workspace::apply_validated_changes(
            &mut db,
            pipeline.vfs_mut(),
            &report.layout,
            changes,
        );

        assert_eq!(summary.removed, vec![del_id]);

        let workspace = db.workspace().unwrap();
        let files: rustc_hash::FxHashSet<FileId> = workspace.files(&db).iter().copied().collect();
        assert!(
            !files.contains(&del_id),
            "deleted file must be absent from workspace"
        );
        assert!(db.lookup_file(del_id).is_none());
    }

    /// BUG-1016 / REQ-9897 / REQ-9760: under `--min-severity error` with no
    /// rule promoted to Error, `vlie check` skips `default_build.unbuilt`
    /// catch-all files, persists item trees and declared types, and sweeps
    /// LRU-capped memos across waves.
    #[test]
    fn run_check_skips_unbuilt_on_error_severity_and_persists_item_tree_and_types() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let extra = tmp.path().join("extra");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&extra).unwrap();
        for i in 0..80 {
            std::fs::write(
                src.join(format!("Built{i}.java")),
                format!("class Built{i} {{ int f() {{ return {i}; }} }}"),
            )
            .unwrap();
        }
        std::fs::write(
            extra.join("Unbuilt.java"),
            "class Unbuilt { int bad() { return \"nope\"; } }",
        )
        .unwrap();
        let src_canon = src.canonicalize().unwrap();
        let config = vlie_project::ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 2,
            synced_at: Some("2026-12-16T00:00:00Z".to_string()),
            build_system: Some("maven".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":app".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "src".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let outcome = run_check_scoped(
            tmp.path(),
            None,
            Some(1),
            None,
            Some(Severity::Error),
            Measure { memos: true },
            |_| {},
        )
        .unwrap();
        assert!(
            outcome.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            outcome
                .diagnostics
                .iter()
                .map(|d| (d.path.display().to_string(), d.diagnostic.code()))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            outcome.file_timings.len(),
            80,
            "unbuilt catch-all files should be skipped under --min-severity error"
        );
        let store = open_store(
            &tmp.path().canonicalize().unwrap(),
            vlie_project::load_workspace_model_fingerprint(tmp.path()),
        )
        .unwrap();
        let built0 = src_canon.join("Built0.java");
        let text = std::fs::read_to_string(&built0).unwrap();
        let reader = Vfs::new().disk_reader();
        let scan = vlie_workspace::scan_workspace(&tmp.path().canonicalize().unwrap(), &reader);
        let built0 = vlie_common::logical_path(&built0);
        let entry = scan
            .read_files()
            .into_iter()
            .find(|file| file.path == built0)
            .map(|file| vlie_def::persist::StoreEntry {
                path: file.path,
                compilation: file.compilation,
                language: file.language,
                content_hash: file.content_hash,
            })
            .unwrap();
        use vlie_store::Table;
        assert_eq!(
            vlie_def::persist::present_masks(&store, &[entry], &vlie_service::workspace_indexes()),
            [Table::ItemTree.bit() | Table::TypeIndex.bit()],
            "vlie check should persist the item tree and the types alone"
        );
        // The run recorded what it measured, and a ledger over the same store
        // recalls it for the next run.
        use vlie_analysis::CostLedger;
        let costs = vlie_analysis::StoreCosts::new(store.shared().clone()).unwrap();
        let file = vlie_analysis::CostKey::File(vlie_common::ContentHash::of(&text));
        assert!(
            costs.recall(&[file])[0].is_some(),
            "vlie check should record each file's measured cost"
        );
    }

    /// `[lint.groups]` promoting a group to `"error"` keeps unbuilt catch-all
    /// files under `--min-severity error` and reports the promoted error.
    #[test]
    fn run_check_keeps_unbuilt_when_lint_group_promotes_to_error() {
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let extra = tmp.path().join("extra");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&extra).unwrap();
        std::fs::write(src.join("Built.java"), "class Built {}").unwrap();
        std::fs::write(
            extra.join("Unbuilt.java"),
            "import java.util.List;\nclass Unbuilt {}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join(".vlie.toml"),
            "[lint.groups]\nunused = \"error\"\n",
        )
        .unwrap();
        let config = vlie_project::ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 2,
            synced_at: Some("2026-12-28T00:00:00Z".to_string()),
            build_system: Some("maven".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":app".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "src".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let outcome = run_check_scoped(
            tmp.path(),
            None,
            Some(1),
            None,
            Some(Severity::Error),
            Measure::default(),
            |_| {},
        )
        .unwrap();
        assert_eq!(outcome.file_timings.len(), 2);
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|d| d.diagnostic.code() == "J50001" && d.severity == Severity::Error),
            "expected promoted J50001 error in unbuilt file, got: {:?}",
            outcome
                .diagnostics
                .iter()
                .map(|d| (
                    d.path.display().to_string(),
                    d.diagnostic.code(),
                    d.severity
                ))
                .collect::<Vec<_>>()
        );
    }

    /// The reported codes of a check of `files` under the `.vlie.toml` text
    /// `config`, each with its file and level, in path order.
    fn check_paths(
        config: &str,
        files: &[(&str, &str)],
        min_severity: Option<Severity>,
    ) -> Vec<(String, &'static str, Severity)> {
        let tmp = tempfile::TempDir::new().unwrap();
        for (path, text) in files {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::write(tmp.path().join(".vlie.toml"), config).unwrap();
        let outcome = run_check_scoped(
            tmp.path(),
            None,
            Some(1),
            None,
            min_severity,
            Measure::default(),
            |_| {},
        )
        .unwrap();
        let mut found: Vec<_> = outcome
            .diagnostics
            .iter()
            .filter(|d| ["J50001", "K50001", "J08001", "K08001"].contains(&d.diagnostic.code()))
            .map(|d| {
                let name = d.path.file_name().unwrap().to_string_lossy();
                (name.into_owned(), d.diagnostic.code(), d.severity)
            })
            .collect();
        found.sort();
        found
    }

    /// REQ-6227: a `[[lint.overrides]]` entry sets a group for the files its
    /// globs match, and the other files keep the project's level.
    #[test]
    fn run_check_applies_lint_overrides_by_path() {
        let files = [
            (
                "src/main/java/a/Main.java",
                "package a;\nimport java.util.List;\nclass Main {}\n",
            ),
            (
                "src/test/java/b/Test.java",
                "package b;\nimport java.util.List;\nclass Test {}\n",
            ),
            (
                "src/main/kotlin/c/Main.kt",
                "package c\nimport kotlin.collections.List\nclass Main\n",
            ),
            (
                "src/test/kotlin/d/Test.kt",
                "package d\nimport kotlin.collections.List\nclass Test\n",
            ),
        ];
        let names = |found: Vec<(String, &str, Severity)>| -> Vec<String> {
            found.into_iter().map(|(name, ..)| name).collect()
        };
        assert_eq!(
            names(check_paths("", &files, None)),
            ["Main.java", "Main.kt", "Test.java", "Test.kt"]
        );
        let config = "[lint.groups]\nunused = \"warning\"\n\
             [[lint.overrides]]\nfiles = [\"src/test/**\"]\n\
             [lint.overrides.groups]\nunused = \"off\"\n";
        assert_eq!(
            check_paths(config, &files, None),
            [
                ("Main.java".to_owned(), "J50001", Severity::Warning),
                ("Main.kt".to_owned(), "K50001", Severity::Warning),
            ]
        );
        // An entry that raises a code to an error meets `--min-severity error`.
        let config = "[[lint.overrides]]\nfiles = [\"src/test/**\"]\n\
             [lint.overrides.groups]\nunused = \"error\"\n";
        assert_eq!(
            check_paths(config, &files, Some(Severity::Error)),
            [
                ("Test.java".to_owned(), "J50001", Severity::Error),
                ("Test.kt".to_owned(), "K50001", Severity::Error),
            ]
        );
    }

    /// `[lint].exclude` turns a file's configurable diagnostics off and keeps
    /// it indexed: its compiler errors are reported, and the types it declares
    /// resolve in other files.
    #[test]
    fn run_check_keeps_an_excluded_file_indexed_and_its_errors_reported() {
        let files = [
            (
                "gen/p/Made.java",
                "package p;\nimport java.util.List;\npublic class Made { boolean flag = 1; }\n",
            ),
            (
                "src/q/Use.java",
                "package q;\nimport p.Made;\nimport java.util.List;\nclass Use { boolean b = new Made(); }\n",
            ),
        ];
        assert_eq!(
            check_paths("[lint]\nexclude = [\"gen/**\"]\n", &files, None),
            [
                ("Made.java".to_owned(), "J08001", Severity::Error),
                ("Use.java".to_owned(), "J08001", Severity::Error),
                ("Use.java".to_owned(), "J50001", Severity::Information),
            ]
        );
    }

    /// An unknown group name in `[lint.groups]` surfaces a warning with the
    /// closest valid group suggestion while the check still succeeds.
    #[test]
    fn run_check_warns_on_unknown_lint_group_and_succeeds() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("A.java"), "class A {}\n").unwrap();
        std::fs::write(
            tmp.path().join(".vlie.toml"),
            "[lint.groups]\nperfomance = \"warning\"\n",
        )
        .unwrap();

        let outcome = run_check_scoped(
            tmp.path(),
            None,
            Some(1),
            None,
            None,
            Measure::default(),
            |_| {},
        )
        .unwrap();
        assert!(
            outcome
                .warnings
                .iter()
                .any(|w| w.contains("perfomance") && w.contains("performance")),
            "expected unknown-group warning with suggestion, got: {:?}",
            outcome.warnings
        );
    }

    /// REQ-8884: the join follows the analyzed source volume against the
    /// classpath bytes, and a single-file check never joins.
    #[test]
    fn prefetch_is_joined_only_when_source_dominates_the_classpath() {
        use PrefetchPolicy::{Background, Join};
        let mib = 1024 * 1024;
        // A small source tree over a fat classpath (hikaricp's shape).
        assert_eq!(PrefetchPolicy::decide(false, mib, 200 * mib), Background);
        // Source that plainly dominates the classpath (spring's shape).
        assert_eq!(PrefetchPolicy::decide(false, 80 * mib, 300 * mib), Join);
        // The weight is the boundary: one byte under it waits for nothing.
        let archive = 800;
        assert_eq!(
            PrefetchPolicy::decide(false, archive / PREFETCH_ARCHIVE_WEIGHT, archive),
            Join
        );
        assert_eq!(
            PrefetchPolicy::decide(false, archive / PREFETCH_ARCHIVE_WEIGHT - 1, archive),
            Background
        );
        // An empty classpath leaves nothing to wait for, so nothing is joined.
        assert_eq!(PrefetchPolicy::decide(false, 0, 0), Background);
        assert_eq!(PrefetchPolicy::decide(false, mib, 0), Background);
        // A single file never joins, however small the classpath.
        assert_eq!(PrefetchPolicy::decide(true, 80 * mib, 0), Background);
        assert_eq!(PrefetchPolicy::decide(true, u64::MAX, 1), Background);
    }

    /// REQ-8884: an unjoined prefetch runs beside analysis, so it must not be
    /// cancelled before analysis returns; a joined one finishes first.
    #[test]
    fn the_prefetch_is_joined_first_or_runs_beside_analysis() {
        use std::sync::mpsc;
        use std::time::Duration;

        for policy in [PrefetchPolicy::Join, PrefetchPolicy::Background] {
            let (warmed, finished) = mpsc::channel();
            let (release, gate) = mpsc::channel::<()>();
            let gate = parking_lot::Mutex::new(gate);
            let mut prefetch = vlie_stubs::Prefetch::with_warm(move |_| {
                // Held until the gate closes, which lets everything through.
                let _ = gate.lock().recv();
                let _ = warmed.send(());
            });
            let archives = ["a.jar", "b.jar", "c.jar"]
                .map(|name| vlie_salsa::JarEntry::new(PathBuf::from(name), [0; 16]));
            // One worker: the other two archives wait in the queue, which a
            // cancel would empty.
            prefetch.replace(archives.to_vec(), 1);

            // A join needs the gate open before it can return.
            let release = (policy == PrefetchPolicy::Background).then_some(release);
            let ((), waited) = analyze_beside_prefetch(Some(prefetch), policy, || {
                let already = if release.is_none() { 3 } else { 0 };
                assert_eq!(finished.try_iter().count(), already, "{policy:?}");
                drop(release);
                for archive in already..3 {
                    finished
                        .recv_timeout(Duration::from_secs(30))
                        .unwrap_or_else(|e| {
                            panic!("{policy:?}: archive {archive} not warmed: {e}")
                        });
                }
            });
            assert_eq!(waited.is_some(), policy == PrefetchPolicy::Join);
        }
    }

    /// REQ-9907: completed class-file findings (`ClassFileBigMajorVersion`) and
    /// compilation diagnostics in `run_check_scoped`, `Session::diagnostics`,
    /// Starlark `workspace.diagnostics`, and staged overlay checks are scoped
    /// to working-set modules, without `--file` widening the module set.
    #[test]
    fn scoped_class_file_and_sibling_checks_respect_working_set() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("core/src/main/java/core")).unwrap();
        std::fs::create_dir_all(root.join("web/src/main/java/web")).unwrap();
        std::fs::write(root.join("core/pom.xml"), "<project/>").unwrap();
        std::fs::write(root.join("web/pom.xml"), "<project/>").unwrap();
        std::fs::write(
            root.join("core/src/main/java/core/UseCore.java"),
            "package core;\nimport com.example.Gate;\nclass UseCore { Gate gate; }\n",
        )
        .unwrap();
        std::fs::write(
            root.join("web/src/main/java/web/UseWeb.java"),
            "package web;\nimport com.example.Gate;\nclass UseWeb { Gate gate; }\n",
        )
        .unwrap();

        let classes = root.join("deps/classes");
        std::fs::create_dir_all(classes.join("com/example")).unwrap();
        std::fs::write(classes.join("com/example/Gate.class"), gate_class(70)).unwrap();

        let home = root.join("jdk-25");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("release"), "JAVA_VERSION=\"25\"\n").unwrap();

        let write_model = |working_set: &[&str]| {
            let dep = serde_json::json!({
                "id": "gate", "group": "g", "artifact": "gate", "version": "1",
                "path": classes.to_string_lossy(), "scope": "compile"
            });
            let module = |id: &str, dir: &str, bad_enc: &str| {
                serde_json::json!({
                    "id": id,
                    "path": dir,
                    "source_roots": [{"path": format!("{dir}/src/main/java"), "kind": "source", "language": "java"}],
                    "dependencies": [dep],
                    "compiler": {"java_compiler_args": ["-encoding", bad_enc]},
                    "compilations": [{
                        "name": "main",
                        "source_roots": [format!("{dir}/src/main/java")],
                        "scopes": ["compile"],
                        "java_source": 17,
                        "java_home": home.to_string_lossy()
                    }]
                })
            };
            let model = serde_json::json!({
                "version": 2,
                "build_system": "maven",
                "working_set": working_set,
                "modules": [
                    module(":core", "core", "BAD_CORE"),
                    module(":web", "web", "BAD_WEB"),
                ]
            });
            std::fs::create_dir_all(root.join(".vlie")).unwrap();
            std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        };

        // 1. Scoped working set `:core`: only `:core`'s class-file finding reports.
        write_model(&[":core"]);
        let scoped =
            run_check_scoped(root, None, Some(1), None, None, Measure::default(), |_| {}).unwrap();
        let cf_paths: Vec<PathBuf> = scoped
            .diagnostics
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion)
            .map(|d| d.path.clone())
            .collect();
        assert_eq!(cf_paths, vec![PathBuf::from("core/pom.xml")]);

        // 2. Explicit `--file` on excluded `:web` does not widen compilation/class-file scope.
        let web_java = root.join("web/src/main/java/web/UseWeb.java");
        let file_scoped = run_check_scoped(
            root,
            None,
            Some(1),
            Some(&web_java),
            None,
            Measure::default(),
            |_| {},
        )
        .unwrap();
        assert!(
            !file_scoped
                .diagnostics
                .iter()
                .any(|d| d.path.ends_with("web/pom.xml")),
            "excluded :web descriptor must not report under --file"
        );

        // 3. Sibling `Session::diagnostics` scopes class-file and option findings.
        let session = Session::open(root, None, Some(1), |_| {}).unwrap();
        let session_diags = session.diagnostics(session.files()).unwrap();
        assert!(session_diags.iter().any(|d| d.diagnostic.kind
            == DiagnosticKind::ClassFileBigMajorVersion
            && d.path.ends_with("core/pom.xml")));
        assert!(
            !session_diags
                .iter()
                .any(|d| d.path.ends_with("web/pom.xml")),
            "Session::diagnostics must exclude :web descriptor"
        );

        // 4. Sibling Starlark `workspace.diagnostics()` and staged overlay checks.
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let script_ws = script::ScriptWorkspace::open(root, None, &[], &cancelled, |_| {}).unwrap();
        let out = script_ws
            .run(
                &vlie_script::Script::text("diag", "workspace.diagnostics()"),
                vlie_script::Arguments::Text(&[]),
                None,
                vlie_script::Attached::Diagnostics,
                &cancelled,
            )
            .result
            .unwrap();
        assert!(out.text.contains("BAD_CORE"), "{}", out.text);
        assert!(!out.text.contains("BAD_WEB"), "{}", out.text);

        let overlay_out = script_ws
            .run(
                &vlie_script::Script::text(
                    "overlay",
                    r#"workspace.diagnostics(overlays=[{"path": "web/src/main/java/web/UseWeb.java", "text": "package web;\nimport com.example.Gate;\nclass UseWeb { Gate gate; int x; }\n"}])"#,
                ),
                vlie_script::Arguments::Text(&[]),
                None,
                vlie_script::Attached::Diagnostics,
                &cancelled,
            )
            .result
            .unwrap();
        assert!(
            overlay_out.text.contains("BAD_CORE"),
            "{}",
            overlay_out.text
        );
        assert!(
            !overlay_out.text.contains("BAD_WEB"),
            "{}",
            overlay_out.text
        );

        // 5. Unrestricted control: both `:core` and `:web` class-file findings report.
        write_model(&[]);
        let unrestricted =
            run_check_scoped(root, None, Some(1), None, None, Measure::default(), |_| {}).unwrap();
        let mut all_cf: Vec<PathBuf> = unrestricted
            .diagnostics
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion)
            .map(|d| d.path.clone())
            .collect();
        all_cf.sort();
        assert_eq!(
            all_cf,
            vec![PathBuf::from("core/pom.xml"), PathBuf::from("web/pom.xml"),]
        );
    }
}
