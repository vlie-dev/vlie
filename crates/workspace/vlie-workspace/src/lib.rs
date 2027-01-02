// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace bootstrap, layout placement, VFS-to-Salsa application, and
//! source loading.
//!
//! Two entry points cover the whole lifecycle:
//! - [`bootstrap_workspace`] — one-time initial population, run at `vlie check`/`vlie fmt`
//!   startup, or on LSP `initialized`.
//! - [`apply_validated_changes`] — incremental updates from a running `ChangePipeline`,
//!   run on every main-loop tick after the initial bootstrap.
//!
//! Git delta, Git scope, ref overlays, and sibling worktree attach live in
//! `vlie-workspace-git`; Starlark/Wasm extensions, rules, and scripts live in
//! `vlie-workspace-extensions`.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Toolchain platform warnings are cached per home and compilation level. | configuration, project-model or command-line parsing | REQ-6038, REQ-6039 | `tests/crates/vlie-workspace-tests/tests/it/workspace_platform_selection.rs::platform_cache_keeps_toolchain_warnings_per_language_level` |
//! | Captured Maven compiler options install an inferred module path for modular compilations only. | configuration, project-model or command-line parsing | REQ-6964 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs::a_modular_maven_compilation_infers_its_module_path` |
//! | A shared resolved Maven dependency enters the classpath once without warnings. | configuration, project-model or command-line parsing | REQ-8661 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_resolution.rs::a_modular_maven_dependency_bootstraps_without_warnings` |
//! | Source walks prune excluded untrusted descendants while retaining explicit and trusted roots. | configuration, project-model or command-line parsing | REQ-1089 | `tests/crates/vlie-workspace-tests/tests/it/workspace_source_walk.rs::source_walk_prunes_only_excluded_untrusted_descendants` |
//! | Undetected roots inherit reloadable configuration even with an older detected JDK. | configuration, project-model or command-line parsing | REQ-3311 | `tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs::undetected_root_inherits_configured_target_on_an_older_jdk` |
//! | A generated source compiled by main and test has one visible declaration in the test compilation | configuration, project-model or command-line parsing | REQ-7028 | `tests/it/kotlin_compilations.rs::shared_generated_source_on_test_classpath_is_seen_once` |
//! | The Git scope distinguishes staged and working-tree source changes and preserves HEAD bytes | pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-workspace-git-tests/tests/it/git_scope.rs::working_tree_and_index_changes` |
//! | A merge-base scope includes committed source changes and reports reasons for fallback | error path that no source file can reach | REQ-3222 | `tests/crates/vlie-workspace-git-tests/tests/it/git_scope.rs::fallbacks_and_merge_base` |
//! | Configured Git filters cannot rewrite returned HEAD bytes | configuration, project-model or command-line parsing | REQ-0734 | `tests/crates/vlie-workspace-git-tests/tests/it/git_scope_command_recovery.rs::raw_head_and_git_failure` |
//! | A read-only ref overlay shares unchanged working-tree texts, decodes ref blobs, and omits files absent at the ref | pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-workspace-git-tests/tests/it/ref_overlay.rs::ref_overlay_shares_unchanged_texts_applies_blobs_and_omits_absent_files` |
//! | A ref overlay refuses differing build files and names every differing path | error path that no source file can reach | REQ-6223 | `tests/crates/vlie-workspace-git-tests/tests/it/ref_overlay.rs::ref_overlay_refuses_differing_build_files_naming_all` |
//! | Baseline keys consume recorded counts and normalize file paths | pure data structure or algorithm | REQ-3221 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/baseline.rs::baseline_counts_keys_and_normalizes_paths` |
//! | Baseline message keys ignore volatile workspace and sync context | pure data structure or algorithm | REQ-3221 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/baseline.rs::baseline_ignores_only_volatile_report_context` |
//! | Baseline reads accept regular UTF-8 files and report invalid bytes and non-regular paths | configuration, project-model or command-line parsing | REQ-3221 | `tests/crates/vlie-workspace-tests/tests/it/workspace_baseline_reads.rs::baseline_reads_regular_utf8_reports_through_vfs` |
//! | A malformed baseline reports its record line | configuration, project-model or command-line parsing | REQ-3221 | `tests/crates/vlie-workspace-tests/tests/it/workspace_baseline_reads.rs::baseline_rejects_malformed_records_and_accepts_metadata` |
//! | A lint listing names the setting that decides each code's state | configuration, project-model or command-line parsing | REQ-6227 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/lint_listing.rs::a_listing_names_the_deciding_setting` |
//! | Parsed `[lint.rules]` parameters flow into `DiagnosticsConfig` and are readable through `vlie_salsa` | configuration, project-model or command-line parsing | REQ-1285 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs::diagnostics_config_copies_rule_params` |
//! | A configuration above a linked project has the same matching globs by each of its paths | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs::path_lints_find_the_configuration_folder_by_any_of_its_names` |
//! | Settings of one configuration file are the same by whatever path they were loaded, and those of two folders are not | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs::settings_are_the_same_by_folder_and_not_by_its_spelling` |
//! | Bootstrap settings agree across the paths of one folder and of its configuration | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/freshness.rs::bootstrap_settings_agree_across_the_paths_of_one_folder` |
//! | Bootstrap settings differ between two links to one folder that a configuration above them tells apart | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/freshness.rs::bootstrap_settings_tell_links_apart_that_path_globs_do` |
//! | Changing a service descriptor invalidates a retained class-directory archive stamp. | incremental recomputation | REQ-3108 | `tests/crates/vlie-workspace-tests/tests/it/workspace_freshness_inputs.rs::a_changed_class_directory_service_descriptor_invalidates_bootstrap` |
//! | A bootstrap fingerprint stays current for a folder named by another path than the canonical one | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/freshness.rs::a_fingerprint_taken_through_another_path_of_the_root_is_current` |
//! | A bootstrap fingerprint sees a configuration above its folder's link and a link that leads elsewhere | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/freshness.rs::a_fingerprint_follows_the_link_its_folder_was_named_by` |
//! | A compilation reads source path classes through its own source path alone, in entry order | configuration, project-model or command-line parsing | REQ-9509 | `tests/it/source_paths.rs::a_compilation_reads_the_classes_of_its_own_source_path_in_entry_order` |
//! | A descriptor counts only for the compilation whose source path holds it | configuration, project-model or command-line parsing | REQ-6836 | `tests/it/source_paths.rs::a_descriptor_puts_only_the_compilation_whose_source_path_holds_it_in_its_module` |
//! | A missing platform dependency constrains metadata visibility according to the consuming plugin rule. | pure data structure or algorithm | REQ-9716 | `tests/crates/vlie-workspace-tests/tests/it/workspace_kmp_visibility.rs::omitted_platforms_obey_the_consuming_visibility_rule` |
//! | Maven and convention source roots supply test membership. | configuration, project-model or command-line parsing | REQ-9204 | `tests/it/test_sources.rs::test_sources_from_maven_and_conventions` |
//! | Gradle and Kotlin test compilations use their model marking. | configuration, project-model or command-line parsing | REQ-9204 | `tests/it/test_sources.rs::test_sources_from_gradle_and_kotlin_compilations` |
//! | Bazel Starlark test targets retain their test marking through bootstrap. | configuration, project-model or command-line parsing | REQ-9204 | `tests/it/test_sources.rs::test_sources_from_bazel_starlark_targets` |
//! | Test-source membership follows the file-to-compilation and test-compilation inputs. | incremental recomputation | REQ-9204 | `tests/it/test_sources.rs::test_sources_follow_input_changes_and_unknown_compilations` |
//! | A lazy database matches eager analysis across Java, Kotlin, and non-UTF-8 encodings while skipping disk reads on persisted hits | incremental recomputation | REQ-8304 | `tests/it/lazy_text.rs::lazy_database_matches_eager_analysis_and_skips_reads_on_persisted_hits` |
//! | A hash mismatch between creation and first load routes through the VFS pipeline so subsequent queries see the new text | incremental recomputation | REQ-1160 | `tests/it/lazy_text.rs::hash_mismatch_between_creation_and_first_load_routes_through_pipeline` |
//! | Same-hash encoding-only edits on a lazy file update and clear `J00033` across every compilation view | incremental recomputation | REQ-8304 | `tests/it/lazy_text.rs::same_hash_encoding_edits_on_lazy_file_update_and_clear_j00033` |
//! | Missing and oversized lazy files map onto the VFS deleted and too-large pipeline states | an error path that no source file can reach | REQ-1089 | `tests/it/lazy_text.rs::missing_and_too_large_lazy_files_map_onto_pipeline_deleted_and_too_large_states` |
//! | Multi-compilation views of one file share a lazy slot and update together on hash mismatch | incremental recomputation | REQ-8304 | `tests/it/lazy_text.rs::multi_compilation_views_share_lazy_slot_and_update_together_on_mismatch` |
//! | Replacing a lazy file with a directory classifies it as unread without deleting it and recovers when restored | an error path that no source file can reach | REQ-1089 | `tests/it/lazy_text.rs::unreadable_lazy_file_cancels_without_deleting_entry` |
//! | `place_arrivals` skips unloaded lazy entries and `reconcile_membership` loads real disk text when admitting them | incremental recomputation | REQ-8304 | `tests/it/lazy_text.rs::lazy_nonmember_loads_real_text_on_reconcile_and_place_arrivals_skips_unloaded` |
//! | `intern_lazy_into_db` rejects invalid registrations and routes active overlays and replacements through `apply_vfs_changes` | an error path that no source file can reach | REQ-8304 | `tests/it/lazy_text.rs::intern_lazy_into_db_handles_active_overlays_and_rejects_invalid_registration` |
//! | Temporary source revisions save and restore lazy files without reading disk | incremental recomputation | REQ-8304 | `tests/it/lazy_text.rs::temporary_sources_preserve_lazy_file_without_loading_from_disk` |
//! | Temporary source revisions preserve and release persisted store reader leases on return and unwind | concurrency or cancellation | REQ-6223 | `tests/it/lazy_text.rs::temporary_sources_preserve_and_release_persisted_reader_leases` |
//! | A concurrent `PropagatedPanic` caused by a stale lazy load cancels cleanly without `J90001` | incremental recomputation | REQ-8304 | `tests/it/lazy_text.rs::concurrent_propagated_panic_during_stale_lazy_load_cancels_cleanly` |
//! | A damaged baseline is read or refused without a panic. | configuration, project-model or command-line parsing | REQ-3221 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/baseline.rs::a_damaged_baseline_is_read_or_refused` |
//! | Same-batch `Created` followed by `Modified` stays `Created` with the latest text and `Created` followed by `Deleted` leaves no member | incremental recomputation | REQ-8540 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/changes.rs::coalesced_create_then_delete_leaves_no_dangling_file_id_and_merge_clears_regrouped` |
//! | Referenced build input edits and deletions trigger `BuildInputChanged` and merge conflicts fail cleanly | error path that no source file can reach | REQ-0734 | `tests/crates/vlie-workspace-git-tests/tests/it/git_scope.rs::merge_conflict_and_copy_detection_and_build_inputs_are_handled` |
//! | Symlinked extension directories are refused in trusted and untrusted workspaces and non-regular archive paths are rejected | error path that no source file can reach | REQ-1459 | `tests/crates/vlie-workspace-extensions-tests/tests/it/extension_config_file_inputs.rs::symlinked_extensions_dir_and_subdir_are_refused` |
//! | Rule directory `CurDir` entries normalize cleanly and deduplicate | configuration, project-model or command-line parsing | REQ-1433 | `tests/crates/vlie-workspace-extensions-tests/tests/it/rule_discovery.rs::curdir_and_plain_rule_dir_entries_deduplicate` |
//! | Unchanged `apply_language_versions` calls do not invalidate HIGH durability queries | incremental recomputation | REQ-3311 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs::diagnostics_config_is_medium_and_language_versions_is_high_durability` |
//! | Compilationless Kotlin source roots in synced modules retain the configured Kotlin compiler version | configuration, project-model or command-line parsing | REQ-3311 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs::synced_module_with_compilationless_kotlin_root_sets_kotlin_compiler` |
//! | Malformed sibling snapshots are rejected and recovered via cold discovery | an error path that no source file can reach | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_recovery.rs::malformed_sibling_snapshots_are_rejected_and_recovered_via_cold_discovery` |
//! | Valid sparse sibling snapshots execute fast rebase attach and preserve preferred IDs and post-reservation allocation | pure data structure or algorithm | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/sibling_fast_attach_identity.rs::valid_sparse_sibling_snapshot_uses_fast_attach_and_preserves_identities` |
//! | Fast attach compacts published snapshots when multi-root target IDs exceed the snapshot density bound | pure data structure or algorithm | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/sibling_fast_attach_identity.rs::fast_attach_compacts_published_snapshot_when_target_ids_exceed_bound` |
//! | Snapshot publication rejects unrepresentable file counts and compacts sparse survivors in build and refresh without mutating live VFS IDs | an error path that no source file can reach | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_publication_limits.rs::publish_rejects_unrepresentable_file_count_and_compacts_build_and_refresh` |
//! | Sparse sibling attach preserves shared-source Kotlin multi-compilation views and Salsa placements | pure data structure or algorithm | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_recovery.rs::sparse_sibling_attach_preserves_kotlin_multi_compilation_views_and_salsa_placement` |
//! | Corrupted seeded workspace scans discard stale seed data and recover real disk text through cold discovery | an error path that no source file can reach | REQ-8253 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply.rs::seeded_workspace_scan_rejects_corrupt_seeds_and_recovers_real_disk_text` |
//! | Trusted shrunk-subset seeded scans compact surviving IDs without re-reading disk | pure data structure or algorithm | REQ-8253 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply.rs::trusted_shrunk_subset_seeded_scan_compacts_ids_without_rereading` |
//! | Concurrent sibling attaches handle both valid sparse fast-path and corrupted snapshots | concurrency or cancellation | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_recovery.rs::concurrent_sibling_attach_handles_valid_sparse_fast_and_corrupted_snapshots` |
//! | Multi-root attach avoids preferred-ID collisions with an existing workspace root | pure data structure or algorithm | REQ-8253 | `tests/crates/vlie-workspace-git-tests/tests/it/snapshot_identity.rs::multi_root_attach_avoids_preferred_id_collisions_with_existing_root` |
//! | Disk edits propagate end to end to Salsa inputs and compilation views after sibling attach | incremental recomputation | REQ-8259 | `tests/crates/vlie-workspace-git-tests/tests/it/snapshot_identity.rs::disk_edits_propagate_to_salsa_after_sibling_attach_with_views` |
//! | Temporary creates reject invalid and reserved IDs and bound sparse IDs | an error path that no source file can reach | REQ-8253 | `tests/crates/vlie-workspace-tests/tests/it/workspace_api/placement.rs::a_temporary_create_rejects_invalid_and_reserved_ids_and_bounds_sparse_ids` |

