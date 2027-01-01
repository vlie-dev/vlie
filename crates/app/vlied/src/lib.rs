// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Engine binary, background daemon server, admin RPC handlers, and
//! vlie bench workspace (SPC-0755).
//!
//! The Vlie engine (`SPC-0750`): what the `vlied` binary runs for the `vlie`
//! client, and the check and watch sessions the benchmarks drive.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A remote LSP caller can suppress a release check without supplying arbitrary environment values. | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::a_call_from_an_address_takes_the_daemons_launch` |
//! | Proposed texts obey the workspace path and byte limits. | configuration, project-model or command-line parsing | REQ-0668 | `tests/crates/vlied-tests/tests/it/overlay_validation_contract.rs::overlay_limits_and_paths` |
//! | Staged overlay fixes use the explicit format configuration without writing staged files. | configuration, project-model or command-line parsing | REQ-0668, REQ-8853 | `tests/crates/vlied-tests/tests/it/staged_overlay_contract.rs::staged_overlay_fixes_use_the_explicit_format_configuration` |
//! | Repeated proposals for one path use the final text. | configuration, project-model or command-line parsing | REQ-0668 | `tests/crates/vlied-tests/tests/it/overlay_validation_contract.rs::overlay_last_proposal_for_a_path_wins` |
//! | Proposed paths through symlinks remain inside the workspace. | configuration, project-model or command-line parsing | REQ-0668 | `tests/crates/vlied-tests/tests/it/overlay_validation_contract.rs::overlay_symlinks_cannot_escape_root` |
//! | Proposed Java and Kotlin files require one membership lookup per buffer, including a new file outside discovered roots. | property over generated input | REQ-0668 | `tests/crates/vlied-tests/tests/it/overlay_validation_contract.rs::proposed_file_membership_is_checked_once_per_buffer` |
//! | Staged edits use a shared membership index updated across create, edit, delete, recreate and rename operations. | property over generated input | REQ-0665, REQ-0668 | `tests/crates/vlied-tests/tests/it/staged_overlay_contract.rs::staged_file_membership_work_is_linear_for_existing_edits` |
//! | Unsaved paths retain the first requested spelling and each holding session with one membership lookup per buffer. | property over generated input | REQ-0650 | `tests/crates/vlied-tests/tests/it/editor_buffer_query_contract.rs::unsaved_path_selection_preserves_spelling_and_visits_each_buffer_once` |
//! | Path-scope selection depends on path depth and honors exact files outside the working set. | property over generated input | REQ-9907 | `tests/crates/vlied-tests/tests/it/scope_lookup_contract.rs::path_scope_work_depends_on_path_depth_not_target_count` |
//! | Hook baseline selection canonicalizes supplied and requested paths once and retains their precedence. | property over generated input | REQ-6225 | `tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs::hook_prior_buffer_selection_canonicalizes_each_path_once` |
//! | A supplied earlier buffer through an alias takes precedence over retained text. | an error path that no source file can reach | REQ-6225 | `tests/crates/vlied-tests/tests/it/workspace_session_engine.rs::supplied_hook_buffer_alias_takes_precedence_over_retained_text` |
//! | A failed cold reload releases the prior watcher and settings, and retry installs a fresh watcher. | an error path that no source file can reach | REQ-0766 | `tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs::a_failed_cold_load_retires_the_previous_watch` |
//! | An editor-attached disk fallback releases its database and watcher at call end while later disk-only calls retain theirs. | concurrency or cancellation | REQ-6222 | `tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs::a_disk_fallback_does_not_outlive_an_editor_attached_call` |
//! | Failure to bind the local endpoint closes the partially bound addressed listener. | an error path that no source file can reach | REQ-0761 | `tests/crates/vlied-tests/tests/it/daemon_lifecycle_contract.rs::failed_local_bind_closes_the_addressed_listener` |
//! | A stopped reader cannot block an overlay query or probe indefinitely, and its buffers remain protected until disconnect. | concurrency or cancellation | REQ-0650 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::a_worker_that_stops_reading_cannot_block_a_query_or_probe` |
//! | Pending handshakes have independent local and addressed limits and return permits on completion or drop. | concurrency or cancellation | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_listening.rs::handshake_admission_is_bounded_independently_for_each_listener` |
//! | A working-set transition to an empty scope still publishes a replacement watch batch. | incremental recomputation | REQ-9907, REQ-9501 | `tests/crates/vlied-tests/tests/it/watch_session_engine.rs::a_working_set_that_becomes_empty_still_publishes_a_batch` |
//! | Only one watch may own the process interrupt handler, which is available again after it ends. | concurrency or cancellation | REQ-8265 | `tests/crates/vlied-tests/tests/it/interrupt_handler_contract.rs::only_one_watch_owns_the_process_interrupt_handler` |
//! | CLI and LSP agree on source codes and configured severity across views. | configuration, project-model or command-line parsing | REQ-3200 | `tests/crates/vlied-tests/tests/it/diagnostic_reporting_parity_contract.rs::cli_lsp_source_reporting_parity` |
//! | One missing JDK reports once across modules and compilations. | configuration, project-model or command-line parsing | REQ-7514 | `tests/crates/vlied-tests/tests/it/diagnostics_engine.rs::check_reports_one_missing_jdk_for_all_module_compilations` |
//! | CLI collection and class-file diagnostics skip inference for capped files. | property over generated input | REQ-8742 | `tests/crates/vlied-tests/tests/it/wave_order_contract.rs::capped_file_collection_never_forces_inference` |
//! | Batch reporting preserves all singleton inputs across a database rebuild. | property over generated input | REQ-9897 | `tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs::run_check_reports_with_rebuilt_inputs` |
//! | A modeled Java project's multi-wave check reports from the active storage. | incremental recomputation | REQ-9897 | `tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs::run_check_reports_modeled_java_project_across_waves` |
//! | Oracle type output preserves selected file order and an empty selection, and a failed writer stops record collection. | an error path that no source file can reach | REQ-7079 | `tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs::oracle_types_read_the_loaded_workspace` |
//! | Batch fixing keeps distinct native file paths and restores each overlay even when their slash-normalized spellings collide. | a pure data structure or algorithm | REQ-8881, REQ-8882 | `tests/crates/vlied-tests/tests/it/check_fix_engine.rs::batch_fix_keeps_literal_backslashes_and_directory_separators_distinct` |
//! | Dry-run fix reporting preserves the baseline and restores overlays across a rebuild. | incremental recomputation | REQ-9897 | `tests/crates/vlied-tests/tests/it/check_fix_rebuild_contract.rs::dry_run_reports_and_restores_overlays_after_rebuild` |
//! | SARIF watch framing preserves the document and its text provenance. | a pure data structure or algorithm | REQ-9501 | `tests/crates/vlied-tests/tests/it/output_formats.rs::watch_sarif_framing_preserves_provenance` |
//! | GitLab watch framing preserves the array and its text provenance. | a pure data structure or algorithm | REQ-9501 | `tests/crates/vlied-tests/tests/it/output_formats.rs::watch_gitlab_framing_preserves_provenance` |
//! | Strict checks report invalid Java and Kotlin HIR arenas with their file and body. | an error path that no source file can reach | REQ-8408 | `tests/crates/vlied-tests/tests/it/strict_structure_contract.rs::strict_check_reports_injected_arena_violation_in_each_language` |
//! | Strict watch batches honor interruption and validate their selected sources. | concurrency or cancellation | REQ-8408 | `tests/crates/vlied-tests/tests/it/watch_session_engine.rs::strict_check_watch_validates_selected_files` |
//! | Every CLI output format identifies partial analysis. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlied-tests/tests/it/output_formats.rs::cli_formats_surface_partial_analysis` |
//! | Partial or capped views suppress physical-file fixes, including an incomplete view with no matching finding. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlied-tests/tests/it/diagnostics_engine.rs::one_partial_view_marks_cli_findings_and_clears_json_fixes` |
//! | Capped compilation views suppress physical-file fixes across separate waves without affecting another file. | an error path that no source file can reach | REQ-1228, REQ-9801 | `tests/crates/vlied-tests/tests/it/waves_engine.rs::capped_compilation_views_suppress_fixes_across_waves` |
//! | Watch batches mark partial findings until the file recovers. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlied-tests/tests/it/watch_session_engine.rs::watch_batch_marks_partial_findings_in_json_until_analysis_recovers` |
//! | An edit on disk restarts a script on the whole new state. | incremental recomputation | REQ-0665 | `tests/it/script.rs::an_edit_on_disk_restarts_the_run_on_the_new_state` |
//! | A script cancelled in its parallel analysis leaves the workspace usable. | concurrency or cancellation | REQ-0788 | `tests/it/script.rs::a_run_cancelled_during_its_diagnostics_leaves_the_workspace_usable` |
//! | Cancelling a load gives no workspace. | concurrency or cancellation | REQ-0788 | `tests/it/script.rs::a_cancelled_load_gives_no_workspace` |
//! | Organizing omitted formatter copies indexes language and content hash once and confirms text equality. | a pure data structure or algorithm | REQ-7029, REQ-9931 | `tests/crates/vlied-tests/tests/it/format_organization.rs::omitted_formatter_copies_check_only_matching_content` |
//! | Organizing imports leaves Java and Kotlin files with parse findings untouched. | configuration, project-model or command-line parsing | REQ-9931 | `tests/crates/vlied-tests/tests/it/fmt_engine.rs::organizing_imports_leaves_malformed_source_untouched` |
//! | Import organization leaves a file with a partial report untouched. | an error path that no source file can reach | REQ-9931 | `tests/crates/vlied-tests/tests/it/format_organization.rs::formatter_leaves_file_untouched_on_a_partial_report` |
//! | Inactive trace recording keeps max level OFF and records allowlisted spans when toggled on. | concurrency or cancellation | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::inactive_trace_layer_keeps_max_level_off_and_records_when_active` |
//! | In-flight requests clamp cleanly across recordings and emit unfinished spans on stop. | concurrency or cancellation | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::in_flight_request_clamps_across_recordings_and_emits_unfinished_at_stop` |
//! | Stopping recording and finishing a request preserve each lifecycle span exactly once. | concurrency or cancellation | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::stopping_and_finishing_a_request_share_one_recording_boundary` |
//! | Agent output indexes shared source and recovery once per call. | a pure data structure or algorithm | REQ-3230, REQ-8879 | `tests/crates/vlied-tests/tests/it/output_agent_index.rs::agent_indexes_shared_source_and_recovery_once` |
//! | Agent context respects the language of shared source text. | a pure data structure or algorithm | REQ-3230 | `tests/crates/vlied-tests/tests/it/agent_output.rs::agent_context_distinguishes_the_language_of_shared_text` |
//! | An out-of-source diagnostic has null agent context. | an error path that no source file can reach | REQ-3230 | `tests/crates/vlied-tests/tests/it/agent_output.rs::agent_context_is_null_for_a_range_outside_its_source` |
//! | Indexed recovery selects the first covering error in preorder. | property over generated input | REQ-3230 | `tests/crates/vlied-tests/tests/it/output_agent_index.rs::indexed_recovery_matches_the_preorder_tree_walk` |
//! | Navigation reuses a document's line index and recognizes CR, CRLF and LF scalar positions. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::scalar_locations_recognize_cr_crlf_and_lf` |
//! | Navigation limits keep the sorted prefix and count distinct omitted paths without materializing the suffix. | a pure data structure or algorithm | REQ-0730 | `tests/crates/vlied-tests/tests/it/navigation_locations_contract.rs::location_limit_preserves_prefix_and_counts_distinct_omitted_paths` |
//! | Omitted library overload groups account for each result while checking file membership once per group. | a pure data structure or algorithm | REQ-0730 | `tests/crates/vlied-tests/tests/it/navigation_listing_contract.rs::omitted_overloads_count_each_class_once_per_group` |
//! | Refactoring ranges support CR, CRLF and the final empty line. | configuration, project-model or command-line parsing | REQ-6221 | `tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs::refactor_ranges_include_cr_and_a_trailing_empty_line` |
//! | Range specs parse cursor and explicit positions across hyphens, drive letters, and Unicode columns, rejecting malformed or inverted bounds. | configuration, project-model or command-line parsing | REQ-6221 | `tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs::parses_cursor_and_explicit_ranges_with_hyphens_and_drive_letters` |
//! | Introduced transaction diagnostics use one indexed group lookup per finding and preserve first-seen view order. | a pure data structure or algorithm | REQ-6221 | `tests/crates/vlied-tests/tests/it/script_transaction_contract.rs::introduced_diagnostics_group_each_finding_once_in_first_seen_order` |
//! | A disk change after snapshot preparation refuses the entire transaction. | concurrency or cancellation | REQ-6221 | `tests/crates/vlied-tests/tests/it/script_transaction_contract.rs::transaction_conflict_after_snapshot_leaves_all_files_untouched` |
//! | Command-line parsing and usage errors work on a 1 MiB caller stack. | configuration, project-model or command-line parsing | REQ-0731 | `tests/it/main.rs::argument_parser_runs_on_a_one_mib_stack` |
//! | A write batch uses native paths for canonical filesystem targets. | a pure data structure or algorithm | REQ-6221 | `tests/crates/vlied-tests/tests/it/transaction_engine.rs::conversion_restores_native_paths_from_logical_paths` |
//! | A quickfix code action previews and applies using the source root encoding, retaining existing non-UTF-8 bytes. | an error path that no source file can reach | REQ-6221 | `tests/crates/vlied-tests/tests/it/single_fix_engine.rs::applying_a_fix_preserves_the_source_root_encoding` |
//! | A staged rename, create, and delete resolve to their native paths without writing to disk in dry-run mode. | a pure data structure or algorithm | REQ-6221 | `tests/it/script.rs::staging_resource_operations_resolve_native_paths` |
//! | Handles on created and renamed sources resolve in later staged read turns. | incremental recomputation | REQ-6221 | `tests/it/script.rs::staged_resource_handles_resolve_in_later_turns` |
//! | Editor commit membership and inverse edit selection index the connection and native path, preserving revision and text checks. | concurrency or cancellation | REQ-6221 | `tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract.rs::editor_transaction_revision_membership_is_indexed_by_connection_and_path` |
//! | A script formatting transaction honors explicit Java and Kotlin settings. | configuration, project-model or command-line parsing | REQ-3313, REQ-6221 | `tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs::script_format_uses_explicit_language_settings` |
//! | Staged analysis uses the same explicit formatting and import settings as the original script. | configuration, project-model or command-line parsing | REQ-3313, REQ-6221 | `tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs::staged_analysis_keeps_explicit_language_settings` |
//! | Equal quickfix code actions across independent compilation views stage one physical-file edit. | a pure data structure or algorithm | REQ-6221 | `tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs::script_fix_collapses_equal_edits_from_independent_compilation_views` |
//! | A capped or partial compilation view suppresses quickfix code actions offered and resolved for the shared source. | an error path that no source file can reach | REQ-6221 | `tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs::script_fix_refuses_a_physical_file_with_any_incomplete_view` |
//! | Exit-three refactoring guidance retains supplied options recognized by each offered provider. | configuration, project-model or command-line parsing | REQ-6221, REQ-0729 | `tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs::exit_three_guidance_retains_options_of_each_offered_provider` |
//! | Organizing imports leaves Java and Kotlin files with capped analysis untouched. | an error path that no source file can reach | REQ-9931 | `tests/crates/vlied-tests/tests/it/format_organization.rs::formatter_leaves_java_and_kotlin_untouched_on_capped_analysis` |
//! | Single-fix requests refuse capped Java and Kotlin analysis. | configuration, project-model or command-line parsing | REQ-6221 | `tests/crates/vlied-tests/tests/it/single_fix_engine.rs::single_fix_refuses_capped_java_and_kotlin_analysis` |
//! | Capped compilation views are incomplete inputs to the batch fixpoint. | configuration, project-model or command-line parsing | REQ-8881, REQ-8882 | `tests/crates/vlied-tests/tests/it/check_fix_rebuild_contract.rs::capped_views_are_incomplete_for_the_fixpoint` |
//! | Offered fix guidance keeps the first ID and position with one membership lookup per candidate. | a pure data structure or algorithm | REQ-0732 | `tests/crates/vlied-tests/tests/it/fix_selection_contract.rs::offered_fix_deduplication_preserves_order_and_uses_one_lookup_per_candidate` |
//! | A Java module descriptor on stdin formats identically to that file on disk. | configuration, project-model or command-line parsing | REQ-8851 | `tests/crates/vlied-tests/tests/it/fmt_engine.rs::stdin_module_descriptor_formats_as_the_same_file_on_disk` |
//! | A range-refactoring preview resolves its root once and reports relative logical labels for file moves. | a pure data structure or algorithm | REQ-8755 | `tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs::preview_renders_moves_alongside_edits` |
//! | The shared worktree store returns the same Java and Kotlin usage indexes as a cold start. | incremental recomputation | REQ-6223, REQ-8304 | `tests/it/worktrees.rs::synced_worktrees_open_one_store_and_read_what_a_cold_start_computes` |
//! | Worktree and configuration churn through a session bounds open store environments and releases leases on hibernation or drop. | concurrency or cancellation | REQ-6223 | `tests/it/worktrees.rs::workspace_session_churn_releases_workspace_and_library_store_leases` |
//! | Single-file and project refreshes after a body edit skip untouched files and bodies past LRU caps. | incremental recomputation | REQ-7112, REQ-3913 | `tests/it/body_edit.rs::single_file_diagnostics_skips_untouched_files` |
//! | Kotlin expression-body, contract, Java signature, shifted related-location, and `J06010` edits refresh dependents. | incremental recomputation | REQ-3913 | `tests/it/body_edit.rs::java_source_path_miss_transfers_in_both_directions_and_on_parse_cap` |
//! | Output that spells a Windows daemon root in any of its forms names the client's root. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/output_path_spellings.rs::translates_each_spelling_of_a_windows_root` |
//! | A POSIX client gets no backslash of a Windows daemon's path as part of a name. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/output_path_spellings.rs::a_posix_client_gets_its_own_separators` |
//! | A mapped drive or filesystem root is joined to its paths with one separator. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/output_path_spellings.rs::a_whole_drive_is_joined_with_one_separator` |
//! | A daemon log that can't be renamed starts over with its newest record. | an error path that no source file can reach | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::a_log_that_cannot_rotate_starts_over` |
//! | Partial session reports are not cached and retry on the next call. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlied-tests/tests/it/session_retry_contract.rs::partial_report_is_not_cached_and_retries_on_next_call` |
//! | A daemon starts automatically, and concurrent clients share one process. | concurrency or cancellation | REQ-0761 | `../../tests/it/daemon.rs::clients_that_start_together_share_one_daemon_with_later_ones` |
//! | A daemon killed before its endpoint is removed is replaced. | concurrency or cancellation | REQ-0771 | `../../tests/it/daemon.rs::a_killed_daemon_is_replaced` |
//! | A connection keeps a daemon alive beyond its idle deadline. | concurrency or cancellation | REQ-0763 | `../../tests/it/daemon.rs::an_idle_daemon_leaves_and_a_connected_client_keeps_it` |
//! | Clients racing idle retirement still get an answer. | concurrency or cancellation | REQ-0763 | `../../tests/it/daemon.rs::clients_that_meet_a_leaving_daemon_are_answered_by_one` |
//! | Explicit shutdown drains running calls. | concurrency or cancellation | REQ-0761 | `../../tests/it/daemon/management.rs::daemon_management_stop_drains_a_running_check` |
//! | Different daemon builds and store formats coexist through an upgrade. | concurrency or cancellation | REQ-0772 | `../../tests/it/daemon/upgrade.rs::daemon_upgrade_coexistence` |
//! | An idle daemon exits after memory pressure regardless of its idle timeout. | concurrency or cancellation | REQ-0765 | `tests/crates/vlied-tests/tests/it/daemon_lifecycle_contract.rs::a_warned_daemon_with_no_client_exits` |
//! | A termination signal is recorded as the reason for retirement. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_lifecycle_contract.rs::a_termination_signal_records_its_reason` |
//! | Request records name the workspace selected by each command. | configuration, project-model or command-line parsing | REQ-0764 | `tests/crates/vlied-tests/tests/it/logging_contract.rs::a_request_names_the_workspace_of_its_command` |
//! | A warm workspace reflects disk changes. | incremental recomputation | REQ-0766 | `../../tests/it/daemon.rs::workspace_checks_stay_warm_and_see_disk_edits` |
//! | A panic discards only the affected workspace. | an error path that no source file can reach | REQ-0760 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::a_panicked_workspace_is_rebuilt_and_others_stay_warm` |
//! | Only compatible launch environments share a daemon process. | configuration, project-model or command-line parsing | REQ-0768 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::only_a_call_like_this_process_is_served` |
//! | Removing a worktree tears down its session and frees unique interner entries. | incremental recomputation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::removing_a_worktree_tears_down_its_session_and_reclaims_unique_interner_entries` |
//! | Inspection and reclamation skip a locked session for a removed root. | concurrency or cancellation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::inspection_and_reclaim_do_not_block_on_active_session_for_removed_root` |
//! | Root existence checks leave the registry available and teardown preserves replacement slots. | concurrency or cancellation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::root_reclamation_checks_filesystem_outside_the_registry_lock` |
//! | Attachment resolves each missing repository group outside the registry lock, including roots retired during resolution. | concurrency or cancellation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::attachment_resolves_newly_missing_roots_without_holding_the_registry` |
//! | Waiting for a workspace leaves background permits available. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::maintenance_waiting_for_a_root_leaves_background_admission_free` |
//! | Parent watch registration and removal do not deadlock with events. | concurrency or cancellation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_root_watch_contract.rs::concurrent_parent_events_do_not_deadlock_watch_and_teardown_unwatches` |
//! | Parent events check only their own roots, including nested roots, and lost channel events check every registration. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_root_watch_contract.rs::parent_events_select_only_their_roots_including_nested_roots` |
//! | A native backend error for a parent watch reports the parent directory until unregistered. | an error path that no source file can reach | REQ-6223 | `tests/crates/vlie-vfs-tests/tests/it/vfs_watcher_event_contract.rs::a_children_watch_recovers_as_the_parent_directory` |
//! | A delayed filesystem observation, watch removal, or stale registration leaves a replacement slot and its watch intact. | concurrency or cancellation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::delayed_root_retirement_keeps_the_replacement_registered` |
//! | Over-budget sessions hibernate least recently used first and reload cold. | incremental recomputation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::past_the_budget_the_least_recently_used_session_is_hibernated_first` |
//! | Idle sessions sweep before hibernating. | incremental recomputation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::an_idle_session_is_swept_and_later_hibernated` |
//! | A call holding admission or a session prevents degradation. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::a_session_a_call_holds_is_left_alone` |
//! | Use after candidate selection prevents degradation. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::a_session_used_since_it_was_chosen_is_left_alone` |
//! | A call between reclamation stages keeps its session. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::a_call_during_a_reclaim_keeps_its_session` |
//! | All decoded archives can leave only with no active database or batch. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::every_archive_goes_only_when_no_session_is_awake` |
//! | Memory relief reaches new and existing editors until the budget holds. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::each_editor_is_asked_for_memory_while_the_budget_is_passed` |
//! | The configured memory budget overrides half of physical memory; zero disables it. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/daemon_reclaim_contract.rs::the_budget_is_configured_or_half_of_physical_memory` |
//! | Linux PSI warnings use the some-stall count and one-tenth threshold. | configuration, project-model or command-line parsing | REQ-0765 | `tests/crates/vlied-tests/tests/it/daemon_pressure_linux_contract.rs::a_tenth_of_the_time_stalled_is_a_warning` |
//! | A macOS pressure event sets the warning. | concurrency or cancellation | REQ-0765 | `tests/crates/vlied-tests/tests/it/daemon_pressure_macos_contract.rs::a_pressure_event_sets_the_warning` |
//! | Other platforms do not watch memory pressure. | configuration, project-model or command-line parsing | REQ-0765 | `tests/crates/vlied-tests/tests/it/daemon_pressure_other_contract.rs::no_pressure_is_watched` |
//! | A busy daemon finishes the call before retiring under pressure. | concurrency or cancellation | REQ-0765 | `../../tests/it/daemon/memory.rs::a_busy_daemon_finishes_its_call_before_it_exits` |
//! | The log rotates before a record exceeds the limit and retains three generations. | a pure data structure or algorithm | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::the_log_rotates_at_its_limit_and_keeps_three_files` |
//! | An oversized log record is truncated and an exact-size record fits. | a pure data structure or algorithm | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::no_record_takes_a_file_past_the_limit` |
//! | Log truncation borrows the original prefix, and the marker and prefix fit every generated limit. | property over generated input | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::truncation_borrows_the_record_prefix_and_respects_the_limit` |
//! | Log creation, writer-lock and reopen errors reach callers and the relay. | an error path that no source file can reach | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::log_creation_lock_and_reopen_failures_are_reported` |
//! | Relayed stderr is subject to log rotation. | a pure data structure or algorithm | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::relayed_output_rotates` |
//! | Concurrent log writers share rotation and do not tear records. | concurrency or cancellation | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::concurrent_writers_share_the_rotation` |
//! | The log relay outlives startup and ends with the daemon. | concurrency or cancellation | REQ-0764 | `../../tests/it/daemon/log.rs::the_log_relay_runs_as_long_as_the_daemon` |
//! | JSON log records retain the event fields and span context. | a pure data structure or algorithm | REQ-0764 | `tests/crates/vlied-tests/tests/it/logging_runtime.rs::json_records_carry_span_context` |
//! | Disabled log events follow the process log level. | configuration, project-model or command-line parsing | REQ-0764 | `tests/crates/vlied-tests/tests/it/logging_runtime.rs::disabled_events_respect_process_log_level` |
//! | Analysis failures are logged once even with phases or filtering off. | an error path that no source file can reach | REQ-0764 | `tests/crates/vlied-tests/tests/it/logging_runtime.rs::check_logs_panics_with_and_without_phases` |
//! | Mandatory daemon records survive filtering and exclude panic messages. | an error path that no source file can reach | REQ-0764 | `tests/crates/vlied-tests/tests/it/logging_runtime.rs::records_pass_every_filter_without_a_panic_message` |
//! | An inaccessible worker log is reported. | an error path that no source file can reach | REQ-0764 | `tests/crates/vlied-tests/tests/it/logging_runtime.rs::a_worker_without_the_daemon_log_reports_it` |
//! | An interrupted queued or active check releases its execution slot. | concurrency or cancellation | REQ-8265 | `../../tests/it/daemon/ends.rs::an_interrupt_ends_running_and_queued_daemon_checks` |
//! | An interrupted queued or active script releases its execution slot. | concurrency or cancellation | REQ-8265 | `../../tests/it/daemon/ends.rs::an_interrupt_ends_running_and_queued_daemon_scripts` |
//! | MCP provenance uses a path-indexed lookup for each diagnostic and sorted unique records, with explicit overlays taking precedence. | property over generated input | REQ-0767 | `tests/crates/vlied-tests/tests/it/mcp_provenance_contract.rs::diagnostic_provenance_looks_up_each_file_once` |
//! | A cancelled script leaves its workspace usable and warm. | concurrency or cancellation | REQ-0760 | `../../tests/it/daemon/mcp.rs::a_cancelled_script_leaves_the_session_warm` |
//! | Server shutdown sends cancellation and completion for each still-live modern MCP subscription. | concurrency or cancellation | REQ-0663 | `../../tests/it/daemon/mcp.rs::daemon_shutdown_completes_live_mcp_subscriptions` |
//! | Graceful MCP shutdown can write terminal bytes when the output is ready. | concurrency or cancellation | REQ-0663 | `tests/crates/vlied-tests/tests/it/daemon_mcp_stream_contract.rs::graceful_shutdown_writes_available_terminal_bytes` |
//! | A full MCP stream waits for the relay during graceful shutdown. | concurrency or cancellation | REQ-0663 | `tests/crates/vlied-tests/tests/it/daemon_mcp_stream_contract.rs::shutdown_waits_for_a_reader_to_drain_a_full_stream` |
//! | The shared deadline bounds terminal writes even to a ready stream. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/daemon_mcp_stream_contract.rs::an_expired_shutdown_deadline_refuses_even_a_ready_stream` |
//! | A stopped MCP stream releases a blocked reader or writer. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/daemon_mcp_stream_contract.rs::a_stop_ends_a_blocked_read_and_a_blocked_write` |
//! | Build reports finish when the worker leaves even if its stream stays open. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/daemon_mcp_sync_contract.rs::a_report_ends_while_its_stream_is_held_open` |
//! | A build report can finish after its stream has already ended. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/daemon_mcp_sync_contract.rs::a_report_outlives_its_stream` |
//! | An editor that does not answer an overlay query remains registered. | concurrency or cancellation | REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::a_worker_that_does_not_answer_refuses_and_stays_registered` |
//! | Live endpoints select each distinct writer once, in registration order. | a pure data structure or algorithm | REQ-0650, REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::shared_editor_writers_are_selected_once_in_registration_order` |
//! | A malformed overlay answer is refused without removing the editor. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::an_unreadable_answer_refuses_and_stays_registered` |
//! | An oversized overlay query is refused without removing the editor. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::a_query_too_large_to_send_refuses_and_stays_registered` |
//! | An editor that disconnects holds no overlays. | concurrency or cancellation | REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::a_worker_that_leaves_holds_nothing` |
//! | A draining daemon asks editors for overlays until they leave. | concurrency or cancellation | REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::a_draining_daemon_still_asks_and_then_lets_go` |
//! | A listener conflict is reported. | an error path that no source file can reach | REQ-6222 | `../../tests/it/daemon/address.rs::a_listener_that_cannot_be_is_reported` |
//! | A foreground daemon serves its configured address. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address.rs::a_foreground_daemon_serves_its_address` |
//! | A worker inherits the caller terminal state. | configuration, project-model or command-line parsing | REQ-0768 | `tests/crates/vlied-tests/tests/it/daemon_worker_contract.rs::worker_handoff_forwards_stdout_and_stderr_terminal_state` |
//! | A worker receives the same interrupt as a standalone command. | concurrency or cancellation | REQ-8265 | `../../tests/it/daemon/ends.rs::an_interrupt_ends_a_call_as_it_ends_a_run_without_the_daemon` |
//! | Fragmented LSP frames translate and round trip URI values and keys. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::translates_fragmented_messages_and_edit_keys` |
//! | A fragmented CLI output stream preserves multiline edit text. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::display_stream_keeps_multiline_edits_together` |
//! | Child trace spans are clamped to their parent when truncated. | a pure data structure or algorithm | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::a_child_span_never_ends_after_its_parent_once_truncated` |
//! | Anonymous pipes preserve arbitrary bytes in both directions and deliver EOF. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/transport_pipes.rs::pipes_transfer_binary_data_and_end_at_eof` |
//! | Nested stdout scopes restore the outer redirection on drop. | a pure data structure or algorithm | REQ-0760 | `tests/crates/vlied-tests/tests/it/output_streams.rs::nested_stdout_scopes_restore_the_original_writer` |
//! | A failed stdout write returns exit code 2. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/output_streams.rs::a_closed_stdout_pipe_returns_the_failed_run_code` |
//! | Growing and shrinking allocations keep alignment and retained bytes, and zeroed allocation is zeroed. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/allocator_contract.rs::allocation_resize_preserves_alignment_and_contents` |
//! | Failed allocation and resize attempts count as requests but leave live bytes and attributed successful allocations intact. | an error path that no source file can reach | REQ-9885 | `tests/crates/vlied-tests/tests/allocator_contract.rs::failed_allocations_do_not_change_live_bytes` |
//! | Worker heap purging leaves live allocations intact. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/allocator_contract.rs::purge_on_each_worker_preserves_live_allocations` |
//! | Per-file timing JSON round trips control characters and Unicode paths. | property over generated input | — | `tests/crates/vlied-tests/tests/it/timing_output_contract.rs::timing_json_lines_round_trip_file_names` |
//! | An unreadable call output stream fails the command. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/transport_streams.rs::unreadable_output_is_a_stream_failure` |
//! | A client that is behind with its output still gets its input to the call. | concurrency or cancellation | REQ-9812 | `tests/crates/vlied-tests/tests/it/transport_streams.rs::input_passes_a_client_that_is_behind_with_its_output` |
//! | The answer to an invalid message goes between two messages of the server. | concurrency or cancellation | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_streams.rs::an_answer_goes_between_two_messages_of_the_server` |
//! | PSI samples reject missing, negative and overflowing totals. | configuration, project-model or command-line parsing | REQ-0765 | `tests/crates/vlied-tests/tests/it/daemon_pressure_linux_contract.rs::stall_totals_handle_boundaries_and_malformed_samples` |
//! | Linux PSI reads only bounded, complete regular-file samples, and a FIFO override cannot block opening. | error path that no source file can reach | REQ-0765 | `tests/crates/vlied-tests/tests/it/daemon_pressure_linux_contract.rs::pressure_file_samples_are_bounded_and_complete` |
//! | Serial file analysis subtracts stub decode and saturates at zero. | a pure data structure or algorithm | REQ-3910 | `tests/crates/vlied-tests/tests/it/check_engine.rs::file_analysis_serial_subtracts_decode_and_saturates` |
//! | Pooled file analysis and throughput use wall time even when decode effort exceeds it. | a pure data structure or algorithm | REQ-3910 | `tests/crates/vlied-tests/tests/it/check_engine.rs::file_analysis_parallel_preserves_wall_time` |
//! | The log relay retries interrupted reads, preserves the preceding output and propagates other failures. | an error path that no source file can reach | REQ-0764 | `tests/crates/vlied-tests/tests/it/rotating_log.rs::relay_retries_interrupted_reads_and_reports_other_read_errors` |
//! | The engine accepts only the documented invocation forms. | configuration, project-model or command-line parsing | REQ-0768 | `tests/it/main.rs::only_the_invocation_forms_run` |
//! | A mismatched client build executes no command. | configuration, project-model or command-line parsing | REQ-0768 | `tests/it/main.rs::a_client_of_another_build_runs_nothing` |
//! | A mismatched client build starts no daemon. | configuration, project-model or command-line parsing | REQ-0768 | `tests/it/main.rs::a_client_of_another_build_starts_no_daemon` |
//! | Malformed daemon startup options are refused. | configuration, project-model or command-line parsing | REQ-0761 | `tests/it/main.rs::a_malformed_daemon_start_is_refused` |
//! | Engine usage errors name the client program. | configuration, project-model or command-line parsing | REQ-0731 | `tests/it/main.rs::oneshot_reports_usage_errors_as_vlie` |
//! | A cancelled check exits 2 and reports a failure. | concurrency or cancellation | REQ-3227 | `tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs::a_canceled_check_exits_2_with_an_error_line` |
//! | A worker panic exits 2 even if stderr writes fail. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs::a_worker_panic_exits_2` |
//! | A worker that returns preserves the command exit code. | a pure data structure or algorithm | REQ-3227 | `tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs::a_worker_that_returns_exits_with_its_code` |
//! | Watch exits 2 when either result stream fails. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs::watch_exits_2_when_either_output_stream_fails` |
//! | All command usage errors exit 2. | configuration, project-model or command-line parsing | REQ-3227 | `../../tests/it/exit_codes.rs::a_usage_error_exits_2_in_every_command` |
//! | Text output uses one-indexed positions. | a pure data structure or algorithm | REQ-8867 | `tests/crates/vlied-tests/tests/it/output_formats.rs::text_format_reports_one_indexed_line_and_col` |
//! | Compact output has eight plain fields with one-indexed positions. | a pure data structure or algorithm | REQ-3214 | `tests/crates/vlied-tests/tests/it/output_formats.rs::compact_format_emits_one_indexed_eight_field_lines_with_no_ansi` |
//! | Compilation diagnostics maintain compact output shape. | a pure data structure or algorithm | REQ-3214, REQ-9996 | `tests/crates/vlied-tests/tests/it/output_formats.rs::compact_format_preserves_shape_for_compilation_diagnostics` |
//! | Text compilation diagnostics name the module with no line. | a pure data structure or algorithm | REQ-9996 | `tests/crates/vlied-tests/tests/it/output_formats.rs::a_compilation_diagnostic_prints_its_module_and_no_line` |
//! | JSON emits one valid object per diagnostic with zero-indexed positions. | a pure data structure or algorithm | REQ-3212, REQ-3213 | `tests/crates/vlied-tests/tests/it/output_formats.rs::json_format_emits_one_valid_object_per_line_with_zero_indexed_range` |
//! | JSON diagnostic schema keys are stable. | a pure data structure or algorithm | REQ-3212 | `tests/crates/vlied-tests/tests/it/output_formats.rs::json_schema_keys_are_pinned` |
//! | SARIF schema keys are stable. | a pure data structure or algorithm | REQ-3228 | `tests/crates/vlied-tests/tests/it/output_formats.rs::sarif_schema_keys_are_pinned` |
//! | JSON and SARIF report unnecessary tags. | a pure data structure or algorithm | REQ-3212, REQ-3228 | `tests/crates/vlied-tests/tests/it/output_formats.rs::json_and_sarif_carry_the_unnecessary_tag` |
//! | SARIF reports compilation module names. | a pure data structure or algorithm | REQ-9996, REQ-3228 | `tests/crates/vlied-tests/tests/it/output_formats.rs::sarif_compilation_result_names_its_module` |
//! | SARIF fingerprints are stable across operating systems and versions. | a pure data structure or algorithm | REQ-3216 | `tests/crates/vlied-tests/tests/it/output_formats.rs::sarif_fingerprint_is_version_and_os_stable` |
//! | Output positions follow UTF-16 for non-ASCII text. | a pure data structure or algorithm | REQ-3213, REQ-3214 | `tests/crates/vlied-tests/tests/it/output_formats.rs::non_ascii_columns_use_utf16_code_units` |
//! | All formats preserve the stdin path. | a pure data structure or algorithm | REQ-3217 | `tests/crates/vlied-tests/tests/it/output_formats.rs::stdin_path_is_preserved_across_all_formats` |
//! | All formats are independent of input diagnostic order. | a pure data structure or algorithm | REQ-3216 | `tests/crates/vlied-tests/tests/it/output_formats.rs::all_formats_are_deterministic_regardless_of_input_order` |
//! | Format selection dispatches to the built-in formatter. | configuration, project-model or command-line parsing | REQ-8869 | `tests/crates/vlied-tests/tests/it/output_formats.rs::output_format_render_dispatches_to_the_matching_formatter` |
//! | All format names parse in lowercase. | configuration, project-model or command-line parsing | REQ-8869 | `tests/crates/vlied-tests/tests/it/output_formats.rs::output_format_value_enum_parses_lowercase_names` |
//! | All formats record source provenance including clean files. | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlied-tests/tests/it/output_formats.rs::check_provenance_covers_clean_files_in_every_format` |
//! | GitHub output maps severity and position and escapes properties and messages. | a pure data structure or algorithm | REQ-8857 | `tests/crates/vlied-tests/tests/it/output_formats/ci_formats.rs::github_format_escapes_properties_and_multiline_messages` |
//! | GitLab schema and severity mapping include compilation diagnostics. | a pure data structure or algorithm | REQ-8857, REQ-9996 | `tests/crates/vlied-tests/tests/it/output_formats/ci_formats.rs::gitlab_format_schema_keys_severities_and_compilation_diagnostics_are_pinned` |
//! | GitLab fingerprints distinguish same-range findings independently of their order. | a pure data structure or algorithm | REQ-3216, REQ-8857 | `tests/crates/vlied-tests/tests/it/output_formats/ci_formats.rs::gitlab_fingerprints_are_unique_and_order_independent_on_same_range_same_code` |
//! | Doctor reports a missing JDK in an empty discovery environment. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::cli_report_finds_no_jdk_in_an_empty_search_environment` |
//! | The init template as written sets no configuration values. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/init_output.rs::template_as_written_sets_nothing` |
//! | Uncommenting the init template yields the resolver defaults. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/init_output.rs::template_defaults_match_the_resolver_defaults` |
//! | Init refuses to overwrite an existing configuration. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/init_output.rs::write_refuses_to_overwrite` |
//! | Benchmark minima and spreads describe the measured sample. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::min_spread_reports_the_minimum_and_the_range_above_it` |
//! | Benchmark cache resetting preserves unrelated project data. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::resetting_startup_caches_clears_previous_runs_and_preserves_other_project_data` |
//! | CST dump rejects undecodable binary input. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/cst_dump_engine.rs::binary_input_is_undecodable` |
//! | CST dump failures exit 2 without a partial output. | an error path that no source file can reach | REQ-3227 | `../../tests/it/check_cli.rs::dump_cst_failures_exit_two_with_an_error_and_no_output` |
//! | Script writer refusals identify the override and preserve sources. | an error path that no source file can reach | REQ-6221 | `tests/crates/vlied-tests/tests/it/script_cli_contract.rs::writer_refusals_name_the_cli_override_and_preserve_sources` |
//! | Build model sync timing identifies every outcome. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/project_output.rs::sync_timing_note_reflects_each_model_sync_outcome` |
//! | Trust errors include the underlying error chain. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/project_output.rs::format_error_chain_includes_underlying_trust_error_sources` |
//! | Navigation limits and answers agree in daemon and standalone runs. | incremental recomputation | REQ-0720, REQ-0722 | `../../tests/it/navigation_cli.rs::navigation_cli_limits_and_daemon_parity` |
//! | Missing fixes exit 3 without applying an edit. | an error path that no source file can reach | — | `../../tests/it/fix_cli.rs::fix_missing_identifier_or_non_diagnostic_position_exits_3` |
//! | A rejected rename of synthetic members does not modify source. | an error path that no source file can reach | REQ-6221 | `../../tests/it/rename_cli.rs::rename_refuses_synthetic_members_without_editing_their_source` |
//! | Standalone runs have no daemon editor buffers or provenance. | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlied-tests/tests/it/worker_client_engine.rs::standalone_workers_have_no_daemon_buffers` |
//! | Foreground settings parse in either order and reject duplicate and incomplete options. | configuration, project-model or command-line parsing | REQ-0761 | `tests/crates/vlied-tests/tests/it/daemon_invocation_contract.rs::foreground_options_are_order_independent_and_reject_duplicates` |
//! | Timing output propagates write and flush failures to the reporting boundary. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/timing_output_contract.rs::timing_writer_reports_write_and_flush_failures` |
//! | A full trace queue cannot discard the final loss-count marker. | concurrency or cancellation | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::trace_finish_delivers_the_loss_marker_after_a_full_queue` |
//! | LSP headers at the size limit accept every delimiter split and oversized headers fail. | property over generated input | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::maximum_lsp_header_accepts_every_delimiter_split` |
//! | Text rendering of JSON findings converts the full unsigned position range without overflow. | a pure data structure or algorithm | REQ-8867 | `tests/crates/vlied-tests/tests/it/output_formats.rs::text_of_json_handles_the_full_unsigned_position_range` |
//! | Concurrent calls write only to their own thread-local stdout. | concurrency or cancellation | REQ-0760 | `tests/crates/vlied-tests/tests/it/output_streams.rs::concurrent_stdout_scopes_keep_their_own_writers` |
//! | A protocol error refuses subsequent overlay queries while the worker remains registered. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs::a_protocol_error_refuses_every_later_query_while_the_worker_runs` |
//! | Delta-attached siblings persist item trees in their own workspace store. | incremental recomputation | REQ-6223 | `tests/crates/vlied-tests/tests/it/daemon_host_contract.rs::delta_attached_sibling_persists_item_trees_to_its_workspace_store` |
//! | Confined mapped check and token scope select the requested workspace. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_check_and_scoped_token` |
//! | Confined overlays accept stdin and enforce their workspace paths. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_overlay_accepts_files_and_stdin_and_confines_targets` |
//! | Confined checks reject paths and symlinks outside the root. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_check_refuses_an_outside_file_and_symlink` |
//! | Confined LSP sessions map diagnostics, definitions and edits. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_lsp_diagnostics_definitions_and_edits` |
//! | Confined LSP sessions reject unmapped and symlink URIs. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_lsp_refuses_unmapped_and_symlink_uris` |
//! | Confined formatter lookup and writes stay within the workspace. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_formatter_keeps_project_lookup_inside_root_and_refuses_git` |
//! | Confined navigation targets are translated and policy checked. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_navigation_translates_and_confines_targets` |
//! | Confined transforms keep diff and apply targets within the root. | configuration, project-model or command-line parsing | REQ-6222 | `../../tests/it/daemon/address/mapped.rs::mapped_transform_confines_diff_and_apply` |
//! | Confined command reads and writes refuse paths replaced by links or FIFOs. | concurrency or cancellation | REQ-8259 | `tests/confined_commands.rs::confined_commands_refuse_replaced_paths` |
//! | Semantic and exploration-only scripts trace admission, work and reply; analysis stages carry the request ID. | concurrency or cancellation | REQ-0775 | `../../tests/it/daemon/trace.rs::in_process_scripts_trace_admission_work_and_reply` |
//! | Generated LSP frames are independent of their chunk splits and retain escaped Unicode data. | property over generated input | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::lsp_frame_parser_round_trips_generated_messages_at_all_splits` |
//! | Invalid lengths, truncated frames and unterminated oversized headers fail. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::lsp_frame_parser_rejects_malformed_and_truncated_frames` |
//! | An invalid message of a confined client is answered and not passed on. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::an_invalid_message_of_the_client_is_answered_and_not_passed_on` |
//! | An invalid response of a confined client ends the server request it answers. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::an_invalid_response_of_the_client_ends_the_request_it_answers` |
//! | An error report that cannot be translated is dropped without an answer. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::an_unreadable_report_is_dropped` |
//! | An invalid message of a confined server ends the request it answers. | an error path that no source file can reach | REQ-9810 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::an_invalid_message_of_the_server_ends_the_request_it_answers` |
//! | LSP object keys that translate to the same URI are refused. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::lsp_translation_rejects_duplicate_translated_uri_keys` |
//! | Mapped text framing delivers ordinary bracketed lines and rejects invalid encoding. | an error path that no source file can reach | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::display_stream_delivers_plain_bracketed_lines_and_rejects_invalid_utf8` |
//! | The CLI display record limit applies even when the record ends in the current chunk. | property over generated input | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::display_stream_rejects_a_complete_record_past_its_limit` |
//! | Generated pretty and compact JSON records retain edit text and path translation across arbitrary chunks and are delivered before EOF. | property over generated input | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_path_stream.rs::display_stream_preserves_generated_pretty_and_compact_records` |
//! | Listener grant roots are canonicalized and deduplicated and must be directories. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_listening.rs::root_policy_canonicalizes_deduplicates_and_requires_directories` |
//! | Malformed and non-UTF-8 listener addresses and token roots without TCP are refused. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlied-tests/tests/it/transport_listen.rs::listener_rejects_malformed_addresses_and_invalid_token_roots` |
//! | Worker buffer requests preserve typed replies and distinguish missing, unexpected and refused responses. | an error path that no source file can reach | REQ-0767 | `tests/crates/vlied-tests/tests/it/worker_request_contract.rs::worker_buffer_requests_distinguish_success_refusal_and_unexpected_replies` |
//! | Timing summaries rank file costs and report concentration, and zero-time summaries skip ranking entirely. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/timing_output_contract.rs::timing_summary_orders_files_and_handles_zero_wall_time` |
//! | Phase timing reports include the forcing pass when enabled. | a pure data structure or algorithm | REQ-3912 | `../../tests/it/smoke.rs::check_reports_the_forcing_pass_under_vlie_phases` |
//! | Allocation reporting is opt-in and its empty or populated counts are finite. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/allocator_contract.rs::allocation_statistics_are_opt_in_and_finite` |
//! | Trace startup refuses a relative path, unwritable target and overlapping recording. | an error path that no source file can reach | REQ-0775 | `tests/crates/vlied-tests/tests/it/trace_recording.rs::inactive_trace_layer_keeps_max_level_off_and_records_when_active` |
//! | Live trace requests correlate across clients, workers and concurrent cancellation. | concurrency or cancellation | REQ-0775 | `../../tests/it/daemon/trace.rs::concurrent_requests_correlate_across_client_daemon_and_trace` |
//! | Trace recording accepts existing LSP sessions and correlates their analysis stages. | concurrency or cancellation | REQ-0775 | `../../tests/it/daemon/trace.rs::in_process_lsp_session_traces_workspace_and_stage_spans` |
//! | Trace control handles lifecycle and argument edge cases. | configuration, project-model or command-line parsing | REQ-0775 | `../../tests/it/daemon/trace.rs::daemon_trace_lifecycle_and_edge_cases` |
//!
//! | Daemon startup reports early child exit and kills a child at its readiness deadline. | an error path that no source file can reach | REQ-0761 | `tests/crates/vlied-tests/tests/it/daemon_launch_contract.rs::startup_reports_early_exit_and_expired_deadline` |
//! | A session retains the outcome or returns exit 2 when its sender closes. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/daemon_session_contract.rs::a_session_delivers_its_outcome_or_failed_run_when_sender_disappears` |
//! | Each session stop kind signals its owner, and repeated stops are harmless. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/daemon_session_contract.rs::every_session_stop_variant_signals_its_owner_once` |
//! | A finite command that does not read input leaves the input of its caller alone. | concurrency or cancellation | REQ-0722 | `../../tests/it/daemon/parity.rs::a_command_leaves_input_it_does_not_read` |
//!
//! | Complete mapped JSON records preserve source and edit fields. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/path_translation.rs::translates_structured_paths_without_editing_source_content` |
//! | Relativization keeps outside paths unchanged and names nested stdin verbatim. | a pure data structure or algorithm | REQ-3217 | `tests/crates/vlied-tests/tests/it/diagnostics_engine.rs::relativize_keeps_outside_paths_and_nested_stdin` |
//! | Stale model diagnostics honor anchor resolution and minimum severity filtering. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlied-tests/tests/it/diagnostics_engine.rs::stale_model_diagnostic_respects_anchors_and_min_severity` |
//! | Stdin quickfix code action edits rekey the checked document URI to `<stdin>`. | a pure data structure or algorithm | REQ-3225 | `tests/crates/vlied-tests/tests/it/diagnostics_engine.rs::name_stdin_edits_rekeys_document_uri_to_stdin` |
//! | Related location resolution omits files absent from the database. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/diagnostics_engine.rs::resolve_related_drops_missing_files` |
//! | Effective baseline loading handles ignore, override, and missing configured files. | configuration, project-model or command-line parsing | REQ-3221 | `tests/crates/vlied-tests/tests/it/load_engine.rs::load_effective_baseline_handles_ignore_override_and_missing_file` |
//! | Cancellable workspace loads return Cancelled when interrupted. | concurrency or cancellation | REQ-3227 | `tests/crates/vlied-tests/tests/it/load_engine.rs::load_until_returns_cancelled_when_already_cancelled` |
//! | Check timings sum every phase and throughput handles zero duration. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/check_engine.rs::check_timings_total_and_zero_duration_throughput` |
//! | Base-ref checks return Cancelled instead of unwinding when interrupted. | concurrency or cancellation | REQ-3227 | `tests/crates/vlied-tests/tests/it/check_engine.rs::check_base_returns_cancelled_when_already_cancelled` |
//! | Text output with color emits ANSI labels for all severities and compilation diagnostics. | a pure data structure or algorithm | REQ-8867 | `tests/crates/vlied-tests/tests/it/output_formats.rs::text_format_with_color_emits_ansi_for_all_severities_and_compilation_diagnostics` |
//! | Empty diagnostic inputs render cleanly in every output format. | a pure data structure or algorithm | REQ-3212 | `tests/crates/vlied-tests/tests/it/output_formats.rs::empty_diagnostics_render_cleanly_across_all_formats` |
//! | All four severities map consistently across text, compact, JSON, and SARIF. | a pure data structure or algorithm | REQ-3228 | `tests/crates/vlied-tests/tests/it/output_formats.rs::all_four_severities_map_correctly_in_text_compact_json_and_sarif` |
//! | Deprecated tags and javac lint rules appear in JSON and SARIF output. | a pure data structure or algorithm | REQ-3212, REQ-3228 | `tests/crates/vlied-tests/tests/it/output_formats.rs::deprecated_tag_and_non_null_rule_are_emitted_in_json_and_sarif` |
//! | CRLF source files resolve accurate line and column positions. | a pure data structure or algorithm | REQ-3213, REQ-3214 | `tests/crates/vlied-tests/tests/it/output_formats.rs::crlf_sources_resolve_accurate_lines_and_columns` |
//! | Compact output normalizes multiline messages and pins compilation positions to 1:1:1:1. | a pure data structure or algorithm | REQ-3214, REQ-9996 | `tests/crates/vlied-tests/tests/it/output_formats.rs::compact_sanitizes_multiline_messages_and_pins_compilation_position_to_ones` |
//! | Multi-compilation views label diagnostic messages across formats. | a pure data structure or algorithm | REQ-3212 | `tests/crates/vlied-tests/tests/it/output_formats.rs::multi_compilation_views_label_messages_across_formats` |
//! | JSON-to-text conversion handles non-numeric, negative, and overflowing positions. | a pure data structure or algorithm | REQ-8867 | `tests/crates/vlied-tests/tests/it/output_formats.rs::text_of_json_handles_non_numeric_negative_and_overflow_positions` |
//! | Conflicting text provenance entries deduplicate by normalized path keeping the latest. | a pure data structure or algorithm | REQ-0767 | `tests/crates/vlied-tests/tests/it/output_formats.rs::duplicate_and_conflicting_text_sources_are_deduplicated_keeping_last` |
//! | GitHub workflow escaping eliminates control and delimiter characters on generated inputs. | property over generated input | REQ-8857 | `tests/crates/vlied-tests/tests/it/output_github_property.rs::github_escaping_property_eliminates_control_and_delimiter_characters` |
//! | Diagnostic fingerprints are 16 lowercase hex digits and separator-invariant on generated inputs. | property over generated input | REQ-3216 | `tests/crates/vlied-tests/tests/it/output_formats.rs::diagnostic_fingerprint_property_is_16_hex_and_separator_invariant` |
//! | Baseline suppression consumes duplicate occurrences in report order without mutating the baseline. | a pure data structure or algorithm | REQ-3221 | `tests/crates/vlied-tests/tests/it/baseline_output.rs::suppress_baseline_consumes_duplicates_in_report_order_and_is_reusable` |
//! | Text fix lines handle empty inputs, missing IDs, overflow thresholds, and hyphen-prefixed paths. | a pure data structure or algorithm | REQ-0733 | `tests/crates/vlied-tests/tests/it/output_fix_lines.rs::fix_lines_edge_cases_cover_empty_missing_id_threshold_and_hyphen_paths` |
//! | Shell quoting preserves arbitrary UTF-8 strings on generated inputs. | property over generated input | REQ-0733 | `tests/crates/vlied-tests/tests/it/output_fix_lines.rs::shell_quote_property_round_trips_arbitrary_strings` |
//! | Three or more identical GitLab diagnostics receive distinct stable fingerprints. | a pure data structure or algorithm | REQ-3216, REQ-8857 | `tests/crates/vlied-tests/tests/it/gitlab_output.rs::three_or_more_identical_collisions_get_distinct_stable_fingerprints` |
//! | GitLab provenance deduplicates conflicting text sources keeping the latest. | a pure data structure or algorithm | REQ-0767, REQ-8857 | `tests/crates/vlied-tests/tests/it/gitlab_output.rs::document_deduplicates_conflicting_text_sources_keeping_last` |
//! | Result limiting handles empty inputs, no limit, boundaries, and end/module tie-breakers. | a pure data structure or algorithm | REQ-0727, REQ-0728 | `tests/crates/vlied-tests/tests/it/output_limit.rs::cut_handles_empty_none_boundaries_and_end_and_module_tie_breakers` |
//! | Result limiting keeps the exact top-K diagnostics in report order on generated inputs. | property over generated input | REQ-0727, REQ-0728 | `tests/crates/vlied-tests/tests/it/output_limit_property.rs::cut_property_keeps_exact_top_k_in_original_relative_order` |
//! | SARIF message text is path-translated while snippet and document text remain untouched. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/path_translation.rs::sarif_message_text_is_translated_while_snippet_and_document_text_are_skipped` |
//! | An empty path map leaves output text unchanged. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/path_translation.rs::empty_path_map_returns_input_unchanged` |
//! | Non-JSON bracketed lines translate without corrupting following lines. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/path_translation.rs::non_json_bracketed_lines_translate_without_breaking_subsequent_lines` |
//! | Path translation is total and idempotent over generated text and JSON inputs. | property over generated input | REQ-6222 | `tests/crates/vlied-tests/tests/it/path_translation.rs::translate_property_idempotent_and_total_on_arbitrary_inputs` |
//! | Check baseline failure formatting includes the full error chain. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs::check_failure_exit_prints_baseline_error_chain` |
//! | Worker terminal state applies client handoff TTY overrides. | configuration, project-model or command-line parsing | REQ-0768 | `tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs::terminal_state_applies_handoff_overrides` |
//! | Daemon invocation options reject duplicate listen or token-file flags and accept root policies. | configuration, project-model or command-line parsing | REQ-0761 | `tests/crates/vlied-tests/tests/it/daemon_invocation_contract.rs::options_rejects_duplicate_listen_and_token_file_and_handles_root_flags` |
//! | CST dump rejects missing files with a read error. | an error path that no source file can reach | REQ-3220 | `tests/crates/vlied-tests/tests/it/cst_dump_engine.rs::missing_file_returns_read_error` |
//! | CST dump rejects unsupported extensions without reading the file. | an error path that no source file can reach | REQ-3220 | `tests/crates/vlied-tests/tests/it/cst_dump_engine.rs::unsupported_extension_returns_unsupported_language_without_reading` |
//! | CST dump rejects invalid UTF-8 input as undecodable. | an error path that no source file can reach | REQ-3220 | `tests/crates/vlied-tests/tests/it/cst_dump_engine.rs::invalid_utf8_is_undecodable` |
//! | CST dump propagates output write errors. | an error path that no source file can reach | REQ-3220 | `tests/crates/vlied-tests/tests/it/cst_dump_engine.rs::failing_writer_returns_write_error` |
//! | CST dump emits valid lossless JSON trees over generated Java and Kotlin inputs. | property over generated input | REQ-3220 | `tests/crates/vlied-tests/tests/it/cst_dump_engine.rs::varied_java_and_kotlin_inputs_produce_valid_lossless_json_trees` |
//! | Doctor store sizing sums nested files and tolerates missing directories. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::store_size_sums_nested_files_and_returns_none_when_missing` |
//! | Doctor model section reports newer schemas, failed builds, and corrupt JSON. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::model_section_reports_newer_schema_failed_builds_and_corrupt_json` |
//! | Doctor build-tool section handles Bazel and unknown workspaces. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::build_tool_handles_bazel_and_unknown_workspaces` |
//! | Doctor network section skips proxy warnings for Bazel and unknown workspaces. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::network_skips_proxy_warning_for_bazel_and_unknown` |
//! | Doctor analysis platform records the underlying error for an unreadable JDK. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::analysis_platform_records_unreadable_jdk_error` |
//! | Doctor configuration warns when a workspace daemon section is ignored. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/doctor_public.rs::configuration_warns_when_daemon_section_is_ignored` |
//! | Init renders Java version alone inside an opened project table. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/init_output.rs::java_version_alone_opens_the_project_table` |
//! | Init renders Gradle and Bazel build-system override headers. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/init_output.rs::build_system_override_renders_gradle_and_bazel_headers` |
//! | Init write reports missing target directories as NotFound. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/init_output.rs::write_into_missing_directory_returns_not_found` |
//! | Workspace benchmark rejects missing project directories without creating cache folders. | an error path that no source file can reach | — | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::run_workspace_rejects_missing_project_dir_without_creating_cache` |
//! | Workspace benchmark rejects zero timing runs before preparing the workspace. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::run_workspace_rejects_zero_runs_before_setting_up_the_workspace` |
//! | Workspace benchmark child rejects unknown execution modes. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::run_child_rejects_unknown_mode` |
//! | Workspace benchmark report rendering handles empty runs and retained queries. | a pure data structure or algorithm | REQ-9885 | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::render_report_handles_empty_runs_and_retained_queries` |
//! | Workspace benchmark retained figures round trip zero-byte samples with unavailable bytes per KiB. | a pure data structure or algorithm | REQ-9885 | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::retained_report_round_trips_samples_with_zero_source_bytes` |
//! | Workspace benchmark returns no library-symbol stats for an empty classpath. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/workspace_bench.rs::measure_library_symbols_returns_none_for_empty_classpath` |
//! | Background persistence join swallows worker thread panics without propagating. | concurrency or cancellation | — | `tests/crates/vlied-tests/tests/it/load_error_contract.rs::pending_persist_join_swallows_background_panic` |
//! | A script reads the workspace of an editor that names its folder by another path than the canonical one. | incremental recomputation | REQ-6222 | `tests/crates/vlied-tests/tests/it/editor_script.rs::a_script_reads_an_editor_that_names_its_folder_by_another_path` |
//! | Command-side configuration reads for checks and queries run outside the editor writer turn. | concurrency or cancellation | REQ-6222, REQ-0766 | `tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract/sharing.rs::command_configuration_reads_run_on_the_caller` |
//! | A check shares the workspace of an editor that names its folder by another path, also with that folder's own `--config`. | incremental recomputation | REQ-6222 | `tests/crates/vlied-tests/tests/it/editor_script/sharing.rs::a_check_shares_an_editor_that_names_its_folder_by_another_path` |
//! | A configuration above a linked folder is one by each of its paths, for its globs, an editor's workspace and a warm session. | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlied-tests/tests/it/editor_script/sharing.rs::a_configuration_above_a_link_is_one_by_any_of_its_names` |
//! | A check through a link that path globs tell apart from the editor's shares no editor workspace. | incremental recomputation | REQ-6222 | `tests/crates/vlied-tests/tests/it/editor_script/sharing.rs::a_check_through_a_link_with_settings_of_its_own_shares_no_editor` |
//! | A navigation query reads the configuration above a linked folder, on the editor's workspace and on one of its own. | configuration, project-model or command-line parsing | REQ-6222, REQ-8853 | `tests/crates/vlied-tests/tests/it/editor_script/sharing.rs::navigation_reads_the_configuration_above_a_linked_folder` |
//! | A command session stays warm when a call names its root by another path. | incremental recomputation | REQ-6222 | `tests/crates/vlied-tests/tests/it/workspace_session_engine.rs::a_session_stays_warm_when_a_call_names_its_root_by_another_path` |
//! | A rename reads the configuration above a linked root. | configuration, project-model or command-line parsing | REQ-8853 | `tests/crates/vlied-tests/tests/it/rename_cli_contract.rs::run_reads_the_configuration_above_a_linked_root` |
//! | Attached editor checks compute quickfix code actions for text, JSON, and agent formats. | incremental recomputation | REQ-0733, REQ-9801 | `tests/crates/vlied-tests/tests/it/editor_script.rs::attached_editor_check_computes_diagnostic_code_actions_for_text_json_and_agent` |
//! | Script CLI configuration rejects invalid flag and trust combinations. | configuration, project-model or command-line parsing | REQ-0731 | `tests/crates/vlied-tests/tests/it/script_cli_contract.rs::configure_refuses_invalid_flag_and_trust_combinations` |
//! | Script CLI reports unresolvable workspace directories without blaming the script file. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/script_cli_contract.rs::script_file_reports_unresolvable_workspace_root` |
//! | Script CLI output maps target misses to exit 3 and enforces output byte caps. | configuration, project-model or command-line parsing | REQ-0746 | `tests/crates/vlied-tests/tests/it/script_cli_contract.rs::report_output_maps_target_miss_to_exit_3_and_enforces_output_cap` |
//! | Sync reporting selects silent, progress, or agent modes across format, quiet, and TTY settings. | configuration, project-model or command-line parsing | — | `tests/crates/vlied-tests/tests/it/project_output.rs::sync_reporting_for_cli_covers_format_quiet_and_tty_matrix` |
//! | Error chain formatting deduplicates trailing source messages. | a pure data structure or algorithm | — | `tests/crates/vlied-tests/tests/it/project_output.rs::format_error_chain_deduplicates_trailing_source_message` |
//! | Query CLI formats indented and untargeted declaration rows. | a pure data structure or algorithm | REQ-0720 | `tests/crates/vlied-tests/tests/it/query_cli_contract.rs::text_formats_rows_including_indented_and_untargeted_declarations` |
//! | Query CLI omitted-result notices use singular and plural nouns. | a pure data structure or algorithm | REQ-0720 | `tests/crates/vlied-tests/tests/it/query_cli_contract.rs::omitted_notice_uses_singular_and_plural_nouns` |
//! | Query CLI rejects non-directory workspace roots with exit 2. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/query_cli_contract.rs::run_rejects_non_directory_root_with_exit_2` |
//! | Fix CLI returns exit 2 on missing arguments, malformed targets, and non-directory roots. | configuration, project-model or command-line parsing | REQ-3227 | `tests/crates/vlied-tests/tests/it/fix_cli_contract.rs::run_returns_exit_2_for_usage_and_non_directory_errors` |
//! | Rename CLI returns exit 2 for non-directory roots. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/rename_cli_contract.rs::run_returns_exit_2_for_non_directory_root` |
//!
//! ## Review exclusions
//!
//! - Native process, runtime, thread, pipe, listener and filesystem
//!   creation failures in `daemon::launch`, `vlied_transport::pipes`,
//!   `vlied_transport::listen`, `daemon::worker`, `daemon::session` and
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
//!   allocation counters and span attribution are tested in
//!   `vlie-runtime-tests`. The engine's report test covers the opt-in
//!   boundary and finite output.
//!   The feature-enabled failure test uses an impossible layout on 64-bit
//!   targets to avoid relying on available physical memory.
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
//! - Native watcher backend and receiver-thread creation failures leave
//!   periodic reclaim and inspection as the root-removal fallback. True
//!   OS resource exhaustion has no portable deterministic fixture.
//! - Log write and rotation errors depend on the filesystem. The lock,
//!   reopen, relay, and rotation fixtures cover failures with ordinary
//!   filesystem objects; exhausting disk capacity is environment-dependent.
//! - `streams::report` and logging fallbacks deliberately discard a failed
//!   stderr write when there is nowhere else to report it. The stream and
//!   worker-exit tests pin failure status and the absence of a panic.
//! - The synchronous persistence fallback when spawning the background
//!   `vlie-persist` thread fails in `check::run_loaded_check` requires OS
//!   thread-spawn exhaustion and has no deterministic unit fixture; the
//!   synchronous persist path itself is exercised by every non-delta check.

