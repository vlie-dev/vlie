// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa database for the Vlie platform.
//!
//! Provides the central database, Db trait, and all salsa inputs/interned types.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Reading an unset singleton handle records a dependency and re-runs once set or replaced. | incremental recomputation | REQ-0400 | `db::tests::a_query_follows_the_workspace_handle_it_read` |
//! | Every singleton handle starts unset and stores handles written through its setter. | incremental recomputation | REQ-0400 | `db::tests::singleton_handles_start_none_and_store_values` |
//! | Reapplying equal rename or extract-local options leaves cached queries verified without bumping the revision. | incremental recomputation | — | `db::tests::equal_rename_options_do_not_revalidate_queries` |
//! | `set_extension_host` writes `ActiveExtensions` at `HIGH` durability and skips equal writes. | incremental recomputation | REQ-1033 | `db::tests::set_extension_host_updates_at_high_durability_and_skips_equal_writes` |
//! | Stale lazy-load tracking is scoped to the current Salsa revision and `gc_sweep` preserves query results. | incremental recomputation | REQ-9897 | `db::tests::stale_load_is_scoped_to_current_revision_and_gc_sweep_preserves_results` |
//! | Availability level advances monotonically through all four levels and never regresses. | pure data structure or algorithm | REQ-9910 | `db::tests::set_availability_monotonic_rejects_regression` |
//! | Database clones share the live file map without duplicating registered handles. | concurrency or cancellation | REQ-8302 | `db::tests::clone_shares_files` |
//! | Raising the availability level neither waits for a snapshot nor cancels its query. | concurrency or cancellation | REQ-7920 | `db::tests::raising_availability_leaves_a_snapshot_running` |
//! | Database clones share availability updates immediately. | concurrency or cancellation | REQ-8302 | `db::tests::clone_shares_availability` |
//! | Self-referential queries with `cycle_initial` converge via fixpoint iteration without panicking. | incremental recomputation | REQ-7921 | `db::tests::cycle_recovery_converges_without_panic` |
//! | A writer cancels a concurrent worker snapshot and completes once the worker drops its handle. | concurrency or cancellation | REQ-1031 | `db::tests::writer_cancels_concurrent_snapshot_and_completes_once_dropped` |
//! | A rebuilt database answers queries identically to the original database. | incremental recomputation | — | `db::rebuild::tests::a_rebuilt_database_answers_as_the_original` |
//! | Rebuilding preserves each source file's recorded durability tier. | incremental recomputation | REQ-1033 | `db::rebuild::tests::a_rebuild_keeps_each_files_durability` |
//! | Rebuilding preserves the conservative minimum file durability after mixed-tier field writes. | incremental recomputation | REQ-1033 | `db::rebuild::tests::a_rebuild_preserves_mixed_tier_conservative_file_durability` |
//! | Rebuilding keeps the event callback installed on the target database. | incremental recomputation | — | `db::rebuild::tests::a_rebuild_keeps_the_event_callback_of_its_target` |
//! | Rebuilding copies every singleton handle, including `DiagnosticsConfig::baseline`. | incremental recomputation | — | `db::rebuild::tests::a_rebuild_copies_every_singleton_handle` |
//! | Rebuilt singleton inputs retain their `HIGH` and `MEDIUM` durability fast paths against `LOW` and `MEDIUM` writes. | incremental recomputation | REQ-1033 | `db::rebuild::tests::rebuilt_singleton_inputs_keep_durability_fast_path` |
//! | Rebuilding after a query failure preserves open editor overlay text and `LOW` durability. | error path that no source file can reach | — | `db::rebuild::tests::a_rebuild_after_query_failure_preserves_editor_text` |
//! | Database clones count as outstanding snapshots until dropped. | concurrency or cancellation | REQ-1031 | `db::rebuild::tests::clones_count_as_outstanding_snapshots` |
//! | Creating a held `FileId` updates its single `SourceFile` in place without minting a second handle. | incremental recomputation | REQ-1032 | `vfs_bridge::tests::create_of_a_held_file_updates_its_input_in_place` |
//! | Creating a held `FileId` clears stale `raw_undecodable` and `reparse_base` fields. | incremental recomputation | REQ-1032 | `vfs_bridge::tests::create_of_a_held_file_clears_undecodable_and_reparse_base` |
//! | Creating a held `FileId` at a higher durability restores the fast path across every field. | incremental recomputation | REQ-1033 | `vfs_bridge::tests::create_of_a_held_file_at_higher_durability_restores_fast_path` |
//! | Disk reloads retain the durability fast path for every field they write, including `shared`. | incremental recomputation | REQ-1033 | `vfs_bridge::tests::written_fields_keep_disk_durability_after_modify` |
//! | A durability-only raise restores the fast path for every field without changing equal lower-durability writes. | incremental recomputation | REQ-1033 | `vfs_bridge::tests::the_same_text_is_written_again_only_to_raise_its_durability` |
//! | Lowering `raw_undecodable` durability and raising it back restores the durability fast path. | incremental recomputation | REQ-1033 | `vfs_bridge::tests::lowering_undecodable_durability_then_raising_restores_fast_path` |
//! | Unrelated overlay edits keep saved-file memos on the durability fast path. | incremental recomputation | REQ-1033 | `vfs_bridge::tests::successive_overlay_modifications_keep_unrelated_disk_memos_on_the_fast_path` |
//! | Deletion clears the old input, reparse base, persisted reader, and shared handle before recreation registers a fresh input. | incremental recomputation | REQ-1097 | `vfs_bridge::tests::deletion_clears_the_old_handle_before_recreation` |
//! | `VfsChange::writes` reports true only when a change mutates database state. | incremental recomputation | — | `vfs_bridge::tests::a_change_writes_only_what_differs` |
//! | `VfsChange`'s `Debug` representation redacts source text to its byte length. | pure data structure or algorithm | — | `vfs_bridge::tests::vfs_change_debug_redacts_source_text_to_length` |
//! | Entering an independent scheduler lane clears any inherited call cancellation. | concurrency or cancellation | REQ-0788 | `cancellation::tests::entering_an_independent_scheduler_lane_clears_the_call` |
//! | A cancelled call interrupts all cloned and rebuilt handles without affecting unrelated databases. | concurrency or cancellation | REQ-0788 | `cancellation::tests::clones_and_rebuilt_databases_receive_only_their_calls_interrupt` |
//! | Attaching a database after cancellation interrupts it immediately, and `finish` clears registered tokens. | concurrency or cancellation | REQ-0788 | `cancellation::tests::attach_after_cancel_cancels_immediately_and_finish_clears_tokens` |
//! | Independent compilations declare their own files directly, and adding a refinement edge updates their declaration ownership. | incremental recomputation | REQ-2547 | `declaring::tests::skips_declaring_files_until_a_compilation_refines_another` |
//! | A compilation reads its own source path, then its build module's, and the default only when no build module owns it. | pure data structure or algorithm | REQ-9509 | `inputs::tests::a_compilation_of_no_build_module_reads_the_default_source_path` |
//! | Observing a file's trace path adds no query dependency. | incremental recomputation | REQ-8875 | `inputs::tests::tracing_path_does_not_add_a_query_dependency` |
//! | Editing a `[[lint.overrides]]` entry re-executes only the checks of files whose matching settings changed. | incremental recomputation | REQ-6227 | `lint_scope::tests::an_override_edit_reruns_only_the_files_whose_bucket_changed` |
//! | Changing one rule's parameters does not re-execute a query reading another rule's parameters. | incremental recomputation | — | `rule_params::tests::rule_params_accessor_reads_configured_value_and_isolates_invalidation` |
//! | A lazy source file skips disk I/O for hash-only queries and loads at most once across concurrent readers and rebuilds. | incremental recomputation | REQ-1160 | `text_source::tests::lazy_file_loads_once_across_concurrent_readers_and_skips_disk_for_hash_only_queries` |
//! | Replacing a lazy slot (`LazyText` hand-written `PartialEq`) or transitioning an equal-hash lazy file to loaded text invalidates dependent queries. | incremental recomputation | REQ-8304 | `text_source::tests::new_lazy_slot_and_equal_hash_lazy_to_loaded_replacement_invalidate_queries` |
//! | A lazy load hash mismatch or failure unwinds without caching and marks the revision stale. | error path that no source file can reach | REQ-8304 | `text_source::tests::hash_mismatch_and_failures_unwind_without_caching_and_mark_stale_load` |
//! | Cancellation during a lazy load leaves the source input consistent. | concurrency or cancellation | REQ-8304 | `text_source::tests::cancellation_during_lazy_load_leaves_input_consistent` |
//! | `SourceText` and `LazyText` constructors and `Debug` redact source content. | pure data structure or algorithm | — | `text_source::tests::source_text_and_lazy_text_constructors_and_debug_redact_content` |
//! | Hand-written `PartialEq` proxies on `Persisted` and `SharedContent` compare every key field plus pointer identity and guard corrupt/unknown inputs. | pure data structure or algorithm | REQ-8307 | `inputs::tests::persisted_and_shared_content_equality_and_guards` |
//! | Generated-source checks follow `[lint].generated` while fixed errors always run. | configuration, project-model or command-line parsing | — | `inputs::tests::generated_files_run_configurable_checks_only_when_the_setting_is_on` |
//! | Conventional generated directories are matched only below the workspace root. | configuration, project-model or command-line parsing | — | `inputs::tests::generated_directories_are_matched_below_the_workspace_root` |
//! | `enable_all` turns every configurable check on over a restrictive configuration. | configuration, project-model or command-line parsing | — | `inputs::tests::enable_all_turns_every_configurable_check_on_over_a_restrictive_config` |
//! | `ClassOutputDirectory`, `is_test_source`, `is_source_path_file`, `compact_profile_of`, `CompilerOptions`, `JarEntry`, and placement inputs answer per compilation. | configuration, project-model or command-line parsing | — | `inputs::tests::class_output_directory_and_helper_queries` |
//! | The file diagnostic gate respects disabled rules, severity overrides, and the lint predicate. | configuration, project-model or command-line parsing | REQ-3915 | `tests::check_enabled_at_respects_config_and_lint_predicate` |
//! | `compilation_level` and `check_enabled` follow javac `-Xlint`/`-nowarn` and kotlinc `-Wextra` flags. | configuration, project-model or command-line parsing | REQ-3915 | `tests::compilation_level_and_check_enabled_follow_compiler_flags` |
//! | `javac_reads_class_file` distinguishes bytecode and cross-compilation sources from same-compilation sources. | pure data structure or algorithm | — | `tests::javac_reads_class_file_distinguishes_bytecode_same_and_cross_compilation` |
//! | `memo_usage` reports Salsa memo, byte, and struct counts across queries. | pure data structure or algorithm | REQ-3914 | `tests::memo_usage_counts_salsa_structs_and_memos` |
//! | Folder diagnostic configuration picks the deepest matching workspace folder, ignores empty roots, and falls back to the first. | configuration, project-model or command-line parsing | — | `tests::folder_config_selection_picks_deepest_folder_and_falls_back_to_first` |
//! | `diagnostic_level`, `resolve_target_versions`, `source_origin`, `is_generated_path`, and `AvailabilityLevel::from_u8` handle feature gates and out-of-range bytes. | configuration, project-model or command-line parsing | — | `tests::diagnostic_level_and_resolve_target_versions_and_availability_fallback` |
//! | `FqName::display` omits a leading dot for the default package. | pure data structure or algorithm | — | `core_types::tests::fq_name_display_omits_leading_dot_for_default_package` |
//! | `FqName` handles heap-allocated long segments and `DeclOrigin` distinguishes every variant. | pure data structure or algorithm | — | `core_types::tests::fq_name_handles_long_segments_and_decl_origin_distinguishes_variants` |
//! | Interned handles (`Name`, `InternedPath`, `JarId`, `TypeId`) deduplicate by identity and release/source-set keys. | pure data structure or algorithm | — | `interned::tests::interned_handles_deduplicate_by_identity` |
//! | Every well-known type and annotation name maps back to its variant uniquely. | pure data structure or algorithm | — | `well_known::tests::every_well_known_name_maps_back_to_its_variant` |
//! | `FqName` and `TypeId` match well-known types and annotations across package and nested paths. | pure data structure or algorithm | — | `well_known::tests::fq_name_and_type_id_match_well_known_types_and_annotations` |
//! | Baseline matching normalizes paths, tracks per-file counts, and stabilizes volatile sync/workspace messages. | pure data structure or algorithm | — | `crates/base/vlie-diagnostics/src/baseline.rs::baseline_counts_normalize_paths_and_stabilize_volatile_messages` |
//! | Observational slow-parse timings are shared across clones, preserved across rebuilds, and cleared on file removal. | pure data structure or algorithm | — | `parse_observations::tests::parse_observations_records_slow_parses_and_survives_fast_reparse` |
//! | `DeclOrigin::in_declaring_file` rewrites every source-bearing origin variant to its declaring file. | pure data structure or algorithm | REQ-2547 | `declaring::tests::decl_origin_in_declaring_file_rewrites_every_source_variant` |
//! | KMP refinement ancestors are transitive and exclude non-refining compilations. | pure data structure or algorithm | — | `refinement::tests::ancestors_are_transitive_and_plain_compilations_stay_out` |
//! | A reader is covered by the shared source sets compiled for all of its targets. | pure data structure or algorithm | — | `refinement::tests::a_reader_is_covered_by_the_shared_sets_compiled_for_all_its_targets` |
//! | Cyclic `kmp_depends_on` edges terminate without hanging and empty graphs stay empty. | pure data structure or algorithm | REQ-9889 | `refinement::tests::cyclic_kmp_depends_on_terminates_and_empty_graph_stays_empty` |
//! | Rule parameter lookup selects the configuration of the file's owning workspace folder. | configuration, project-model or command-line parsing | — | `rule_params::tests::rule_params_accessor_respects_workspace_folder_selection` |
//! | Javac option parsing reads separate and inline option spellings identically. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::separate_and_inline_values_read_alike` |
//! | Javac `-deprecation` and `-warnunchecked` aliases enable their lint categories. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::deprecation_and_warnunchecked_enable_their_lint_categories` |
//! | Javac `-Xlint` categories follow javac's root lint defaults and preview/release rules. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::lint_categories_follow_javacs_root_lint` |
//! | Javac `-Xdoclint` options enable a group only when active at every access level. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::doclint_options_enable_a_group_at_every_access_level` |
//! | Javac `-XD` hidden options read as javac reads them. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::hidden_options_read_as_javac_reads_them` |
//! | A `--module-source-path` javac rejects records the rejection and takes no effect. | configuration, project-model or command-line parsing | REQ-6913 | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::a_module_source_path_javac_rejects_takes_no_effect` |
//! | Large, deep, and nested `--module-source-path` brace patterns validate in linear time without materializing expansions. | configuration, project-model or command-line parsing | REQ-6913 | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::large_valid_and_deep_module_source_paths_validate_without_expanding` |
//! | Malformed, duplicate, and trailing javac options parse without panicking. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-compiler-options-tests/tests/javac_options.rs::malformed_and_trailing_options_do_not_panic` |
//! | Kotlinc array options normalize empty comma items, honor `-Xjsr305-annotations`, and reject missing or invalid `-Xexplicit-api` operands. | configuration, project-model or command-line parsing | — | `kotlinc_options::tests::empty_comma_items_jsr305_aliases_and_explicit_api_operands_are_handled` |
//! | Kotlinc `-Wextra` enables extra warnings while `-nowarn` suppresses warnings. | configuration, project-model or command-line parsing | — | `kotlinc_options::tests::wextra_turns_on_extra_warnings` |
//! | Kotlin Java-nullability settings are read once per file, and again only when the compiler's options change. | incremental recomputation | — | `kotlinc_options::tests::java_nullability_settings_are_read_once_per_file_and_change_of_options` |
//! | A compiler plugin's annotations come only from the options under its exact id. | configuration, project-model or command-line parsing | — | `kotlinc_options::tests::plugin_annotations_come_only_from_the_plugin_kotlinc_loads` |
//! | `can_read_internal` follows friend archives and KMP refinements without transitivity. | configuration, project-model or command-line parsing | — | `kotlinc_options::tests::can_read_internal_follows_friends_and_refinement_without_transitivity` |
//! | Kotlinc target-platform and remaining option flags parse into structured fields. | configuration, project-model or command-line parsing | — | `kotlinc_options::tests::target_platform_and_remaining_kotlinc_flags_are_parsed` |
//! | `TestDb` clears transient input state on text edits and splits multi-file fixtures cleanly. | incremental recomputation | — | `test_db::tests::set_file_text_clears_transient_state_and_load_fixture_splits_files` |
//! | Every specification names only the four `AvailabilityLevel` variants in rising order. | pure data structure or algorithm | REQ-9891 | `tests/it/availability_levels.rs::specifications_name_only_the_four_levels` |
//! | An input is found at any depth and with any attribute arguments, and one with no assertion is reported. | pure data structure or algorithm | REQ-1044 | `tests/it/input_handle_guard.rs::an_input_with_no_assertion_is_reported` |
//! | Every `#[salsa::input]` handle is asserted `Send` and `Sync`. | pure data structure or algorithm | REQ-1044 | `tests/it/input_handle_guard.rs::every_input_handle_is_asserted_send_and_sync` |
//! | A hand-written `PartialEq` is found however its header is written, and a bound or another type's comparison is not. | pure data structure or algorithm | REQ-1038 | `tests/it/partial_eq_guard.rs::a_hand_written_partial_eq_is_found_however_its_header_is_written` |
//! | Every hand-written `impl PartialEq` across the workspace is listed in `REVIEWED` with no stale entries. | pure data structure or algorithm | REQ-1038 | `tests/it/partial_eq_guard.rs::hand_written_partial_eq_impls_are_reviewed` |
//! | Every `SalsaValue` opt-out carries a standalone `// SAFETY:` blocker comment and `vlie-common` stays free of `salsa`. | pure data structure or algorithm | REQ-1040 | `tests/it/salsa_value_guard.rs::every_salsa_value_opt_out_names_its_blocker` |