/// Baseline operations.
pub mod baseline;
pub mod bootstrap;
mod changes;
mod config;
/// Freshness operations.
pub mod freshness;
pub mod interner;
/// Kmp metadata operations.
pub mod kmp_metadata;
pub mod layout;
mod lint_listing;
mod placement;
mod text_source;
pub mod working_set;
pub mod working_tree;

pub use baseline::{Baseline, BaselineError, read_baseline};
pub use bootstrap::{
    BootstrapReport, ClasspathScan, ClasspathWarning, DiscoveredWorkspace, ReadFile, SourceLayout,
    UnreadableToolchain, WorkspaceScan, apply_classpath, apply_workspace_scan, bootstrap_classpath,
    bootstrap_classpath_roots, bootstrap_without_sources, bootstrap_workspace, discover_workspace,
    scan_classpath, scan_workspace,
};
pub use changes::{
    ChangeSummary, PendingChanges, apply_disk_changes, apply_validated_changes, apply_watch_changes,
};
pub use config::{
    ProjectSettings, apply_language_versions, apply_refactor_options, diagnostics_config,
    path_lints, same_settings,
};
pub use freshness::{ArchiveStamp, BootstrapFingerprint, BootstrapSettings};
pub use interner::{
    ContentInterner, InternerPartition, PartitionStats, SessionRetention, TenantId,
};
pub use lint_listing::{LintListing, ListedCode, ListedSet, lint_listing};
pub use placement::{
    Discovery, TemporarySource, TemporarySourceError, add_text_file, discover_sources,
    place_arrivals, reconcile_membership, stage_temporary_sources, with_temporary_sources,
};
pub use text_source::{DiskTextLoader, intern_lazy_into_db, lazy_text_loader};
pub use vlie_project_model::{
    RepoGroupId, discover_common_dir, discover_repo_group, repo_group_id,
};
pub use working_set::{RootModules, WorkingSet};
pub use working_tree::{SharedWorkingFile, WorkingTreeSnapshot};
