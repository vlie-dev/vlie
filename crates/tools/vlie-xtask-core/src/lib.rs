// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared workspace discovery, GitHub actions, reporting, worktree
//! seeding, slot budgeting, and build-directory sweeping.

//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Actions selects the correct destination and preserves summary lines | port contract | — | `tests/it/actions_api.rs::action_messages_select_the_destination_and_preserve_lines` |
//! | Single-line Actions assignments reject injected output names and values | error path | — | `tests/it/actions_api.rs::action_messages_reject_injected_assignments_before_writing` |
//! | An existing copy destination is never replaced | error path | — | `tests/filesystem_helpers.rs::copies_refuse_an_existing_destination_without_changing_it` |
//! | A partial clone is removed before the fallback | port contract | — | `tests/it/filesystem_api.rs::a_failed_reflink_removes_partial_output_before_falling_back` |
//! | In-memory recursive traversal follows aliases and refuses cycles and special entries | port contract | REQ-9420 | `tests/it/filesystem_api.rs::recursive_copy_follows_distinct_aliases_but_refuses_cycles_and_special_entries` |
//! | Both filesystems check the resolved ancestry before creating a copy | port contract | REQ-9420 | `tests/filesystem_helpers.rs::copy_checks_resolved_ancestry_after_parent_components` |
//! | Both filesystems resolve a link before its following parent component | port contract | REQ-9420 | `tests/filesystem_helpers.rs::copy_resolves_a_link_before_its_following_parent_component` |
//! | A linked source directory cannot turn the new destination into input | error path | REQ-9420 | `tests/filesystem_helpers.rs::a_link_to_the_copy_parent_cannot_turn_output_into_input` |
//! | Directory readers agree on ordinary files and missing paths | port contract | — | `tests/filesystem_helpers.rs::readers_agree_on_files_directories_and_missing_paths` |
//! | Writable filesystems agree on copy, append, move and removal | port contract | REQ-9420 | `tests/filesystem_helpers.rs::writable_filesystems_agree_on_copy_append_move_and_remove` |
//! | File metadata and directory replacement agree with native operations | port contract | REQ-9420 | `tests/filesystem_helpers.rs::writable_filesystems_agree_on_metadata_and_directory_replacement` |
//! | File and link renames and executable permissions agree with native operations | port contract | REQ-9420 | `tests/filesystem_helpers.rs::writable_filesystems_agree_on_link_renames_and_executable_permissions` |
//! | Native copy arguments and partial-copy cleanup match the scripted transport | port contract | — | `tests/it/adapters.rs::copy_program_arguments_and_fallback_match_the_scripted_copy_port` |
//! | GitHub API lists flatten pages in order | port contract | — | `tests/it/github_api.rs::github_reads_all_paginated_items_and_sends_the_repository_path` |
//! | GitHub requests retry only transient failures up to three attempts | port contract | — | `tests/it/github_api.rs::github_retries_only_nonclient_failures_and_stops_at_three_attempts` |
//! | GitHub resource creation is attempted once | port contract | REQ-9420 | `tests/it/github_api.rs::github_post_is_sent_once_even_after_an_ambiguous_server_error` |
//! | Native GitHub requests preserve the scripted command arguments, body and responses | port contract | — | `tests/it/adapters.rs::github_program_arguments_bodies_and_results_match_the_scripted_transport` |
//! | GitHub request input and response streams cannot block each other on full pipes | concurrency or cancellation | — | `tests/it/adapters.rs::github_pipe_drains_output_while_writing_the_request` |
//! | Executable lookup uses path order | port contract | — | `tests/it/process_api.rs::executable_search_checks_candidates_in_path_order` |
//! | Bounded child waits stop at the deadline and reap the child | port contract | — | `tests/it/process_api.rs::bounded_wait_clamps_backoff_to_the_deadline_and_kills_then_reaps` |
//! | Scripted and native waits preserve completed status and reap expired children | port contract | — | `tests/it/adapters.rs::scripted_and_native_child_deadlines_return_completed_status_and_reap_timeouts` |
//! | A completed channel message is accepted even at an elapsed deadline | concurrency or cancellation | — | `tests/it/process_api.rs::completed_channel_messages_win_at_deadline_without_waiting` |
//! | Failed pipeline reports publish all files before returning their verdict | port contract | — | `tests/it/report_publication.rs::a_failed_report_publishes_all_files_before_returning_its_verdict` |
//! | All pipeline commands stamp the run and publish the same files as the report sink | port contract | — | `tests/it/report_publication.rs::directory_and_memory_sinks_publish_the_same_reports_for_every_command` |
//! | Byte counts round to decimal megabytes through the maximum integer value | error path | REQ-9420 | `tests/it/report_api/sections.rs::the_summary_rounds_byte_counts_at_the_u64_limit` |
//! | An expected artifact holds a record of each required kind | pure data structure or algorithm | — | `tests/it/report_api/sections.rs::an_artifact_must_hold_every_record_of_its_job` |
//! | Oracle artifact shard names must have consistent valid totals | error path | REQ-9420 | `tests/it/report_api/sections.rs::invalid_oracle_shard_names_and_inconsistent_totals_are_reported` |
//! | Malformed artifact counts cannot overflow a report | error path | REQ-9420 | `tests/it/report_api/sections.rs::malformed_artifact_counts_and_durations_never_overflow_the_report` |
//! | LSP framing reads adjacent UTF-8 frames independently | port contract | REQ-9420 | `tests/it/rpc_api.rs::lsp_round_trips_adjacent_utf8_frames_without_consuming_the_next` |
//! | An unreadable artifact becomes a report finding | error path | — | `tests/it/report_api.rs::a_file_that_does_not_parse_is_an_error` |
//! | Legacy corpus records without a baseline flag are interpreted as baseline comparisons | configuration, project-model or command-line parsing | — | `tests/it/report_api.rs::older_corpus_records_default_to_a_present_baseline` |
//! | Malformed snapshots fail and incompatible versions warn | configuration, project-model or command-line parsing | — | `tests/it/report_api/comparison.rs::a_previous_snapshot_may_be_absent_and_not_malformed` |
//! | Markdown data stays within its table cell | pure data structure or algorithm | — | `tests/it/report_api.rs::a_name_from_the_data_stays_in_its_cell` |
//! | Performance budgets judge fastest times and highest counts | pure data structure or algorithm | REQ-3920 | `tests/it/report_api.rs::a_budget_judges_the_fastest_run_and_the_highest_count` |
//! | The report has its versioned serialized shape | configuration, project-model or command-line parsing | — | `tests/it/report_api/sections.rs::the_report_has_the_documented_shape` |
//! | Resource shares reserve host headroom and the minimum jobs | pure data structure or algorithm | — | `tests/it/resource_budget.rs::fair_share_reserves_host_headroom_and_two_jobs` |
//! | A busy second profile releases the first guard | concurrency or cancellation | REQ-9420 | `tests/it/lock_inputs.rs::a_busy_second_profile_lock_releases_the_first` |
//! | Scripted and native advisory locks use the same opening policies and guard lifetimes | port contract | — | `tests/it/adapters.rs::advisory_locks_and_scripted_guards_share_opening_and_lifetime_contracts` |
//! | Lease publication counts only published peers | port contract | REQ-9420 | `tests/it/lease_inputs.rs::lease_publication_counts_only_published_peers_and_cleans_unlocked_entries` |
//! | Every acquired build slot is exclusive | concurrency or cancellation | — | `tests/it/slots_api.rs::build_slot_guard_acquires_distinct_slots` |
//! | The sweep keeps equal newest variants and the cutoff boundary | pure data structure or algorithm | — | `tests/it/sweep_inputs.rs::sweep_keeps_equal_newest_variants_and_the_cutoff_boundary` |
//! | Nested workspaces have the checkout root as their owner | port contract | — | `tests/it/workspace_inputs.rs::a_checkout_root_beats_a_nested_workspace` |
//! | Universal newline conversion is idempotent and preserves non-newline bytes | pure data structure or algorithm | — | `tests/it/workspace_inputs.rs::universal_newlines_handles_all_three_line_endings` |
//! | Git porcelain paths preserve spaces | configuration, project-model or command-line parsing | — | `tests/it/worktree_api.rs::worktree_porcelain_preserves_spaces_and_ignores_metadata` |
//! | Worktree seed checks resolved targets even with parent components | error path | REQ-9420 | `tests/it/worktree_api.rs::seed_checks_the_resolved_target_instead_of_lexical_ancestors` |
//! | A relative staging target in the donor working directory is refused | error path | REQ-9420 | `tests/it/worktree_api.rs::a_relative_target_in_the_donor_working_directory_is_refused` |
//! | An existing worktree profile is replaced only with force | error path | — | `tests/it/seed_inputs.rs::an_existing_build_is_replaced_only_by_force` |
//! | Failed installation restores the previous profile or retains its backup | error path | REQ-9420 | `tests/it/seed_inputs.rs::a_failed_installation_restores_the_original_profile_or_keeps_its_backup` |
//! | Replacing a profile retains the original lock entries | concurrency or cancellation | REQ-9420 | `tests/it/seed_inputs.rs::profile_replacement_keeps_both_lock_entries_and_removes_stale_outputs` |
//! | Unreadable age or kind keeps a build unit | error path | REQ-9420 | `tests/it/sweep_api.rs::sweep_keeps_units_whose_age_or_kind_cannot_be_read` |

pub mod actions;
pub mod filesystem;
pub mod github;
pub mod locks;
pub mod process;
pub mod report;
pub mod rpc;
pub mod slots;
pub mod sweep;
pub mod workspace;
pub mod worktree;

pub use workspace::universal_newlines;