#[cfg(test)]
use vlie_test_support as _;

use std::path::Path;

use smol_str::SmolStr;
use vlie_diagnostics::SourceOrigin;

mod cancellation;
mod core_types;
mod db;
pub use cancellation::CallCancellation;
mod declaring;
mod inputs;
mod interned;
mod kotlinc_options;
mod lint_scope;
mod parse_observations;
mod refinement;
mod rule_params;
pub use kotlinc_options::{
    KotlinPluginConfig, KotlincOptions, can_read_internal, can_read_internal_from,
    java_nullability_settings_of, kotlin_api_version, kotlinc_options_of,
    sam_with_receiver_annotations_of, target_platform_of,
};
pub use vlie_compiler_options::{
    AddExports, DiagsForm, HiddenOptions, JavacOptions, JavacPlugin, LintOptions, PathProbe,
    Profile, is_java_name,
};
pub use vlie_core::TargetPlatform;
#[cfg(any(test, feature = "test-utils"))]
pub mod test_db;
mod text_source;
mod vfs_bridge;
mod well_known;

pub use core_types::{
    Annotated, BodyOwner, DeclOrigin, FqName, InnerClass, InnerMember, InnerStep, SchemaLocation,
};
pub use db::VlieDatabase;
pub use declaring::{declaring_file, physical_views, same_declaring_file};
pub use inputs::{
    ClassOutputDirectory, ClasspathCompleteness, ClasspathInput, Compilation, CompilationId,
    CompilerOptions, CompletionStats, DefaultBuild, DiagnosticsConfig, ExtensionConfigFile,
    ExtensionConfigFiles, ExternalDiagnostic, ExternalDiagnostics, ExternalPosition,
    FileCompilations, GeneratedClassFile, JarEntry, LanguageVersions, MavenCoordinates,
    ModuleAssignments, ModulePlacement, ModulePlacements, OptionsOwner, PatchArchive, Persisted,
    PersistedReader, PlatformArchive, Producer, ReparseBase, SharedArtifacts, SharedContent,
    SourceFile, SourcePaths, TokenCacheSnapshot, UsageCounts, Workspace,
};
pub use inputs::{compact_profile_of, is_source_path_file, is_test_source, javac_options_of};
pub use interned::{InternedPath, JarId, Name, TypeId};
pub use lint_scope::{CheckedFiles, FileDiagnosticsConfig};
pub use parse_observations::FullParseObservations;
pub use refinement::Refinement;
pub use rule_params::{RuleParams, rule_params, rule_params_for_code};
pub use salsa::{Cancelled, Durability};
#[cfg(any(test, feature = "test-utils"))]
pub use test_db::TestDb;
pub use text_source::{LazyText, LazyTextError, SourceText, TextLoad, TextLoader};
pub use vfs_bridge::{VfsChange, apply_vfs_changes};
pub use vlie_core::{ContentHash, FileId, JvmString, Language};
pub use vlie_diagnostics::{Baseline, Category, FileBaseline, RuleParamValue, Severity};
pub use vlie_extension_abi::{ActiveExtensions, ExtensionHost};
pub use vlie_runtime::alloc_stats;
pub use well_known::{WellKnownAnnotation, WellKnownType};

