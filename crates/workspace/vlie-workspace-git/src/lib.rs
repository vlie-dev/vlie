// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Git worktree delta, Git source scopes, read-only ref overlays, and
//! sibling worktree attach (gix-index).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Delta orders additions, deletions and edits relative to the base | a port contract | — | `tests/it/delta.rs::changes_in_the_base_alone_are_reported_backwards` |
//! | Index v4 produces the same changes as Git | a port contract | — | `tests/it/delta.rs::index_v4_delta_equals_git_status` |
//! | Split indexes read their shared part | a port contract | — | `tests/it/delta.rs::split_index_reads_its_shared_part` |
//! | Corrupt indexes fall back to walking | an error path that no source file can reach | — | `tests/it/delta.rs::corrupt_index_walks_to_the_same_delta` |
//! | Unsupported index versions fall back to walking | an error path that no source file can reach | — | `tests/it/delta.rs::unsupported_index_version_walks` |
//! | A missing root fails rather than producing an empty delta | an error path that no source file can reach | — | `tests/it/delta.rs::a_missing_root_is_an_error` |
//! | Caller-listed ignored files are included in comparison | a port contract | — | `tests/it/delta.rs::listed_ignored_files_are_compared` |
//! | Walking excludes nested worktrees | a port contract | — | `tests/it/delta.rs::a_nested_worktree_is_not_walked` |
//! | Submodules are walked even when indexes cannot be used | a port contract | — | `tests/it/delta.rs::a_submodule_is_walked_with_and_without_the_indexes` |
//! | A readable index preserves names of tracked ignored files | a port contract | — | `tests/it/delta.rs::one_readable_index_still_names_tracked_ignored_files` |
//! | Matching fresh index entries do not cause file reads | a port contract | — | `tests/it/delta.rs::fresh_entries_are_compared_without_a_read` |
//! | Stale evidence reads only the stale side | a port contract | — | `tests/it/delta.rs::only_the_stale_side_is_read` |
//! | Racy index entries must be read | a port contract | — | `tests/it/delta.rs::a_racy_entry_is_read` |
//! | Fallback comparison checks bytes for unequal modification times | a port contract | — | `tests/it/delta.rs::the_walk_settles_a_tie_by_content` |
//! | Different conversion rules require byte comparison | configuration | — | `tests/it/delta.rs::worktrees_that_convert_differently_are_compared_by_content` |
//! | Different on-disk line endings are modifications | a port contract | — | `tests/it/delta.rs::a_checkout_with_other_line_endings_is_modified` |
//! | Global excludes hide untracked files | configuration | — | `tests/it/delta.rs::the_global_excludes_file_hides_untracked_files` |
//! | Build inputs are compared even when ignored | a port contract | — | `tests/it/delta.rs::every_kind_of_build_input_is_compared` |
//! | Working tree and staged scopes select the corresponding changes | a port contract | — | `tests/it/git_scope.rs::working_tree_and_index_changes` |
//! | Git paths preserve native bytes | a port contract | — | `tests/it/git_scope.rs::native_path_bytes` |
//! | Missing trust and history produce explicit fallback reasons | an error path that no source file can reach | — | `tests/it/git_scope.rs::fallbacks_and_merge_base` |
//! | Renames and staged deletion followed by recreation retain correct HEAD identity | a port contract | — | `tests/it/git_scope.rs::staged_deletion_and_rename_followed_by_recreation` |
//! | Git scopes disable configured FSMonitor commands | configuration | — | `tests/it/git_scope.rs::configured_fsmonitor_is_disabled` |
//! | Staged and working tree combinations preserve their source status | a port contract | — | `tests/it/git_scope.rs::staged_and_working_tree_status_combinations` |
//! | Merge conflicts and copy detection retain source selection and protect build inputs | a port contract | — | `tests/it/git_scope.rs::merge_conflict_and_copy_detection_and_build_inputs_are_handled` |
//! | Git refusal text shows every differing build input | a pure data structure or algorithm | — | `tests/it/git_scope.rs::git_fallback_exposes_each_differing_build_input` |
//! | A closed batch input pipe preserves the Git error | an error path that no source file can reach | — | `tests/it/git_scope_command_recovery.rs::batch_failure_preserves_git_error_when_input_pipe_closes` |
//! | Sibling attach shares unchanged text and trees and reads only delta files | a port contract | — | `tests/it/sibling_attach.rs::sibling_attach_shares_unchanged_texts_item_trees_and_reads_only_delta` |
//! | Target-only generated sources are discovered | a port contract | — | `tests/it/sibling_attach.rs::sibling_attach_discovers_target_only_generated_sources` |
//! | Added and deleted files are reconciled without rereading unchanged files | a port contract | — | `tests/it/sibling_attach.rs::sibling_attach_handles_added_and_deleted_files_without_rereading_unchanged` |
//! | Changed base content does not make sibling attach stale | a port contract | — | `tests/it/sibling_attach.rs::sibling_attach_indexes_file_committed_in_base_after_base_loaded` |
//! | Invalid warm snapshots fall back to cold discovery | an error path that no source file can reach | — | `tests/it/sibling_snapshot_recovery.rs::malformed_sibling_snapshots_are_rejected_and_recovered_via_cold_discovery` |
//! | Concurrent attach separates valid and invalid warm snapshots | concurrency or cancellation | — | `tests/it/sibling_snapshot_recovery.rs::concurrent_sibling_attach_handles_valid_sparse_fast_and_corrupted_snapshots` |
//! | Sparse valid snapshot identities survive fast attach | a port contract | REQ-8253 | `tests/it/sibling_fast_attach_identity.rs::valid_sparse_sibling_snapshot_uses_fast_attach_and_preserves_identities` |
//! | Publication compacts identities that exceed the supported bound | a pure data structure or algorithm | REQ-8253 | `tests/it/sibling_snapshot_publication_limits.rs::exported_ids_preserve_valid_sparse_values_and_compact_invalid_values` |
//! | Snapshot construction and refresh refuse unrepresentable counts | an error path that no source file can reach | — | `tests/it/sibling_snapshot_publication_limits.rs::publish_rejects_unrepresentable_file_count_and_compacts_build_and_refresh` |
//! | Fast attach preserves target working set and file modules | a port contract | REQ-9907 | `tests/it/sibling_working_set_attach.rs::fast_sibling_attach_preserves_target_working_set_and_file_modules` |
//! | Prepared attach skips read files with cached item trees | a port contract | — | `tests/it/sibling_working_set_attach.rs::prepared_scan_uncached_read_files_skips_interned_item_trees` |
//! | Multi-root attach avoids preferred identity collisions | a port contract | REQ-8253 | `tests/it/snapshot_identity.rs::multi_root_attach_avoids_preferred_id_collisions_with_existing_root` |
//! | Read-only ref overlays share unchanged files and decode raw blobs and omit absent files | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_shares_unchanged_texts_applies_blobs_and_omits_absent_files` |
//! | Ref overlays refuse differing build inputs and extension configurations | an error path that no source file can reach | — | `tests/it/ref_overlay.rs::ref_overlay_refuses_referenced_build_inputs_and_extension_configs` |
//! | Ref-only roots retain the project module and language versions | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_resolves_ref_only_convention_root_with_module_versions` |
//! | Ref overlays ignore stale snapshot text | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_skips_stale_retained_working_tree_snapshot` |
//! | Ref overlays do not alias worktree symbolic links | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_does_not_alias_working_tree_symlink` |
//! | Index v2 produces the same changes as Git | a port contract | — | `tests/it/delta.rs::index_v2_delta_equals_git_status` |
//! | Index v3 produces the same changes as Git | a port contract | — | `tests/it/delta.rs::index_v3_delta_equals_git_status` |
//! | Split indexes produce the same changes as Git | a port contract | — | `tests/it/delta.rs::split_index_delta_equals_git_status` |
//! | Trees outside Git use the walk fallback | a port contract | — | `tests/it/delta.rs::trees_outside_git_walk_to_the_same_delta` |
//! | Subtree roots read only their relevant part of an index | a port contract | — | `tests/it/delta.rs::a_root_below_the_worktree_top_reads_its_part_of_the_index` |
//! | Delta comparison does not lock or mutate the index | a port contract | — | `tests/it/delta.rs::the_index_is_neither_locked_nor_rewritten` |
//! | Damaged index fallback reports every change | a port contract | — | `tests/it/delta.rs::a_damaged_fallback_reports_every_change` |
//! | Repository excludes hide untracked files | configuration | — | `tests/it/delta.rs::the_repository_excludes_file_hides_untracked_files` |
//! | Circular symlinks are absent and Git config allows comments | configuration | — | `tests/it/delta.rs::circular_symlink_is_treated_as_absent_and_git_config_comments_work` |
//! | HEAD symlinks replaced by real files have no HEAD source blob | a port contract | — | `tests/it/git_scope.rs::symlink_in_head_replaced_by_regular_file_has_no_head_blob` |
//! | Raw HEAD access and process errors are preserved | a port contract | — | `tests/it/git_scope_command_recovery.rs::raw_head_and_git_failure` |
//! | Configuration changes affect a nested Git scope | a port contract | — | `tests/it/git_scope_command_recovery.rs::configuration_changes_and_nested_scope` |
//! | Sibling discovery includes ignored sources present only in target | a port contract | — | `tests/it/sibling_attach.rs::sibling_attach_indexes_gitignored_source_present_only_in_sibling` |
//! | Content identity collisions trigger a fallback attach | a port contract | — | `tests/it/sibling_attach.rs::sibling_attach_falls_back_when_two_modified_files_share_new_content` |
//! | Fast attach compacts published snapshots without changing target identities | a port contract | REQ-8253 | `tests/it/sibling_fast_attach_identity.rs::fast_attach_compacts_published_snapshot_when_target_ids_exceed_bound` |
//! | Sparse attach preserves Kotlin views and Salsa placement | a port contract | — | `tests/it/sibling_snapshot_recovery.rs::sparse_sibling_attach_preserves_kotlin_multi_compilation_views_and_salsa_placement` |
//! | Disk edits propagate to sibling Salsa views | a port contract | REQ-8259 | `tests/it/snapshot_identity.rs::disk_edits_propagate_to_salsa_after_sibling_attach_with_views` |
//! | Ref overlays name every differing build file | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_refuses_differing_build_files_naming_all` |
//! | Ref overlays distinguish recreated deletions and invalid refs | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_handles_recreated_deleted_file_and_invalid_refs` |
//! | Ref overlays omit ignored working tree files missing at ref | a port contract | — | `tests/it/ref_overlay.rs::ref_overlay_omits_git_ignored_sources_absent_at_ref` |
//! | Working tree snapshots exclude unloaded lazy files | a port contract | — | `tests/it/ref_overlay.rs::working_tree_snapshot_skips_unloaded_lazy_files` |
//! | Decodable indexes containing malformed path segments fall back to walking | an error path that no source file can reach | — | `tests/it/delta.rs::decodable_index_with_unsafe_path_entries_falls_back_to_walk` |
//! | Unreadable generated roots prevent fast sibling rebase | an error path that no source file can reach | — | `tests/it/sibling_fast_attach_identity.rs::unreadable_generated_root_prevents_fast_attach` |
//! | Fast prepared attaches report all files, uncached files and progress | a port contract | — | `tests/it/sibling_fast_attach_identity.rs::prepared_fast_attach_reports_all_files_and_only_uncached_artifacts` |
//! | Ref overlay entry point enforces trust, revision and build input checks | a port contract | — | `tests/it/ref_overlay.rs::direct_ref_overlay_validates_trust_reference_and_build_inputs` |
//! | Refresh exports the disk hash and text even while an editor overlay exists | a port contract | — | `tests/it/sibling_snapshot_publication_limits.rs::refreshed_snapshot_uses_disk_content_even_with_an_editor_overlay` |
//! | The Git process port handles status and batch data and rejects malformed output | a port contract | — | `tests/it/git_scope_command_recovery.rs::shared_process_mock_exercises_status_and_batch_protocol_without_git` |

/// Worktree attachment and snapshot publication.
pub mod attach;
mod delta;
mod git_scope;
mod ref_overlay;

pub use attach::{
    AttachReport, PreparedAttach, RefreshSiblingBaseArgs, SiblingBase, apply_prepared_attach,
    attach_sibling_workspace, bootstrap_workspace_interned, prepare_sibling_attach,
    prepare_sibling_attach_with_progress, refresh_sibling_base,
};
pub use delta::{
    DeltaMethod, DetailedWorktreeDelta, UnchangedFileStats, WorktreeDelta, worktree_delta,
    worktree_delta_detailed,
};
pub use git_scope::{GitChange, GitChangeKind, GitChangeScope, GitFallback, GitRefDelta, GitScope};
pub use ref_overlay::{RefOverlayReport, bootstrap_ref_overlay, bootstrap_ref_overlay_from_delta};
pub use vlie_workspace::WorkingTreeSnapshot;