extern crate self as vlied;

pub mod allocator;
pub mod command;
pub mod daemon;
pub mod fix_cli;
pub mod invocation;
pub mod process;
pub mod query_cli;
pub mod rename_cli;
pub mod script_cli;
pub mod timings;

use command::run_command;
use process::{EXIT_ON_PANIC, check_failure_exit, run_watch_command, terminal_state};
use vlie::BUILD_ID;
use vlied_output::{doctor, list_groups, project_cli, streams};

pub mod bench;
pub mod mcp;

pub use vlie_salsa::CallCancellation;
pub use vlied_check::{
    ChangedMode, CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope,
    CheckScopeReport, CheckTimings, FileTiming, Measure, Session, SharingContext, SourceStats,
    Surroundings, TextInput, WatchScope, cst_dump, open_store, read_source, worker_editor_buffers,
    worker_text_sources,
};
pub use vlied_edit_commands::check_fix;
pub use vlied_edit_commands::{editor_session, fix, refactor, transaction};
pub use vlied_engine::{
    EditorRun, QueryError, QueryResult, RunSource, WorkspaceSession, run_check,
    run_check_for_output, run_check_scoped, run_script_with_editor,
};
pub use vlied_navigation::navigation;
pub use vlied_output::{
    FileDiagnostic, RelatedLocation, STDIN_NAME, agent, init, output, relativize,
    stale_model_diagnostic, version,
};
pub use vlied_script_commands::{read_overlays, script};
pub use vlied_watch::{WatchError, WatchOptions, run_check_watch};