/// Database trait for the Vlie platform.
///
/// Extends [`salsa::Database`] with the file map and the input singletons.
/// Every tracked function in the workspace takes `db: &dyn Db`, so whatever
/// this trait offers can become part of a memoized result. The availability
/// level is no Salsa input, and a query that read it would keep an answer
/// that a later level makes wrong. It is therefore a method of
/// [`VlieDatabase`] alone, and a query can't reach it:
///
/// ```compile_fail,E0599
/// fn level(db: &dyn vlie_salsa::Db) -> vlie_salsa::AvailabilityLevel {
///     db.availability()
/// }
/// ```
///
/// An entry point outside Salsa takes the concrete database and reads it:
///
/// ```
/// # use vlie_test_support as _;
/// fn level(db: &vlie_salsa::VlieDatabase) -> vlie_salsa::AvailabilityLevel {
///     db.availability()
/// }
/// ```
#[salsa::db]
pub trait Db: salsa::Database {
    /// Whether a finite call using this handle has been stopped.
    fn call_cancelled(&self) -> bool {
        false
    }
    /// Record that a lazy source-text load detected a stale hash or load
    /// failure in the current Salsa revision, so concurrent blocked workers
    /// classify a resulting `PropagatedPanic` as cancellation.
    fn mark_stale_load(&self) {}
    /// Whether a lazy source-text load marked the current Salsa revision stale.
    fn has_stale_load(&self) -> bool {
        false
    }
    /// Look up the Salsa input for the given file ID.
    fn lookup_file(&self, id: FileId) -> Option<SourceFile>;
    /// Observational full-parse timings, shared outside Salsa across snapshots.
    fn full_parse_observations(&self) -> &FullParseObservations;
    /// Register or update a file handle in the database's file map.
    fn insert_file(&mut self, id: FileId, file: SourceFile);
    /// The conservative minimum durability recorded across `id`'s fields, or
    /// `None` for a file the database doesn't hold.
    fn file_durability(&self, id: FileId) -> Option<salsa::Durability>;
    /// Record the conservative minimum `durability` across `id`'s fields,
    /// which VFS durability raises compare against and a rebuild of the
    /// database gives the file again (ADR-0871).
    fn set_file_durability(&mut self, id: FileId, durability: salsa::Durability);
    /// Remove a file handle from the database's file map.
    fn remove_file(&mut self, id: &FileId);
    /// Returns the workspace input singleton, if one has been set.
    fn workspace(&self) -> Option<Workspace>;
    /// Store or replace the workspace input singleton.
    fn set_workspace(&mut self, w: Workspace);
    /// Returns the per-file target-version overrides input, if one has been set.
    ///
    /// Until set, all files resolve to [`vlie_core::TargetVersions::default`]
    /// (latest/latest) — see `project/specs/SPC-0180-target-language-versions.md`.
    fn language_versions(&self) -> Option<LanguageVersions>;
    /// Store or replace the language-versions input singleton.
    fn set_language_versions(&mut self, versions: LanguageVersions);
    /// Options for a workspace rename.
    fn rename_options(&self) -> vlie_core::config_defaults::RenameOptions;
    /// Apply the workspace rename options.
    fn set_rename_options(&mut self, options: vlie_core::config_defaults::RenameOptions);
    /// Options for extract local variable.
    fn extract_local_options(&self) -> vlie_core::config_defaults::ExtractLocalOptions;
    /// Apply extract local configuration.
    fn set_extract_local_options(
        &mut self,
        options: vlie_core::config_defaults::ExtractLocalOptions,
    );
    /// Returns the classpath input singleton (JDK + dependency JARs), if set.
    fn classpath(&self) -> Option<ClasspathInput>;
    /// Store or replace the classpath input singleton.
    fn set_classpath(&mut self, cp: ClasspathInput);
    /// Returns the per-file module-identity input singleton, if one has been set.
    ///
    /// `vlie_workspace::bootstrap_workspace` sets it from the synced or
    /// convention modules, and gold fixtures from their `// MODULE:` lines.
    fn module_assignments(&self) -> Option<ModuleAssignments>;
    /// Store or replace the module-assignments input singleton.
    fn set_module_assignments(&mut self, assignments: ModuleAssignments);
    /// Returns the per-file compilation input singleton, if one has been set.
    /// Unset means every file has an unknown compilation (ADR-0437).
    fn file_compilations(&self) -> Option<FileCompilations>;
    /// Store or replace the file-compilations input singleton.
    fn set_file_compilations(&mut self, compilations: FileCompilations);
    /// Returns the usage-counts input singleton, if a collection has set
    /// one. Unset means completion ranks with no usage statistics.
    fn completion_stats(&self) -> Option<CompletionStats>;
    /// Store the usage-counts input singleton. Set it once, then change its
    /// counts through the input's setter, which Salsa tracks.
    fn set_completion_stats(&mut self, stats: CompletionStats);
    /// Returns the per-file classpath-completeness input singleton, if one has
    /// been set. Unset means every file is treated as classpath-complete.
    fn classpath_completeness(&self) -> Option<ClasspathCompleteness>;
    /// Store or replace the classpath-completeness input singleton.
    fn set_classpath_completeness(&mut self, completeness: ClasspathCompleteness);
    /// Returns the default-build input singleton, if one has been set. Unset
    /// means the default build compiles every file.
    fn default_build(&self) -> Option<DefaultBuild>;
    /// Store or replace the default-build input singleton.
    fn set_default_build(&mut self, default_build: DefaultBuild);
    /// Returns the module-placements input singleton, if one has been set.
    /// Unset means no file is compiled with a module source path or patched
    /// into a module.
    fn module_placements(&self) -> Option<ModulePlacements>;
    /// Store or replace the module-placements input singleton.
    fn set_module_placements(&mut self, placements: ModulePlacements);
    /// Returns the source-paths input singleton, if one has been set. Unset
    /// means no file compiles with a source path (ADR-0570).
    fn source_paths(&self) -> Option<SourcePaths>;
    /// Store or replace the source-paths input singleton.
    fn set_source_paths(&mut self, paths: SourcePaths);
    /// Returns the compiler-options input singleton, if one has been set.
    /// Unset means every file compiles with javac's default options.
    fn compiler_options(&self) -> Option<CompilerOptions>;
    /// Store or replace the compiler-options input singleton.
    fn set_compiler_options(&mut self, options: CompilerOptions);
    /// Returns the outside diagnostics input singleton, if one has been set
    /// (ADR-0592). Unset means no outside producer has reported.
    fn external_diagnostics(&self) -> Option<ExternalDiagnostics>;
    /// Store or replace the outside diagnostics input singleton.
    fn set_external_diagnostics(&mut self, diagnostics: ExternalDiagnostics);
    /// Ordered folder configurations; an empty list uses the unconfigured levels.
    fn diagnostics_configs(&self) -> &[(SmolStr, DiagnosticsConfig)];
    /// The structural extension identities and activation configuration.
    fn active_extensions(&self) -> &ActiveExtensions;
    /// The immutable runtime host paired with the structural input.
    fn extension_host(&self) -> &dyn ExtensionHost;
    /// Returns the extensions' configuration files input, if one has been
    /// set (ADR-0687). Unset means no configuration file applies.
    fn extension_config_files(&self) -> Option<ExtensionConfigFiles>;
    /// Store or replace the extensions' configuration files input.
    fn set_extension_config_files(&mut self, files: ExtensionConfigFiles);
    /// Install a single diagnostic configuration for all files.
    fn set_diagnostics_config(&mut self, config: DiagnosticsConfig);
    /// Retain or replace an opaque library-cache lease alongside this database
    /// and its snapshots until dropped.
    fn set_library_cache_lease(
        &mut self,
        _lease: Option<std::sync::Arc<dyn std::any::Any + Send + Sync>>,
    ) {
    }
}

