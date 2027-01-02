// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-input observations, model freshness generation ordering, and
//! per-folder sync lifecycle for LSP workspaces.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Build-change prompts distinguish raw content, deletion, unreadability and recreation. | a pure data structure or algorithm | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::build_prompt_distinguishes_create_edit_delete_unreadable_and_recreate` |
//! | Repeated build-input churn releases prompt observations and invalidates delayed checks. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::build_prompt_churn_retires_membership_and_rejects_late_checks` |
//! | Duplicate or out-of-order build observations produce one prompt, including deletion after retirement. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::build_prompt_duplicate_and_retired_deletion_results_are_ordered` |
//! | An untrusted connection's duplicate does not suppress a trusted connection's build-change prompt. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::build_prompt_untrusted_duplicate_does_not_supersede_trusted_check` |
//! | Nested VCS repositories cannot prompt by conventional names, but an explicitly opened nested workspace can. | configuration, project-model or command-line parsing | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/observations.rs::build_prompt_nested_repositories_are_never_admitted_by_name` |
//! | Declared external inputs use their owning build for prompts. | configuration, project-model or command-line parsing | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/observations.rs::an_external_input_belongs_to_the_first_build_that_names_it` |
//! | Physical aliases share one build-change observation. | a pure data structure or algorithm | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::build_prompt_deduplicates_physical_aliases` |
//! | The last folder sync to end reloads once if any sync succeeded. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/sync.rs::the_last_folder_sync_to_end_reloads_once` |
//! | A newer sync supersedes its earlier generation. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/sync.rs::a_later_sync_of_a_folder_supersedes_the_earlier` |
//! | Stale model anchors use the same physical path identity as source files. | a pure data structure or algorithm | REQ-1132 | `tests/crates/vlie-lsp-build-state-tests/tests/it/staleness.rs::stale_model_anchors_use_physical_paths` |
//! | What a check asks for follows from the last two observations of the input. | a pure data structure or algorithm | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_prompt_follows_from_the_last_two_observations` |
//! | A later discovery decides what an input is, whatever a running check captured. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_later_discovery_overrules_the_one_a_check_captured` |
//! | Of two connections' reads of a file the older one never undoes the newer. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::an_older_read_of_another_connection_does_not_undo_a_newer_one` |
//! | A retirement fence lasts until the checks older than it end. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_fence_lasts_until_the_older_checks_end` |
//! | A check ends with the last open folder it was started for. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_check_ends_with_the_last_of_its_folders` |
//! | A paused report is read again once, for the connection that made it. | concurrency or cancellation | REQ-1305 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_paused_report_delivers_after_it_is_admitted_again` |
//! | A failed check ends only in the watch generation it ran in. | an error path that no source file can reach | REQ-1305 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_failed_check_ends_in_its_own_watch_generation_only` |
//! | A disconnect ends the checks of its own connection alone. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/prompts.rs::a_disconnect_ends_the_checks_of_that_connection_alone` |
//! | The deepest folder that holds an input owns it. | a pure data structure or algorithm | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/observations.rs::the_deepest_folder_owns_an_input` |
//! | A read tells content, absence and special files apart. | an error path that no source file can reach | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/observations.rs::a_read_tells_content_absence_and_special_files_apart` |
//! | An untrusted folder refuses the read and names what grants trust. | an error path that no source file can reach | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/observations.rs::an_untrusted_folder_refuses_the_read` |
//! | Only the latest freshness check of a folder installs its verdict. | concurrency or cancellation | REQ-1132 | `tests/crates/vlie-lsp-build-state-tests/tests/it/staleness.rs::only_the_latest_check_of_a_folder_installs_its_verdict` |
//! | A change is checked in every folder that reads the file. | incremental recomputation | REQ-1132 | `tests/crates/vlie-lsp-build-state-tests/tests/it/staleness.rs::one_change_can_reach_several_folders` |
//! | A linked folder is reached by its physical paths before its first verdict. | incremental recomputation | REQ-1132 | `tests/crates/vlie-lsp-build-state-tests/tests/it/staleness.rs::a_linked_folder_without_a_verdict_is_reached_by_its_physical_paths` |
//! | A changed build file carries the stale verdict. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-lsp-build-state-tests/tests/it/staleness.rs::a_changed_build_file_anchors_the_verdict` |
//! | A new sync of a folder cancels the build it supersedes. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/sync.rs::a_new_sync_cancels_the_build_it_supersedes` |
//! | Removing a folder cancels its sync and drops the result. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-build-state-tests/tests/it/sync.rs::removing_a_folder_cancels_its_sync_and_drops_its_result` |
//! | A folder is offered its first sync once a session. | a pure data structure or algorithm | REQ-9953 | `tests/crates/vlie-lsp-build-state-tests/tests/it/sync.rs::a_folder_is_offered_its_first_sync_once_a_session` |
//! | The remedy for missing trust names only what the caller can use. | configuration, project-model or command-line parsing | REQ-0757 | `tests/crates/vlie-lsp-build-state-tests/tests/it/sync.rs::the_trust_remedy_names_what_the_caller_can_use` |

pub mod observations;
pub mod prompts;
pub mod staleness;
pub mod sync;
