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
//! | Toolchain platform warnings are cached per home and compilation level. | configuration, project-model or command-line parsing | REQ-6038, REQ-6039 | `tests/it/workspace_platform_selection.rs::platform_cache_keeps_toolchain_warnings_per_language_level` |
//! | Captured Maven compiler options install an inferred module path for modular compilations only. | configuration, project-model or command-line parsing | REQ-6964 | `tests/it/workspace_api/model_resolution.rs::a_modular_maven_compilation_infers_its_module_path` |
//! | A shared resolved Maven dependency enters the classpath once without warnings. | configuration, project-model or command-line parsing | REQ-8661 | `tests/it/workspace_api/model_resolution.rs::a_modular_maven_dependency_bootstraps_without_warnings` |
//! | Source walks prune excluded untrusted descendants while retaining explicit and trusted roots. | configuration, project-model or command-line parsing | REQ-1089 | `tests/it/workspace_source_walk.rs::source_walk_prunes_only_excluded_untrusted_descendants` |
//! | Undetected roots inherit reloadable configuration even with an older detected JDK. | configuration, project-model or command-line parsing | REQ-3311 | `tests/it/workspace_detected_versions.rs::undetected_root_inherits_configured_target_on_an_older_jdk` |
//! | A generated source compiled by main and test has one visible declaration in the test compilation | configuration, project-model or command-line parsing | REQ-7028 | `tests/it/kotlin_compilations.rs::shared_generated_source_on_test_classpath_is_seen_once` |
//! | Baseline keys consume recorded counts and normalize file paths | pure data structure or algorithm | REQ-3221 | `tests/it/workspace_api/baseline.rs::baseline_counts_keys_and_normalizes_paths` |
//! | Baseline message keys ignore volatile workspace and sync context | pure data structure or algorithm | REQ-3221 | `tests/it/workspace_api/baseline.rs::baseline_ignores_only_volatile_report_context` |
//! | Baseline reads accept regular UTF-8 files and report invalid bytes and non-regular paths | configuration, project-model or command-line parsing | REQ-3221 | `tests/it/workspace_baseline_reads.rs::baseline_reads_regular_utf8_reports_through_vfs` |
//! | A malformed baseline reports its record line | configuration, project-model or command-line parsing | REQ-3221 | `tests/it/workspace_baseline_reads.rs::baseline_rejects_malformed_records_and_accepts_metadata` |
//! | A lint listing names the setting that decides each code's state | configuration, project-model or command-line parsing | REQ-6227 | `tests/it/workspace_api/lint_listing.rs::a_listing_names_the_deciding_setting` |
//! | Parsed `[lint.rules]` parameters flow into `DiagnosticsConfig` and are readable through `vlie_salsa` | configuration, project-model or command-line parsing | REQ-1285 | `tests/it/workspace_api/config.rs::diagnostics_config_copies_rule_params` |
//! | A configuration above a linked project has the same matching globs by each of its paths | configuration, project-model or command-line parsing | REQ-6222 | `tests/it/workspace_api/config.rs::path_lints_find_the_configuration_folder_by_any_of_its_names` |
//! | Settings of one configuration file are the same by whatever path they were loaded, and those of two folders are not | configuration, project-model or command-line parsing | REQ-6222 | `tests/it/workspace_api/config.rs::settings_are_the_same_by_folder_and_not_by_its_spelling` |
//! | Bootstrap settings agree across the paths of one folder and of its configuration | configuration, project-model or command-line parsing | REQ-6222 | `tests/it/workspace_api/freshness.rs::bootstrap_settings_agree_across_the_paths_of_one_folder` |
//! | Bootstrap settings differ between two links to one folder that a configuration above them tells apart | configuration, project-model or command-line parsing | REQ-6222 | `tests/it/workspace_api/freshness.rs::bootstrap_settings_tell_links_apart_that_path_globs_do` |
//! | Changing a service descriptor invalidates a retained class-directory archive stamp. | incremental recomputation | REQ-3108 | `tests/it/workspace_freshness_inputs.rs::a_changed_class_directory_service_descriptor_invalidates_bootstrap` |
//! | A bootstrap fingerprint stays current for a folder named by another path than the canonical one | configuration, project-model or command-line parsing | REQ-6222 | `tests/it/workspace_api/freshness.rs::a_fingerprint_taken_through_another_path_of_the_root_is_current` |
//! | A bootstrap fingerprint sees a configuration above its folder's link and a link that leads elsewhere | configuration, project-model or command-line parsing | REQ-6222 | `tests/it/workspace_api/freshness.rs::a_fingerprint_follows_the_link_its_folder_was_named_by` |
//! | A compilation reads source path classes through its own source path alone, in entry order | configuration, project-model or command-line parsing | REQ-9509 | `tests/it/source_paths.rs::a_compilation_reads_the_classes_of_its_own_source_path_in_entry_order` |
//! | A descriptor counts only for the compilation whose source path holds it | configuration, project-model or command-line parsing | REQ-6836 | `tests/it/source_paths.rs::a_descriptor_puts_only_the_compilation_whose_source_path_holds_it_in_its_module` |
//! | A missing platform dependency constrains metadata visibility according to the consuming plugin rule. | pure data structure or algorithm | REQ-9716 | `tests/it/workspace_kmp_visibility.rs::omitted_platforms_obey_the_consuming_visibility_rule` |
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
//! | A damaged baseline is read or refused without a panic. | configuration, project-model or command-line parsing | REQ-3221 | `tests/it/workspace_api/baseline.rs::a_damaged_baseline_is_read_or_refused` |
//! | Same-batch `Created` followed by `Modified` stays `Created` with the latest text and `Created` followed by `Deleted` leaves no member | incremental recomputation | REQ-8540 | `tests/it/workspace_api/changes.rs::coalesced_create_then_delete_leaves_no_dangling_file_id_and_merge_clears_regrouped` |
//! | Unchanged `apply_language_versions` calls do not invalidate HIGH durability queries | incremental recomputation | REQ-3311 | `tests/it/workspace_api/config.rs::diagnostics_config_is_medium_and_language_versions_is_high_durability` |
//! | Compilationless Kotlin source roots in synced modules retain the configured Kotlin compiler version | configuration, project-model or command-line parsing | REQ-3311 | `tests/it/workspace_api/versions.rs::synced_module_with_compilationless_kotlin_root_sets_kotlin_compiler` |
//! | Corrupted seeded workspace scans discard stale seed data and recover real disk text through cold discovery | an error path that no source file can reach | REQ-8253 | `tests/it/workspace_api/apply.rs::seeded_workspace_scan_rejects_corrupt_seeds_and_recovers_real_disk_text` |
//! | Trusted shrunk-subset seeded scans compact surviving IDs without re-reading disk | pure data structure or algorithm | REQ-8253 | `tests/it/workspace_api/apply.rs::trusted_shrunk_subset_seeded_scan_compacts_ids_without_rereading` |
//! | Temporary creates reject invalid and reserved IDs and bound sparse IDs | an error path that no source file can reach | REQ-8253 | `tests/it/workspace_api/placement.rs::a_temporary_create_rejects_invalid_and_reserved_ids_and_bounds_sparse_ids` |
//! | Discovery walks roots afresh, in order, and omits copies and pruned resources. | pure data structure or algorithm | REQ-9760, REQ-7029 | `tests/it/workspace_api/placement.rs::discover_sources_rewalks_roots_in_order` |
//! | Reconciliation with no workspace leaves VFS and database inputs unchanged. | an error path that no source file can reach | — | `tests/it/workspace_api/placement.rs::reconcile_membership_without_workspace_has_no_effect` |
//! | Reconciliation changes selected membership without watcher events and converges after one pass. | incremental recomputation | REQ-8540, REQ-9760 | `tests/it/workspace_api/placement.rs::reconcile_membership_adds_and_retires_without_watcher_events` |
//! | Temporary source staging requires workspace membership. | an error path that no source file can reach | REQ-6223 | `tests/it/workspace_api/placement.rs::temporary_sources_require_workspace_membership` |
//! | A failed temporary batch restores an earlier staged edit on missing or occupied source errors. | an error path that no source file can reach | REQ-6223 | `tests/it/workspace_api/placement.rs::temporary_source_failures_restore_earlier_staged_edits` |
//! | Validated batches synchronize text and ordered membership. | incremental recomputation | REQ-8540 | `tests/it/workspace_api/changes.rs::validated_batch_synchronizes_creation_modification_and_deletion` |
//! | A change summary distinguishes reconciliation flags and member-list invalidation flags. | pure data structure or algorithm | REQ-8540 | `tests/it/workspace_api/changes.rs::change_summary_distinguishes_reconciliation_and_membership_flags` |
//! | Empty layouts claim nothing and append each previously unknown ID only once. | pure data structure or algorithm | REQ-8540 | `tests/it/workspace_layout_claims.rs::empty_layout_has_no_claims_and_inserts_each_unknown_file_once` |
//! | Bulk membership insertion places primaries before views and retains unclaimed files at the tail. | pure data structure or algorithm | REQ-8540 | `tests/it/workspace_layout_claims.rs::layout_bulk_insert_orders_new_primary_view_and_unclaimed_files` |
//! | A layout header does not copy per-file fingerprints or unread directories. | pure data structure or algorithm | REQ-8253 | `tests/it/workspace_layout_claims.rs::layout_header_clone_omits_candidate_and_unread_state` |
//! | A linked root changing its destination invalidates a layout. | incremental recomputation | REQ-8253 | `tests/it/workspace_layout_claims.rs::source_layout_detects_a_retargeted_root_link` |
//! | A compiled root wins over an overlapping source path, and source paths claim only Java files. | configuration, project-model or command-line parsing | REQ-9509 | `tests/it/workspace_layout_claims.rs::compiled_claims_precede_overlapping_source_path_claims` |
//! | Root-local ownership separately records named ownership, unclaimed membership and absence. | pure data structure or algorithm | REQ-9907 | `tests/it/workspace_api/working_set.rs::root_modules_distinguishes_unowned_and_unclaimed_files` |
//! | Walk language selection rejects build scripts and unknown extensions. | pure data structure or algorithm | REQ-9760 | `tests/it/workspace_api/discovery.rs::walked_language_classifies_source_and_skips_build_configuration` |
//! | A working-tree snapshot shares current text and omits overlaid and stale files. | pure data structure or algorithm | REQ-6223 | `tests/it/workspace_copy_identity.rs::working_tree_snapshot_shares_only_current_disk_backed_text` |
//! | Rebased source paths use the destination root in module placements. | configuration, project-model or command-line parsing | REQ-8253 | `tests/it/workspace_layout_claims.rs::rebased_source_path_claim_uses_target_root` |
//! | Only genuine fingerprint read failures count as unread. | an error path that no source file can reach | REQ-8266 | `tests/it/workspace_layout_claims.rs::only_genuine_fingerprint_read_failures_are_unreadable` |
//! | Layout placement matches the primary and secondary claims of a scan. | pure data structure or algorithm | REQ-9906 | `tests/it/workspace_layout_claims.rs::the_layout_places_a_scanned_file_as_the_scan_did` |
//! | New shared sources receive all their compilation views. | incremental recomputation | REQ-9906 | `tests/it/workspace_api/layout.rs::a_file_created_after_the_scan_belongs_to_each_compilation_of_its_root` |
//! | Decoded source identity includes undecodable bytes and source encoding. | pure data structure or algorithm | REQ-1008, REQ-7029 | `tests/it/workspace_copy_identity.rs::deduplication_compares_decoded_text_and_undecodable_bytes` |
//! | Fingerprints distinguish content at the size limit, oversized content and absence. | an error path that no source file can reach | REQ-1089 | `tests/it/workspace_copy_identity.rs::source_fingerprints_keep_size_limit_and_absence_distinct` |
//! | Excluded copies cannot suppress admitted sources. | pure data structure or algorithm | REQ-7029 | `tests/it/workspace_api/dedup.rs::excluded_copies_cannot_displace_admitted_sources` |
//! | Concurrent scans keep Java and Kotlin primary files and views in the same order. | concurrency or cancellation | REQ-8540 | `tests/it/workspace_api/discovery.rs::concurrent_discovery_preserves_primary_and_view_order` |
//! | Rescanning an open source preserves its text and input identity. | incremental recomputation | REQ-1085 | `tests/it/workspace_api/apply.rs::rescanning_an_open_document_keeps_its_input_and_text` |
//! | A malformed synced model falls back to convention detection. | configuration, project-model or command-line parsing | REQ-1127 | `tests/it/workspace_model_discovery.rs::a_malformed_model_falls_back_to_convention_detection` |
//! | Discovery owns one model snapshot through its subsequent read. | incremental recomputation | — | `tests/it/workspace_model_discovery.rs::discovery_keeps_its_model_when_the_file_is_replaced` |
//! | An empty model still discovers recognized convention sources. | configuration, project-model or command-line parsing | REQ-1110 | `tests/it/workspace_model_discovery.rs::empty_model_keeps_recognized_convention_sources` |
//! | A partial sync includes convention-detected modules and files. | configuration, project-model or command-line parsing | REQ-1110 | `tests/it/workspace_api/model_resolution.rs::bootstrap_unions_a_partial_sync_with_convention_detected_modules` |
//! | An incomplete model produces a caller-visible warning. | configuration, project-model or command-line parsing | REQ-8661 | `tests/it/workspace_api/model.rs::an_incomplete_model_is_warned_of_by_the_load` |
//! | A missing alternate toolchain image produces a warning. | an error path that no source file can reach | REQ-6038, REQ-6039 | `tests/it/workspace_platform_selection.rs::missing_toolchain_image_is_reported` |
//! | A corrupt alternate image warns and selects the host fallback. | an error path that no source file can reach | REQ-6038, REQ-6039 | `tests/it/workspace_platform_selection.rs::corrupt_toolchain_image_warns_and_falls_back` |
//! | Retained reads preserve fingerprinted bytes and deferred reads obtain the current text. | incremental recomputation | — | `tests/it/workspace_api/discovery.rs::discovery_read_retention_matches_the_selected_read_mode` |
//! | JDK 8 boot companions precede classpath entries. | pure data structure or algorithm | REQ-6038 | `tests/it/workspace_platform_selection.rs::jdk_8_boot_companions_come_before_the_class_path` |
//! | Replacing a classpath archive evicts its old entries. | incremental recomputation | — | `tests/it/workspace_classpath_cache.rs::applying_a_replaced_archive_evicts_its_old_classpath_entries` |
//! | Retained content shares entries within the same tenant and repository group. | pure data structure or algorithm | — | `tests/it/workspace_interner_partitions.rs::interner_shares_within_partition_and_isolates_across_tenants_and_groups` |
//! | One session retains each content key at most once. | pure data structure or algorithm | — | `tests/it/workspace_api/interner.rs::a_session_retains_each_content_key_once` |
//! | Java module and ordinary parser entries have distinct immutable artifact slots. | pure data structure or algorithm | — | `tests/it/workspace_api/interner.rs::interner_keeps_java_module_and_ordinary_tree_slots_separate` |
//! | A source-set refinement cycle terminates. | pure data structure or algorithm | REQ-9716 | `tests/it/workspace_kmp_visibility.rs::a_refinement_cycle_ends_the_walk` |
//! | Nonempty unmatched working-set patterns remain distinct from unrestricted selection. | configuration, project-model or command-line parsing | REQ-9907 | `tests/it/workspace_api/working_set.rs::working_set_distinguishes_nonempty_unmatched_patterns_from_unrestricted` |
//! | Confined archive fingerprinting distinguishes authorized files from identical files behind a substituted parent. | an error path that no source file can reach | REQ-6038 | `tests/confined_archive_fingerprints.rs::confined_archive_fingerprints_reject_substituted_and_ungranted_paths` |
//! | An absent root yields no files, while a symlink-resolution failure records an unread root. | an error path that no source file can reach | REQ-8266 | `tests/it/workspace_source_walk.rs::source_walk_distinguishes_absent_and_unreadable_roots` |
//! | Snapshot reconciliation reuses validated hashes until fresh discovery observes a new copy. | incremental recomputation | REQ-7029 | `tests/it/workspace_api/placement.rs::discovery_from_snapshot_reuses_the_validated_source_hashes` |
//! | Temporary source staging persists edits and creations in the draft alone. | incremental recomputation | REQ-6223 | `tests/it/workspace_api/placement.rs::staged_temporary_sources_persist_in_the_draft_only` |
//! | Text-only bootstrap installs empty membership and accepts just a subsequently added source. | pure data structure or algorithm | — | `tests/it/workspace_api/apply.rs::bootstrap_without_sources_never_interns_the_working_directory` |
//! | Large shared-root compilation sets keep one primary and one view per compilation in model order. | pure data structure or algorithm | REQ-9906 | `tests/it/workspace_layout_claims.rs::source_layout_retains_all_large_compilation_set_views` |
//! | Known and excluded files preserve sibling layout eligibility, while newly admitted sources force discovery. | pure data structure or algorithm | REQ-8253 | `tests/it/workspace_layout_claims.rs::layout_unlisted_source_distinguishes_known_excluded_and_new_files` |
//! | A newly observed symlink requires full discovery despite matching known source contents. | an error path that no source file can reach | REQ-8253 | `tests/it/workspace_layout_claims.rs::layout_unlisted_source_detects_symlink_uncertainty` |
//! | Unreadable toolchain homes report warnings once in first-encounter order across roots. | pure data structure or algorithm | REQ-6038 | `tests/it/workspace_classpath_cache.rs::scan_classpath_deduplicates_unreadable_toolchains_in_order` |
//! | Classpath scans consume a complete published model during concurrent replacement. | concurrency or cancellation | — | `tests/it/workspace_classpath_cache.rs::scan_classpath_consumes_a_complete_model_during_replacement` |
//!
//! Discovery and classpath selection still read their filesystem adapters
//! directly. The focused scan tests use real minimal files to exercise
//! those adapters. Permission failures on every supported filesystem and
//! branch-by-branch archive and cache failure injection require additional
//! port coverage.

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