/// Whether the check that reports `kind` runs on `file`.
///
/// A stage asks this before it runs a configurable check, so a check that
/// is off costs nothing (REQ-3915). A check that can't be turned off returns
/// `true` without reading anything, so it records no dependency. A
/// configurable one reads the configuration, and a javac lint warning also
/// the options of `file`'s compilation, and a kotlinc `-Wextra` warning its
/// kotlinc arguments, inside the calling query, which is
/// what makes a change to either re-run exactly the queries whose checks it
/// switches. Whether a check can be turned off follows `kind`'s level in
/// `file` ([`diagnostic_level`]), which only a descriptor whose level depends
/// on a language feature reads from `file`'s versions.
///
/// The settings `.vlie.toml` gives `file` by path decide first: a file
/// `[lint].exclude` selects runs no configurable check, and a matching
/// `[[lint.overrides]]` entry outranks every project setting.
///
/// The project configuration decides next: a `[lint.rules]` entry decides its code
/// whatever the build says, a level turning it on and `"off"` turning it off;
/// a category the configuration turns off then turns off its remaining codes;
/// then `[lint.groups]` applies by specificity (language-scoped or `xlint:` >
/// tier > broad, with more severe winning on same-tier overlap and `"off"`
/// losing to any level), where a winning level turns on its members and `"off"`
/// turns them off regardless of build flags. Otherwise a
/// javac lint warning is on where javac's `Lint` for the compilation enables
/// its category, built from the compilation's `-Xlint` options, its release
/// and its preview setting as javac builds it; a warning javac reports only
/// under a hidden `-XD` option is on where the compilation passes that
/// option; a doclint diagnostic is on where the compilation's `-Xdoclint`
/// options enable its group for every access level; a warning that isn't
/// mandatory is off under `-nowarn`; and a diagnostic javac reports only
/// under another option of its own only where the configuration names it.
pub fn check_enabled(db: &dyn Db, file: FileId, kind: vlie_diagnostics::DiagnosticKind) -> bool {
    let base = diagnostic_level(db, file, kind);
    check_enabled_at(
        db,
        || diagnostics_config_for_file(db, file),
        kind,
        base,
        || source_origin(db, file),
        || {
            lint_on(
                kind,
                base,
                || kotlinc_options_of(db, file),
                || {
                    (
                        javac_options_of(db, file),
                        resolve_target_versions(db, file),
                    )
                },
            )
        },
    )
}

