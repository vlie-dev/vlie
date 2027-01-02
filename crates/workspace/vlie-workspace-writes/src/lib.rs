// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic workspace write transactions, recovery, and dirty-path
//! checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A failed write that reaches rollback restores all files and reports the rollback outcome. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::failure_after_first_rename_rolls_back_all_files` |
//! | A transaction writes its durable manifest with a new file's permissions, never its directory's, which Windows refuses on a file | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::the_manifest_has_the_permissions_of_a_new_file` |
//! | Write batches reject non-canonical duplicate paths, refuse overwriting move targets, reject tampered manifests, and spare move conflicts during restore | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::restore_spares_move_conflict_even_when_hashes_match_and_normalizes_manifest_paths` |
//! | Every nonempty batch enumerates both move endpoints and all other touched paths | a pure data structure or algorithm | REQ-0648 | `tests/it/write_batch.rs::batch_touches_both_move_endpoints_and_each_other_operation` |
//! | Each edit kind independently makes a batch nonempty | a pure data structure or algorithm | REQ-0648 | `tests/it/write_batch.rs::each_operation_independently_makes_a_batch_nonempty` |
//! | An empty batch needs no disk or unsaved buffer query | a pure data structure or algorithm | REQ-0648 | `tests/it/write_batch.rs::empty_batch_needs_neither_filesystem_nor_editor_query` |
//! | Git status preserves both copy endpoints and ignores incomplete and ignored records | a pure data structure or algorithm | REQ-0656 | `tests/it/workspace_write_git_status.rs::porcelain_skips_ignored_and_short_records_and_keeps_copy_endpoints` |
//! | Sibling temporary paths retain the parent and require a file name | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::sibling_temp_path_requires_a_file_name_and_preserves_parent` |
//! | Concurrent writers serialize under the workspace lock | concurrency or cancellation | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::concurrent_writers_are_serialized_by_workspace_lock` |
//! | Backups are flushed before mutation and ancestor directories on commit | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::durability_flushes_backups_before_mutation_and_ancestor_dirs_on_commit` |
//! | Hash mismatch prevents replacement, move, or deletion | an error path that no source file can reach | REQ-0649 | `tests/it/write.rs::refuses_hash_mismatch_for_replace_move_and_delete` |
//! | Unsaved buffers refuse writes before mutation | an error path that no source file can reach | REQ-0650 | `tests/it/write.rs::refuses_a_batch_that_touches_a_file_an_editor_has_unsaved` |
//! | Windows sharing violations retry until success | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_sharing_retry.rs::sharing_violation_retries_until_success` |
//! | Windows sharing retry stops on timeout | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_sharing_retry.rs::sharing_violation_stops_after_timeout` |
//! | Recovery refuses tampered manifest paths and backup names | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::restore_rejects_tampered_manifest_escape_and_bad_backup_name` |
//! | Run initialization rejects invalid IDs without creating transaction files. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::run_init_rejects_invalid_ids_before_creating_transaction_files` |
//! | Parses porcelain z modified untracked and renamed. | a pure data structure or algorithm | REQ-0656 | `tests/it/workspace_write_git_status.rs::parses_porcelain_z_modified_untracked_and_renamed` |
//! | Normalize for dirty check resolves deleted nested dirs through symlink. | an error path that no source file can reach | REQ-0656 | `tests/it/workspace_write_git_status.rs::normalize_for_dirty_check_resolves_deleted_nested_dirs_through_symlink` |
//! | Failure after opening temp file cleans up partial temp. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::failure_after_opening_temp_file_cleans_up_partial_temp` |
//! | Failure after opening create cleans up partial file. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::failure_after_opening_create_cleans_up_partial_file` |
//! | Mixed operation failure at delete rolls back everything. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::mixed_operation_failure_at_delete_rolls_back_everything` |
//! | Incomplete rollback keeps copies and names restore command. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::incomplete_rollback_keeps_copies_and_names_restore_command` |
//! | Cleanup and flush failures preserve recovery state. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::cleanup_and_flush_failures_preserve_recovery_state` |
//! | Stopped write restore spares post stop edits and discard removes run. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::stopped_write_restore_spares_post_stop_edits_and_discard_removes_run` |
//! | Stopped write restore reports missing files and move source conflicts. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::stopped_write_restore_reports_missing_files_and_move_source_conflicts` |
//! | Atomic move new refuses existing destination without overwriting. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::atomic_move_new_refuses_existing_destination_without_overwriting` |
//! | Non sharing error returns immediately. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_sharing_retry.rs::non_sharing_error_returns_immediately` |
//! | Applies replace create move and delete and cleans up run. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::applies_replace_create_move_and_delete_and_cleans_up_run` |
//! | Preserves non utf8 source encodings on hash and write. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::preserves_non_utf8_source_encodings_on_hash_and_write` |
//! | Refuses occupied move destination temp collision and incompatible batch. | an error path that no source file can reach | REQ-0677 | `tests/it/write.rs::refuses_occupied_move_destination_temp_collision_and_incompatible_batch` |
//! | Refuses dirty file in trusted repo and allows with flag. | an error path that no source file can reach | REQ-0656 | `tests/it/write.rs::refuses_dirty_file_in_trusted_repo_and_allows_with_flag` |
//! | Refuses untrusted git repo without running git. | an error path that no source file can reach | REQ-0656 | `tests/it/write.rs::refuses_untrusted_git_repo_without_running_git` |
//! | Refuses non vcs workspace unless allow dirty. | an error path that no source file can reach | REQ-0656 | `tests/it/write.rs::refuses_non_vcs_workspace_unless_allow_dirty` |
//! | Refuses existing create target without changes. | an error path that no source file can reach | REQ-0677 | `tests/it/write.rs::refuses_existing_create_target_without_changes` |
//! | Refuses symlink and names target. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::refuses_symlink_and_names_target` |
//! | Refuses when unfinished run exists until discarded. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::refuses_when_unfinished_run_exists_until_discarded` |
//! | Restore and discard reject missing or traversal run ids. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::restore_and_discard_reject_missing_or_traversal_run_ids` |
//! | Refuses a batch when unsaved buffers cannot be queried. | an error path that no source file can reach | REQ-0650 | `tests/it/write.rs::refuses_a_batch_when_unsaved_buffers_cannot_be_queried` |
//! | Transaction refuses an outside source or recovery directory. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::transaction_refuses_an_outside_source_or_recovery_directory` |
//! | Rejects non canonical duplicate paths across batch operations. | an error path that no source file can reach | REQ-0648 | `tests/it/write.rs::rejects_non_canonical_duplicate_paths_across_batch_operations` |
//! | A confined writer refuses path substitution and preserves recovery. | an error path that no source file can reach | REQ-0648 | `tests/confined_writer.rs::confined_writer_refuses_preflight_substitution_and_recovers` |
//! | Legacy manifest entries without encoding decode as UTF-8. | a pure data structure or algorithm | REQ-0648 | `tests/it/manifest.rs::manifest_legacy_entries_default_to_utf8` |
//! | Explicit source encoding survives manifest round trips for each operation. | a pure data structure or algorithm | REQ-0648 | `tests/it/manifest.rs::manifest_retains_explicit_encoding_for_every_operation` |
//! | Invalid and reserved transaction IDs are rejected before creating state | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::invalid_and_reserved_run_ids_never_create_transaction_state` |
//! | Successful nonempty preflight leaves every source unchanged | an error path that no source file can reach | REQ-0648 | `tests/it/write_batch.rs::preflight_accepts_all_operation_kinds_without_mutating_sources` |
//! | Preflight rejects stale or occupied paths without changing sources | an error path that no source file can reach | REQ-0649 | `tests/it/write_batch.rs::preflight_refuses_hash_mismatch_and_existing_target_without_mutation` |
//! | Git process dispatch skips nonrepositories and untrusted roots, reports dirty paths and propagates spawn and exit failures | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-0656 | `tests/it/workspace_write_git_status.rs::dirty_query_uses_the_process_port_and_propagates_errors` |
//! | Rollback finds the backup for a deleted file spelled through a parent component | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::rollback_restores_deleted_file_with_noncanonical_path` |
//! | Native and scripted storage preserve the same successful transaction contract | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-0648 | `tests/it/write_batch.rs::native_and_scripted_storage_satisfy_the_same_write_contract` |
//! | A failed rollback directory flush retains the journal after restoring source text | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::rollback_flush_failure_keeps_journal_even_after_source_restored` |
//! | Unfinished run names are sorted and block preflight before source inspection | an error path that no source file can reach | REQ-0648 | `tests/it/write_batch.rs::preflight_refuses_unfinished_runs_before_inspecting_sources` |
//! | Refusal messages enumerate all dirty paths and unsaved editor sessions | a pure data structure or algorithm | REQ-0650 | `tests/it/write_batch.rs::refusal_messages_list_every_path_and_editor_session` |
//! | Rollback journal removal uses the same storage operation and preserves the journal on failure. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::rollback_cleanup_failure_preserves_journal_after_sources_are_restored` |
//! | Ambiguous Windows run IDs are refused before journal state exists. | an error path that no source file can reach | REQ-0648 | `tests/it/write_batch.rs::windows_alias_run_ids_are_refused_before_journal_creation` |
//! | Failure to rename the manifest uses the shared cleanup operation before any source mutates. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::manifest_rename_failure_uses_storage_to_remove_the_journal` |
//! | Partial run initialization cleans its exclusively owned directory and preserves existing runs. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::partial_run_initialization_cleans_only_the_new_run` |
//! | Failed restore and discard journal removal preserves the run for a retry. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::restore_and_discard_cleanup_failures_keep_the_journal` |
//! | The committed journal boundary retains the workspace lock through finish or interruption. | concurrency or cancellation | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::committed_boundary_retains_lock_until_finished_or_interrupted` |
//! | A failed metadata write removes its owned partial file before releasing the workspace lock. | an error path that no source file can reach | REQ-0648 | `tests/it/workspace_write_recovery_contract.rs::gitignore_write_failure_cleans_its_owned_file_before_unlocking` |
//!
//! Real filesystem contracts exercise OS locking, durable backups,
//! permissions, path substitution, and interrupted-run recovery. The
//! sharing-violation tests retain the platform-specific timing contract.
//! These cases need a real adapter until an equivalent contract harness
//! covers the filesystem and clock ports.

pub mod write;