/// Whether the build's compiler options, or `kind`'s own default where they
/// say nothing, turn `kind`'s check on. `base` is its level before any
/// configuration.
fn lint_on<K, J>(
    kind: vlie_diagnostics::DiagnosticKind,
    base: vlie_diagnostics::Severity,
    kotlinc: impl FnOnce() -> Option<K>,
    javac: impl FnOnce() -> (J, vlie_core::TargetVersions),
) -> bool
where
    K: std::ops::Deref<Target = KotlincOptions>,
    J: std::ops::Deref<Target = JavacOptions>,
{
    if kind.kotlinc_extra_warning() {
        return kotlinc().is_some_and(|options| options.extra_warnings);
    }
    if kind.kotlinc_experimental_checker() {
        return kotlinc().is_some_and(|options| options.experimental_checkers);
    }
    if kind.javac_lint().is_none() {
        if matches!(
            kind.counterpart(),
            vlie_diagnostics::Counterpart::Kotlinc(_)
        ) && base == vlie_diagnostics::Severity::Warning
            && kotlinc().is_some_and(|options| options.nowarn)
        {
            return false;
        }
        return kind.enabled_by_default();
    }
    let (javac, versions) = javac();
    javac_lint_on(kind, &javac, &versions)
}

/// What `config` makes of `kind` in a written file that no path glob selects,
/// of a build that passes no compiler option, at `versions`: its level, `None`
/// where its check doesn't run, and the tier that decided it. A code off by
/// default that no setting turns on is decided by
/// [`vlie_diagnostics::DecidingTier::Default`], whatever tier gave it a level.
pub fn configured_state(
    db: &dyn Db,
    config: DiagnosticsConfig,
    kind: vlie_diagnostics::DiagnosticKind,
    versions: &vlie_core::TargetVersions,
) -> vlie_diagnostics::SeverityDecision {
    let base = kind.level(|feature| versions.kotlin_feature_enabled(feature));
    let config = config.project_wide();
    let mut decision = config.decide(db, kind, base, SourceOrigin::Written);
    let runs = !kind.configurable_at(base)
        || config.runs(db, kind, base, SourceOrigin::default, || {
            lint_on(
                kind,
                base,
                || None::<&KotlincOptions>,
                || (Box::new(JavacOptions::default()), *versions),
            )
        });
    if !runs && decision.level.is_some() {
        decision = vlie_diagnostics::SeverityDecision {
            level: None,
            tier: vlie_diagnostics::DecidingTier::Default,
        };
    }
    decision
}

/// Whether a person wrote `file` or the build generated it ([`is_generated`]).
///
/// Only a configurable check asks, so a check that can't be turned off reads
/// nothing and records no dependency on the file's provenance.
pub fn source_origin(db: &dyn Db, file: FileId) -> SourceOrigin {
    if db
        .lookup_file(file)
        .is_some_and(|source| is_generated(db, source))
    {
        SourceOrigin::Generated
    } else {
        SourceOrigin::Written
    }
}

/// Whether the build generates `source`: it lies under a source root the
/// project model declares generated, or under a conventional generated-source
/// directory (`target/generated-sources/`, `build/generated/`, ...) below the
/// workspace root. A workspace checked out under such a directory is not
/// generated for that.
///
/// Generated source is indexed and its compilation errors are reported; its
/// configurable diagnostics run only where `[lint].generated` is on.
pub fn is_generated(db: &dyn Db, source: SourceFile) -> bool {
    generated_source(db, source)
}

#[salsa::tracked(returns(copy))]
fn generated_source(db: &dyn Db, source: SourceFile) -> bool {
    is_generated_path(db, source.path(db))
}

/// Whether the build generates the file at `path`, as [`is_generated`]
/// decides it for a workspace file: `path` need not name one, so a file
/// about to be created is judged by the same rule as one that exists.
pub fn is_generated_path(db: &dyn Db, path: &str) -> bool {
    let Some(ma) = db.module_assignments() else {
        return vlie_core::is_generated_source_path(path);
    };
    ma.is_declared_generated_path(db, path)
        || vlie_core::is_generated_source_path(ma.below_workspace_root(db, path))
}

/// The level `kind` has in `file` before any configuration: the level its
/// descriptor's rule gives for `file`'s Kotlin language features (REQ-3418).
/// A descriptor with a fixed level reads nothing, so asking records no
/// dependency; one whose level depends on a feature reads `file`'s versions.
pub fn diagnostic_level(
    db: &dyn Db,
    file: FileId,
    kind: vlie_diagnostics::DiagnosticKind,
) -> vlie_diagnostics::Severity {
    match kind.level_rule() {
        vlie_diagnostics::LevelRule::Fixed(level) => level,
        rule @ vlie_diagnostics::LevelRule::Gated { .. } => {
            let versions = resolve_target_versions(db, file);
            rule.resolve(|feature| versions.kotlin_feature_enabled(feature))
        }
    }
}

/// The deepest configured workspace folder containing `path`, using workspace
/// order to break ties and the first configuration for outside files.
pub fn diagnostics_config_for_path(db: &dyn Db, path: &Path) -> Option<DiagnosticsConfig> {
    diagnostics_config_for_logical_path(db, &vlie_core::logical_path(path))
}

/// Match the same slash-separated paths that the VFS stores on source inputs,
/// including Windows verbatim paths whose native separators differ.
fn diagnostics_config_index_for_logical_path(db: &dyn Db, path: &str) -> Option<usize> {
    let configs = db.diagnostics_configs();
    configs
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, (root, _))| {
            !root.is_empty() && vlie_core::below_logical_root(path, root).is_some()
        })
        .max_by_key(|(_, (root, _))| root.len())
        .map(|(index, _)| index)
        .or_else(|| (!configs.is_empty()).then_some(0))
}

fn diagnostics_config_for_logical_path(db: &dyn Db, path: &str) -> Option<DiagnosticsConfig> {
    let index = diagnostics_config_index_for_logical_path(db, path)?;
    db.diagnostics_configs()
        .get(index)
        .map(|(_, config)| *config)
}

/// The diagnostic configuration of a source file, including its compilation
/// views, with the settings the configuration gives the file by path.
pub fn diagnostics_config_for_file(db: &dyn Db, file: FileId) -> Option<FileDiagnosticsConfig> {
    db.lookup_file(file).map_or_else(
        || {
            let (_, config) = db.diagnostics_configs().first()?;
            Some(config.project_wide())
        },
        |source| source_diagnostics_config(db, source),
    )
}

#[salsa::tracked(returns(copy))]
pub(crate) fn source_diagnostics_config_index(db: &dyn Db, source: SourceFile) -> Option<usize> {
    let configs = db.diagnostics_configs();
    if configs.len() <= 1 {
        return (!configs.is_empty()).then_some(0);
    }
    diagnostics_config_index_for_logical_path(db, source.path(db))
}

/// Matches the configuration's path globs against `source` once, for every
/// check of the file, and keeps its value when an edit to them leaves the
/// file's settings as they were.
#[salsa::tracked(returns(clone))]
fn source_diagnostics_config(db: &dyn Db, source: SourceFile) -> Option<FileDiagnosticsConfig> {
    let index = source_diagnostics_config_index(db, source)?;
    let (_, config) = db.diagnostics_configs().get(index)?;
    Some(config.at_path(db, source.path(db)))
}

/// The level the check that reports `kind` runs at in compilations of `files`
/// whose javac options are `javac` and whose versions are `versions`, which
/// is the level its findings are reported at: the most severe one it has in a
/// file that [`check_enabled`] would run it in, whatever generates the file.
/// `None` where it runs in none, so the check is skipped.
pub fn compilation_level(
    db: &dyn Db,
    files: CheckedFiles<'_>,
    kind: vlie_diagnostics::DiagnosticKind,
    javac: &JavacOptions,
    versions: &vlie_core::TargetVersions,
) -> Option<vlie_diagnostics::Severity> {
    let base = kind.level(|feature| versions.kotlin_feature_enabled(feature));
    lint_scope::level_in(db, files, kind, base, || {
        javac_lint_on(kind, javac, versions)
    })
}

/// [`compilation_level`] for a diagnostic whose level is its descriptor's
/// default, where `lint_on` says whether the compilation's javac enables
/// `kind`'s lint category. A diagnostic the build's own javac reported, which
/// its options already let through, passes `|| true`.
pub fn compilation_level_by(
    db: &dyn Db,
    files: CheckedFiles<'_>,
    kind: vlie_diagnostics::DiagnosticKind,
    lint_on: impl Fn() -> bool,
) -> Option<vlie_diagnostics::Severity> {
    lint_scope::level_in(db, files, kind, kind.default_severity(), lint_on)
}

/// [`check_enabled`] for a file whose configuration, provenance and compiler
/// options the closures read, each only where it decides.
fn check_enabled_at(
    db: &dyn Db,
    config: impl FnOnce() -> Option<FileDiagnosticsConfig>,
    kind: vlie_diagnostics::DiagnosticKind,
    base: vlie_diagnostics::Severity,
    origin: impl FnOnce() -> SourceOrigin,
    lint_on: impl FnOnce() -> bool,
) -> bool {
    if !kind.configurable_at(base) {
        return true;
    }
    match config() {
        Some(config) => config.runs(db, kind, base, origin, lint_on),
        None => origin().unconfigured_level(kind, base).is_some() && lint_on(),
    }
}

/// Whether `kind` is enabled by default or by `javac`'s options at `versions`:
/// for a descriptor with no javac lint category, its own
/// `vlie_diagnostics::DiagnosticKind::enabled_by_default` decides; for `always`,
/// Vlie's category for a key javac prints with no `-Xlint` option, `true`; and
/// for a javac lint category or `-X*` option, `javac`'s parsed options decide.
fn javac_lint_on(
    kind: vlie_diagnostics::DiagnosticKind,
    javac: &JavacOptions,
    versions: &vlie_core::TargetVersions,
) -> bool {
    // `-nowarn`: javac's `Log` writes a warning only when it is mandatory
    // (`DefaultDiagnosticHandler.report`), and `Lint` still decides whether
    // a mandatory one is reported at all.
    if javac.nowarn
        && kind.javac_lint().is_some()
        && kind.default_severity() == vlie_diagnostics::Severity::Warning
        && !kind.mandatory_javac_warning()
    {
        return false;
    }
    match kind.javac_lint_at(versions.java_compiler) {
        None => kind.enabled_by_default(),
        Some("always") => true,
        Some(hidden) if hidden.starts_with("-XD") => javac.hidden.enables(hidden),
        Some("-Xdoclint") => kind
            .doclint_group()
            .is_some_and(|group| javac.doclint.enables_everywhere(group)),
        Some(option) if option.starts_with('-') => false,
        Some(category) => javac
            .lint
            .enables(category, versions.java, versions.java_preview),
    }
}

/// The memory Salsa's memo tables hold, as its memory-usage report counts it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MemoUsage {
    /// Memoized query results.
    pub memos: usize,
    /// Bytes those memos occupy: each value's inline size plus Salsa's
    /// metadata, and heap size only for a query that declares how to measure
    /// it, which none does yet. The figure is a floor on what memos retain.
    pub bytes: usize,
    /// Salsa structs: inputs, tracked structs and interned values together,
    /// because Salsa's report names no kind. Interned types dominate, and
    /// Salsa never frees one (ADR-0871).
    pub structs: usize,
}

/// Measure what `db`'s memos hold (REQ-3914).
///
/// Walks every ingredient, so call it once analysis has finished.
pub fn memo_usage(db: &mut dyn salsa::Database) -> MemoUsage {
    let info = db.memory_usage();
    let mut usage = MemoUsage::default();
    for query in info.queries.values() {
        usage.memos += query.count();
        usage.bytes += query.size_of_fields()
            + query.size_of_metadata()
            + query.heap_size_of_fields().unwrap_or(0);
    }
    usage.structs = info
        .structs
        .iter()
        .map(|ingredient| ingredient.count())
        .sum();
    usage
}

/// Whether javac, compiling `file`, reads the class `class` from a class
/// file rather than from source: a class file's class, or a source class of
/// another known compilation, which the build compiles first and javac
/// reads from its output. A class read from a class file has what javac
/// records there, its deprecation known from the start and no varargs type
/// on a varargs parameter; a source class of the same compilation has them
/// only as javac enters it.
pub fn javac_reads_class_file(db: &dyn Db, class: TypeId<'_>, file: FileId) -> bool {
    match class.origin(db) {
        DeclOrigin::Bytecode => true,
        DeclOrigin::Source(declaring) => {
            let compilations = db.file_compilations();
            let of = |f| compilations.and_then(|c| c.compilation_of(db, f));
            let (own, theirs) = (of(file), of(declaring));
            own.is_some() && theirs.is_some() && own != theirs
        }
        _ => false,
    }
}

/// Resolves the target Java/Kotlin versions for `file`, consulting
/// [`Db::language_versions`] if set, or the default otherwise.
pub fn resolve_target_versions(db: &dyn Db, file: FileId) -> vlie_core::TargetVersions {
    let mut versions = db
        .language_versions()
        .map(|v| v.resolve(db, file))
        .unwrap_or_default();
    if let Some(options) = kotlinc_options_of(db, file) {
        versions.kotlin = options.language_version.unwrap_or(versions.kotlin);
        versions.kotlin_features = options.language_features;
        versions.kotlin_compiler = options.compiler_version;
    }
    versions
}

/// How much of the workspace the database can answer about, in the four
/// levels SPC-0100 names (REQ-9891). During startup the level only rises, in
/// declaration order (REQ-9910), and a change of level invalidates no
/// memoized result (REQ-1035).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AvailabilityLevel {
    /// The VFS is populated: lexical features, formatting and folding.
    Lexical = 0,
    /// Open files have a full tree and syntax diagnostics.
    OpenFilesParsed = 1,
    /// Every file has a diet tree and an item tree, and the indexes are built.
    FullyParsed = 2,
    /// Stubs are loaded, and resolution and inference are available.
    FullSemantic = 3,
}

impl AvailabilityLevel {
    /// The level a stored byte names.
    pub(crate) fn from_u8(val: u8) -> Self {
        match val {
            0 => Self::Lexical,
            1 => Self::OpenFilesParsed,
            2 => Self::FullyParsed,
            3 => Self::FullSemantic,
            // Values above 3 are not defined. Treat as FullSemantic but warn.
            other => {
                tracing::warn!(
                    value = other,
                    "unknown AvailabilityLevel byte; defaulting to FullSemantic"
                );
                Self::FullSemantic
            }
        }
    }

    /// The byte that stores this level.
    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Arc;

    use salsa::Setter as _;
    use vlie_core::{JavaVersion, KotlinVersion, TargetVersions};
    use vlie_diagnostics::DiagnosticKind;

    use super::*;

    fn empty_config(db: &VlieDatabase) -> DiagnosticsConfig {
        DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .durability(Durability::MEDIUM)
        .new(db)
    }

    #[test]
    fn check_enabled_at_respects_config_and_lint_predicate() {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at("/ws/A.java", "class A {}", Language::Java);
        let kind = DiagnosticKind::UnusedImport;
        let hard = DiagnosticKind::TypeMismatch;
        let enabled = |db: &dyn Db, kind, lint| {
            check_enabled_at(
                db,
                || diagnostics_config_for_file(db, file),
                kind,
                diagnostic_level(db, file, kind),
                || source_origin(db, file),
                || lint,
            )
        };

        // Without config, non-configurable always runs; configurable defers to lint_on.
        assert!(enabled(db.db(), hard, false));
        assert!(enabled(db.db(), kind, true));
        assert!(!enabled(db.db(), kind, false));

        // Disabling the rule turns it off even when lint_on returns true.
        let cfg = DiagnosticsConfig::builder(
            BTreeSet::from([kind.code().to_string()]),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .new(db.db());
        db.db_mut().set_diagnostics_config(cfg);
        assert!(!enabled(db.db(), kind, true));

        // An explicit rule severity override enables it even when lint_on is false.
        cfg.set_disabled_rules(db.db_mut()).to(BTreeSet::new());
        cfg.set_severity_overrides(db.db_mut()).to(BTreeMap::from([(
            kind.code().to_string(),
            Severity::Warning,
        )]));
        assert!(enabled(db.db(), kind, false));
    }

    #[test]
    fn compilation_level_and_check_enabled_follow_compiler_flags() {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at("/ws/mod/A.java", "class A {}", Language::Java);
        let (_, kt_file) = db.add_file_at("/ws/mod/B.kt", "fun b() {}", Language::Kotlin);

        // Find one non-mandatory javac lint warning and one kotlinc extra warning.
        let javac_lint_kind = DiagnosticKind::ALL
            .iter()
            .copied()
            .find(|k| {
                k.configurable()
                    && k.javac_lint().is_some_and(|l| l == "serial")
                    && !k.mandatory_javac_warning()
            })
            .expect("a serial javac lint warning exists");
        let kotlinc_extra = DiagnosticKind::ALL
            .iter()
            .copied()
            .find(|k| k.configurable() && k.kotlinc_extra_warning())
            .expect("a kotlinc -Wextra warning exists");

        let versions = TargetVersions::default();
        let default_javac = JavacOptions::default();
        let serial_on = JavacOptions::parse(&["-Xlint:serial".to_string()]);
        let nowarn = JavacOptions::parse(&["-Xlint:serial".to_string(), "-nowarn".to_string()]);

        assert_eq!(
            compilation_level(
                db.db(),
                CheckedFiles::Files(&[file]),
                javac_lint_kind,
                &default_javac,
                &versions,
            ),
            None
        );
        assert_eq!(
            compilation_level(
                db.db(),
                CheckedFiles::Files(&[file]),
                javac_lint_kind,
                &serial_on,
                &versions,
            ),
            Some(Severity::Warning)
        );
        assert_eq!(
            compilation_level(
                db.db(),
                CheckedFiles::Files(&[file]),
                javac_lint_kind,
                &nowarn,
                &versions,
            ),
            None
        );

        // Kotlinc `-Wextra` enables extra warnings on that compilation's files.
        assert!(!check_enabled(db.db(), kt_file, kotlinc_extra));
        let comp = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(kt_file, comp.clone())]),
            BTreeMap::from([(
                comp,
                Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(&["-Wextra".to_string()]))),
                    ..Default::default()
                },
            )]),
        );
        db.db_mut().set_file_compilations(table);
        assert!(check_enabled(db.db(), kt_file, kotlinc_extra));
    }

    #[test]
    fn javac_reads_class_file_distinguishes_bytecode_same_and_cross_compilation() {
        let mut db = TestDb::new();
        let (_, f1) = db.add_java("class A {}");
        let (_, f2) = db.add_java("class B {}");
        let (_, f3) = db.add_java("class C {}");

        let main = CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let test = CompilationId {
            module: "app".into(),
            name: "test".into(),
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(f1, main.clone()), (f2, main), (f3, test)]),
            BTreeMap::new(),
        );
        db.db_mut().set_file_compilations(table);

        let fqn = FqName::from_segments("p", &["T"]);
        let bytecode = TypeId::new(db.db(), DeclOrigin::Bytecode, fqn.clone());
        let same_comp = TypeId::new(db.db(), DeclOrigin::Source(f2), fqn.clone());
        let other_comp = TypeId::new(db.db(), DeclOrigin::Source(f3), fqn.clone());
        let err = TypeId::new(db.db(), DeclOrigin::Error, fqn);

        assert!(javac_reads_class_file(db.db(), bytecode, f1));
        assert!(!javac_reads_class_file(db.db(), same_comp, f1));
        assert!(javac_reads_class_file(db.db(), other_comp, f1));
        assert!(!javac_reads_class_file(db.db(), err, f1));
        // Unassigned caller file has unknown compilation, so source classes stay false.
        assert!(!javac_reads_class_file(
            db.db(),
            other_comp,
            FileId::new(99)
        ));
    }

    #[test]
    fn memo_usage_counts_salsa_structs_and_memos() {
        let mut db = VlieDatabase::new();
        let before = memo_usage(&mut db);
        let sf = SourceFile::new(
            &db,
            FileId::new(0),
            SourceText::from("class A {}"),
            ContentHash::of("class A {}"),
            Language::Java,
            SmolStr::new("A.java"),
        );
        db.insert_file(FileId::new(0), sf);
        let _ = is_generated(&db, sf);
        let after = memo_usage(&mut db);
        assert!(after.structs > before.structs);
        assert!(after.memos > before.memos);
        assert!(after.bytes >= before.bytes);
    }

    #[test]
    fn folder_config_selection_picks_deepest_folder_and_falls_back_to_first() {
        let mut db = TestDb::new();
        let cfg_root = empty_config(db.db());
        let cfg_sub = empty_config(db.db());
        let cfg_other = empty_config(db.db());

        // Empty list returns None.
        assert!(diagnostics_config_for_path(db.db(), Path::new("/ws/a.java")).is_none());

        db.db_mut().set_diagnostics_configs(vec![
            (SmolStr::new("/ws"), cfg_root),
            (SmolStr::new("/ws/sub"), cfg_sub),
            (SmolStr::new("/other"), cfg_other),
        ]);

        assert!(diagnostics_config_for_path(db.db(), Path::new("/ws/sub/A.java")) == Some(cfg_sub));
        assert!(
            diagnostics_config_for_path(db.db(), Path::new("/ws/sub2/A.java")) == Some(cfg_root),
            "prefix match must respect path segment boundary"
        );
        assert!(
            diagnostics_config_for_path(db.db(), Path::new("/outside/A.java")) == Some(cfg_root),
            "outside paths fall back to the first folder"
        );

        // A module without files uses its descriptor's folder. An empty
        // default scope falls back to the first folder.
        let module = SmolStr::new("submod");
        let kind = DiagnosticKind::UnusedImport;
        cfg_root
            .set_severity_overrides(db.db_mut())
            .to(BTreeMap::from([(
                kind.code().to_string(),
                Severity::Warning,
            )]));
        cfg_sub
            .set_severity_overrides(db.db_mut())
            .to(BTreeMap::from([(kind.code().to_string(), Severity::Hint)]));
        let opts = CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::default(),
            BTreeMap::from([(module.clone(), PathBuf::from("/ws/sub/pom.xml"))]),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(opts);
        assert_eq!(
            compilation_level_by(db.db(), CheckedFiles::Module(&module), kind, || false),
            Some(Severity::Hint)
        );
        assert_eq!(
            compilation_level_by(db.db(), CheckedFiles::Default, kind, || false),
            Some(Severity::Warning)
        );
        let (_, file) = db.add_file_at("/ws/sub/A.java", "class A {}", Language::Java);
        assert!(diagnostics_config_for_file(db.db(), file) == Some(cfg_sub.project_wide()));
        assert_eq!(
            compilation_level_by(db.db(), CheckedFiles::Files(&[file]), kind, || false),
            Some(Severity::Hint)
        );

        // An empty folder root must not match arbitrary paths; outside absolute
        // paths still fall back to the first folder in workspace order.
        let cfg_empty = empty_config(db.db());
        db.db_mut().set_diagnostics_configs(vec![
            (SmolStr::new("/ws"), cfg_root),
            (SmolStr::new(""), cfg_empty),
        ]);
        assert!(
            diagnostics_config_for_path(db.db(), Path::new("/outside/A.java")) == Some(cfg_root),
            "later empty root must not steal outside paths from the first folder"
        );
    }

    #[test]
    fn diagnostic_level_and_resolve_target_versions_and_availability_fallback() {
        let mut db = TestDb::new();
        let (_, file) = db.add_kotlin("fun f() {}");

        let default_versions = resolve_target_versions(db.db(), file);
        assert_eq!(default_versions, TargetVersions::default());

        let lv = LanguageVersions::new(
            db.db(),
            BTreeMap::from([(
                file,
                TargetVersions {
                    java: JavaVersion(17),
                    kotlin: KotlinVersion::V2_0,
                    ..TargetVersions::default()
                },
            )]),
            TargetVersions::default(),
        );
        db.db_mut().set_language_versions(lv);
        let resolved = resolve_target_versions(db.db(), file);
        assert_eq!(resolved.java, JavaVersion(17));
        assert_eq!(resolved.kotlin, KotlinVersion::V2_0);

        // Kotlinc options override kotlin version and language features.
        let comp = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let fc = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file, comp.clone())]),
            BTreeMap::from([(
                comp,
                Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                        "-language-version=2.2".to_string(),
                        "-XXLanguage:+ForbidParenthesizedLhsInAssignments".to_string(),
                    ]))),
                    ..Default::default()
                },
            )]),
        );
        db.db_mut().set_file_compilations(fc);
        let resolved = resolve_target_versions(db.db(), file);
        assert_eq!(resolved.kotlin, KotlinVersion::V2_2);
        assert_eq!(
            diagnostic_level(db.db(), file, DiagnosticKind::KWrappedLhsInAssignment),
            Severity::Error
        );
        assert_eq!(
            diagnostic_level(db.db(), file, DiagnosticKind::TypeMismatch),
            Severity::Error
        );
        assert_eq!(source_origin(db.db(), file), SourceOrigin::Written);
        assert_eq!(
            source_origin(db.db(), FileId::new(999)),
            SourceOrigin::Written
        );
        assert!(is_generated_path(
            db.db(),
            "target/generated-sources/A.java"
        ));
        assert!(!is_generated_path(db.db(), "src/main/java/A.java"));

        // Unknown availability bytes saturate to FullSemantic without panicking.
        assert_eq!(
            AvailabilityLevel::from_u8(99),
            AvailabilityLevel::FullSemantic
        );
    }
}
