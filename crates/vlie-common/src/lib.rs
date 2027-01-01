// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Common types for the Vlie language server platform.
//!
//! This crate provides the foundational types shared across all Vlie crates:
//! the [`SyntaxKind`] token taxonomy, the unified [`Diagnostic`] type, and the
//! diagnostic kind enums for every pipeline stage.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Buffered atomic publication supports seeking and replaces the entire file. | a pure data structure or algorithm | REQ-8627 | `fs::tests::atomic_replaces_the_whole_file` |
//! | A writer failure preserves the old file and removes the temporary file. | an error path that no source file can reach | REQ-8627 | `fs::tests::atomic_writer_failure_preserves_the_old_file` |
//! | A rename failure removes the temporary file. | an error path that no source file can reach | REQ-8627 | `fs::tests::atomic_rename_failure_removes_the_temporary_file` |
//! | Directory synchronization reports real I/O errors. | an error path that no source file can reach | REQ-8627 | `fs::tests::atomic_directory_sync_only_ignores_unsupported_errors` |
//! | Concurrent writers publish whole files. | concurrency or cancellation | REQ-8627 | `fs::tests::atomic_concurrent_writers_publish_whole_files` |
//! | Exclusive renames refuse a destination created before the final move. | an error path that no source file can reach | REQ-0677 | `filesystem::tests::exclusive_rename_refuses_a_late_destination` |
//! | Batch and background saturation leaves an interactive worker free. | concurrency or cancellation | REQ-1300 | `scheduler::tests::saturated_lanes_leave_an_interactive_worker` |
//! | Every session shares the fixed workers and batch permits. | concurrency or cancellation | REQ-6222 | `scheduler::tests::sessions_share_fixed_workers_and_batch_admission` |
//! | Interactive work does not purge the allocator, and batch and background work does. | concurrency or cancellation | REQ-9883 | `tests/scheduler.rs::interactive_work_does_not_purge_allocator` |
//! | The end of a session cancels its detached tasks on a shared runtime. | concurrency or cancellation | REQ-9959 | `context::tests::ending_a_session_cancels_only_its_detached_tasks` |
//! | Every compiler-input header line is part of a verdict's hash | pure algorithm | REQ-9425 | `verdict::tests::the_source_hash_covers_the_compiler_input_header_lines` |
//! | Editing a compiler input changes the hash, and editing an origin does not | pure algorithm | REQ-9425 | `verdict::tests::editing_a_compiler_input_line_changes_the_source_hash` |
//! | Work handed to another thread keeps the context it was handed over in | concurrency or cancellation | REQ-9956 | `context::tests::carried_work_runs_in_the_context_it_was_handed_over_in` |
//! | What is done once per context is done for each | concurrency or cancellation | REQ-9956 | `context::tests::each_context_is_first_once` |
//! | A logical path is below its root at a segment boundary, also after a Windows verbatim prefix. | a pure data structure or algorithm | REQ-7423 | `path::tests::logical_paths_are_below_their_root_at_a_segment_boundary` |
//! | A Windows root is found in each spelling, plain and escaped. | a pure data structure or algorithm | REQ-6222 | `path::tests::a_root_is_stripped_in_each_spelling` |
//! | A header key is hashed however it is spaced | pure algorithm | REQ-9425 | `verdict::tests::the_source_hash_reads_a_key_however_it_is_spaced` |
//! | A disabled stage does not extract fields or create a timer. | a pure data structure or algorithm | REQ-8877 | `stage_spans::tests::disabled_stage_does_not_extract_identity_or_start_timer` |
//! | An unwinding stage closes without a successful completion. | concurrency or cancellation | REQ-8877 | `stage_spans::tests::unwinding_closes_the_stage_without_a_completion` |
//! | A completed stage records elapsed nanoseconds as an unsigned 64-bit number. | a pure data structure or algorithm | REQ-8877 | `stage_spans::tests::completion_records_numeric_elapsed_nanoseconds` |
//! | Existing and missing canonical filesystem targets round-trip through logical paths. | a pure data structure or algorithm | REQ-6221 | `path::tests::logical_path_round_trips_to_a_canonical_filesystem_target` |
//! | Windows verbatim drive and UNC logical paths recover native separators. | a pure data structure or algorithm | REQ-6221 | `path::tests::windows_verbatim_logical_paths_restore_native_separators` |
//! | Relative path joins preserve native symlink parent traversal outside Windows verbatim roots. | a pure data structure or algorithm | — | `path::tests::join_path_preserves_native_join_for_ordinary_paths` |
//! | Every advisory theme is in exactly one diagnostic tier, and no other theme is in one. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::every_advisory_theme_has_exactly_one_tier` |
//! | A diagnostic tier holds exactly the codes of its decided themes, per language. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::a_tier_holds_the_codes_of_its_decided_themes` |
//! | An advisory group holds every advisory code of its language. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::an_advisory_group_holds_every_advisory_code_of_its_language` |
//! | `compiler-warnings` holds every configurable compiler warning. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::compiler_warnings_holds_every_configurable_compiler_warning` |
//! | An `xlint:` group holds every code of its javac lint category. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::an_xlint_group_holds_every_code_of_its_category` |
//! | No group holds a non-configurable or internal code. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::no_fixed_or_internal_code_is_in_any_group` |
//! | The built-in group spellings are exactly the specified ones. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::the_built_in_spellings_are_exactly_the_specified_ones` |
//! | A name outside the built-in set names no group. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::a_name_outside_the_built_in_set_is_rejected` |
//! | An unknown group name suggests the closest valid one. | a pure data structure or algorithm | REQ-6227 | `diagnostics::groups::tests::an_unknown_name_suggests_the_closest_one` |
//! | A suggestion has the fewest edits, ignoring case, and is the first of equals. | a pure data structure or algorithm | — | `spelling::tests::picks_the_fewest_edits_and_the_first_of_equals` |
//! | Every descriptor's compiler counterpart maps back to its code. | a pure data structure or algorithm | REQ-9428 | `diagnostics::keymap::tests::every_descriptor_with_a_compiler_counterpart_is_in_the_map` |
//! | A fragment narrows a shared javac key to its own codes. | a pure data structure or algorithm | REQ-9428 | `diagnostics::keymap::tests::a_fragment_narrows_a_shared_javac_key` |
//! | A symbol kind narrows a shared javac key to its own codes. | a pure data structure or algorithm | REQ-9428 | `diagnostics::keymap::tests::a_symbol_kind_narrows_a_shared_javac_key` |
//! | A key about javac's own start is outside the comparison, not unmapped. | a pure data structure or algorithm | REQ-9428 | `diagnostics::keymap::tests::a_key_outside_the_comparison_is_not_unmapped` |
//! | Primitive patterns have a preview window from Java 23 through Java 27. | a pure data structure or algorithm | REQ-6224 | `version::tests::primitive_patterns_preview_window` |
//! | A comment in a fixture's file declares no module | pure algorithm | REQ-9424 | `fixture::tests::a_comment_names_no_module` |
//! | A file behind a marker keeps the line endings of the fixture. | a pure data structure or algorithm | REQ-9424 | `fixture::tests::a_marked_file_keeps_its_line_endings` |
//! | A transient archive result is never shared with another caller holding the same requested key. | concurrency or cancellation | REQ-3115 | `archive_memo::tests::archive_memo_does_not_share_another_callers_transient_result` |
//! | Archive memo eviction preserves in-flight single-flight builds and releases the allowance on unwind. | concurrency or cancellation | REQ-3115 | `archive_memo::tests::archive_memo_shares_concurrent_misses_under_eviction_pressure` |
//! | A runtime image hashes all its bytes despite a ZIP-like footer. | pure data structure or algorithm | REQ-3108 | `file_id::tests::runtime_image_hash_includes_bytes_before_a_zip_like_tail` |
//! | ZIP64 locator archives hash as whole files even with small legacy fields. | pure data structure or algorithm | REQ-3108 | `file_id::tests::zip64_locator_requires_a_whole_file_hash_even_with_small_legacy_fields` |
//! | A settled archive digest is read once across classpath scans and opened readers. | pure data structure or algorithm | REQ-3108 | `file_id::tests::settled_archive_digest_is_shared_by_the_scan_and_open_readers` |
//! | Valid dense and bounded sparse snapshot namespaces pass validation. | a pure data structure or algorithm | REQ-8253 | `file_id::namespace::tests::valid_dense_and_sparse_snapshot_namespaces_succeed` |
//! | Reserved, out-of-range, overly sparse, duplicate, and excess snapshot IDs are rejected. | an error path that no source file can reach | REQ-8253 | `file_id::namespace::tests::snapshot_namespace_rejects_reserved_out_of_range_sparse_duplicate_and_excess_ids` |
//! | Atomic replacement leaves the previous report intact | concurrency or cancellation | REQ-9501 | `filesystem::publish::tests::replacement_keeps_the_previous_file_intact` |
//! | A report is replaced while a reader holds the previous one open | concurrency or cancellation | REQ-9501 | `filesystem::publish::tests::replacement_leaves_an_open_reader_its_report` |
//! | Atomic replacement retains the existing report access mode | a pure data structure or algorithm | REQ-0768 | `filesystem::publish::tests::replacement_preserves_existing_access_mode` |
//! | Failed publication cleans up the temporary file | an error path that no source file can reach | REQ-3227 | `filesystem::publish::tests::publication_failure_leaves_no_temporary_file` |
//! | Report publication preserves a special file at the destination | an error path that no source file can reach | REQ-3227 | `filesystem::publish::tests::publication_does_not_replace_a_socket` |
//! | Publication stays in the parent directory it opened | concurrency or cancellation | REQ-8259 | `filesystem::publish::tests::publication_stays_in_the_opened_parent_when_its_name_is_replaced` |
//! | A confined publication replaces a report a reader holds open | concurrency or cancellation | REQ-9501 | `filesystem::publish::tests::confined_publication_replaces_a_file_a_reader_holds_open` |
//! | A confined publication refuses a FIFO that took the destination's place | concurrency or cancellation | REQ-8259 | `filesystem::publish::tests::confined_publication_refuses_a_late_fifo_without_blocking` |
//! | A confined publication refuses a destination replaced by a link | concurrency or cancellation | REQ-8259 | `filesystem::publish::tests::confined_publication_refuses_a_linked_destination` |
//! | An answer no caller waits for, a panic's payload and what dropping them raises can panic when dropped without ending the process. | concurrency or cancellation | — | `scheduler::tests::an_unread_answer_that_panics_when_dropped_stays_in_its_worker` |
//! | A caller that waits gets the payload of a panic in its work. | concurrency or cancellation | — | `scheduler::tests::a_waiting_caller_gets_the_payload_of_a_panic` |
//! | A directory that two Windows variables name is searched once for JDKs. | configuration, project-model or command-line parsing | — | `jdk::tests::each_program_files_directory_is_searched_once` |
//! | A resized block that is freed is not retained by its span. | a pure data structure or algorithm | REQ-3909 | `alloc_stats::tests::a_resized_and_freed_block_is_not_retained` |
//! | A stack size that is not Unicode warns like any other malformed one. | configuration, project-model or command-line parsing | — | `depth::tests::a_stack_size_that_is_not_unicode_warns` |
//! | `..` after a missing directory is refused, and the error names the path. | an error path that no source file can reach | — | `path::tests::a_parent_of_a_missing_directory_is_refused_by_name` |
//! | Every default named import is in the order its binary search needs. | a pure data structure or algorithm | — | `kmp::tests::every_default_named_import_is_found` |
//! | Vendor and early-access forms of a JDK `release` file give its feature version, and malformed ones give none. | configuration, project-model or command-line parsing | REQ-9985 | `version::tests::a_release_file_gives_its_jdk_feature_version` |
//! | A Kotlin release suffix leaves its language version, and a number no release has gives none. | configuration, project-model or command-line parsing | — | `version::tests::a_kotlin_release_suffix_leaves_its_language_version` |
//! | A signed Kotlin version is malformed. | configuration, project-model or command-line parsing | — | `version::tests::a_signed_kotlin_version_is_malformed` |
//! | A named language feature switch beats an opt-in flag in either order. | configuration, project-model or command-line parsing | — | `kotlin_features::tests::a_named_switch_beats_an_opt_in_flag_in_either_order` |
//! | `-progressive` leaves off a change that kotlinc keeps out of it. | configuration, project-model or command-line parsing | — | `kotlin_features::tests::progressive_leaves_the_flexible_type_argument_change_off` |
//! | `-Xintrinsic-const-evaluation` opts in to its feature. | configuration, project-model or command-line parsing | — | `kotlin_features::tests::the_intrinsic_const_evaluation_flag_opts_in` |
//! | An annotation kotlinc never reads is ignored under every option. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::an_annotation_kotlinc_never_reads_stays_ignored_under_every_option` |
//! | A nullability override of a package covers only what the package declares. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::a_package_override_covers_only_the_package_it_names` |
//! | An ignored annotation says nothing, a strict one prevails and contradicting ones cancel. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::the_annotations_of_a_type_have_to_agree` |
//! | The innermost scope with a default decides, unless its defaults contradict each other. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::the_innermost_scope_gives_the_default` |
//! | Ignoring JSpecify or all of JSR-305 turns every scope default off. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::ignoring_one_family_turns_every_scope_default_off` |
//! | JSpecify has one level for its whole package. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::jspecify_has_one_level_for_the_whole_package` |
//! | Only `-Xjsr305` decides the level of a JSR-305 qualifier. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::a_nullability_override_leaves_jsr305_qualifiers_alone` |
//! | A global JSR-305 `strict` or `ignore` reaches annotations under migration. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::a_global_jsr305_level_reaches_annotations_under_migration` |
//! | `enable` is the global JSR-305 `strict`. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::the_enable_spelling_of_the_jsr305_level_is_strict` |
//! | Jakarta annotations are strict from Kotlin 2.4. | configuration, project-model or command-line parsing | REQ-9721 | `java_nullability::tests::androidx_recently_annotations_warn_and_jakarta_is_strict_from_2_4` |
//! | A content hash reads back from 32 hexadecimal digits and from no other text. | a pure data structure or algorithm | — | `file_id::tests::a_hash_reads_back_from_hexadecimal_digits_alone` |
//! | A change time out of a clock's range never settles. | an error path that no source file can reach | REQ-3108 | `file_id::tests::a_change_time_out_of_range_never_settles` |

#[cfg(test)]
use vlie_test_support as _;

pub mod alloc_stats;
pub mod archive_memo;
pub mod cancellation;
pub mod config_defaults;
pub mod context;
pub mod counters;
pub mod depth;
mod diagnostics;
pub mod evaluation;
mod file_id;
pub mod filesystem;
mod fixture;
pub mod fs;
mod generated;
mod import_order;
mod indent;
pub mod isolation;
mod java_charset;
mod java_nullability;
mod javac_args;
pub mod jdk;
mod jvm_string;
pub mod kmp;
mod kotlin_features;
pub mod kotlin_testdata;
mod kotlinc_changes;
mod language;
pub mod memory;
mod path;
pub mod phase_spans;
#[cfg(feature = "serde")]
mod reference;
pub mod scheduler;
mod spelling;
pub mod stage_spans;
mod syntax_kind;
pub mod testing;
mod token;
mod undecodable;
mod verdict;
mod version;

pub use diagnostics::{
    Category, CompilerKeyMap, Counterpart, DecidingTier, Diagnostic, DiagnosticContext,
    DiagnosticGroup, DiagnosticKind, DiagnosticReport, DiagnosticTag, GroupLanguage, InvalidGlob,
    JavacStage, LevelRule, LevelTable, PathGlobs, PathLints, PathOverride, PathSettings,
    RelatedInformation, RuleParamSpec, RuleParamType, RuleParamValue, Severity, SeverityDecision,
    SeverityOverrides, SourceOrigin, SuppressionIndex, SuppressionName, SuppressionTool,
    TextReplacement, ThemeKind, Tier, TypeName, UnknownGroup, XlintCategory,
    debug_assert_declared_codes, javac_default_lint,
};
pub use file_id::{
    ContentHash, FileId, FileStamp, SERVICE_DESCRIPTOR_PREFIX, SnapshotIdentityError,
    SnapshotIdentityNamespace, classpath_service_name,
};
pub use fixture::{
    FixtureFile, JAR_MANIFEST, SOURCE_PATH_DIR, build_modules, carries_javac_verdict,
    class_path_jars, declared_module, module_path_jars, patch_archives, patch_module_args,
    split_multi_file_fixture,
};
pub use generated::{GENERATED_SOURCE_DIRS, is_generated_source_path, may_hold_generated_source};
pub use import_order::{AliasImports, StaticImports};
pub use indent::IndentStyle;
pub use java_charset::java_charset;
pub use java_nullability::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, JavaNullness,
    JavaQualifier, JavaScopeDefault, JavaScopeDefaults, JavaTypePosition, JavaTypePositions,
    is_java_scope_default_fqn, is_mutability_annotation_fqn, java_nullness_annotation,
};
pub use javac_args::javac_option_takes_value;
pub use jvm_string::JvmString;
pub use kmp::{
    Compilation, KOTLIN_DEFAULT_NAMED_IMPORTS, KmpMetadataVisibility, SourceSet, SourceSetKind,
    TargetPlatform, classify_source_set, kotlin_default_named_import,
};
pub use kotlin_features::{
    KOTLIN_FEATURES, KotlinFeature, KotlinFeatureKind, KotlinFeatures, kotlin_feature,
    kotlinc_experimental_checkers, kotlinc_extra_warnings,
};
pub use kotlin_testdata::{
    KotlinTestBundle, KotlinTestDirectives, KotlinTestFile, KotlinTestModule, KotlinTestSection,
    KotlinTestSectionKind, parse_kotlin_testdata, split_kotlin_testdata_sections,
    strip_kotlin_diagnostic_markers,
};
pub use kotlinc_changes::{KotlinCompilerVersion, KotlincChange};
pub use language::{Language, is_java_module_info_path};
pub use path::{
    Backslash, RootSpelling, below_logical_root, canonical_target, configured_user_cache_dir,
    join_path, logical_path, path_from_bytes, path_from_logical, replace_root,
    repo_group_cache_dir, require_under, user_cache_dir, user_config_dir,
};
#[cfg(feature = "serde")]
pub use reference::{
    CompilerPins, FixtureCompiler, ProcessorPins, REFERENCE_PINS, ReferencePins, ReferencePinsError,
};
pub use spelling::closest_name;
pub use syntax_kind::SyntaxKind;
pub use token::Token;
pub use undecodable::{Undecodable, UndecodableSequence};
pub use vlie_java_ident::{
    is_java_identifier_chars as is_java_identifier, is_java_identifier_ignorable,
    is_java_identifier_part, is_java_identifier_start,
};
/// Semantic compiler type records and comparison.
#[cfg(feature = "serde")]
pub mod inferred_types;
pub use verdict::{
    FixtureHeaderEncoding, FixtureHeaderSplit, Verdict, VerdictDiagnostic, fixture_header_line,
    fixture_source_hash, is_kotlin_fixture_option, javac_column_offset,
};
pub use version::{
    FeatureStatus, JAVA_FEATURES, JavaFeature, JavaFeatureRow, JavaVersion, KotlinVersion,
    ParseKotlinVersionError, TargetVersions, jdk_feature_version,
};

/// What each crate's `set_memo_capacity` sizes its LRU-bounded queries for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MemoBudget {
    /// A pool of `threads` workers, `scale` times wider. A query whose size
    /// equals its declared `lru` is left alone, because setting a capacity
    /// costs allocations even at the declared size: on pmd, about 10 million
    /// more.
    Pool {
        /// The worker count analysis runs on.
        threads: usize,
        /// The user's multiplier, `[analysis] memo_scale`.
        scale: usize,
    },
    /// The sizes [`MemoBudget::Pool`] gives, set on every query, the ones at
    /// their declared size included, which restores them after a
    /// [`MemoBudget::Flush`].
    Restore {
        /// The worker count analysis runs on.
        threads: usize,
        /// The user's multiplier, `[analysis] memo_scale`.
        scale: usize,
    },
    /// One memo per query, which the language server's soft flush sets before
    /// it sweeps (ADR-0871). The value is 1 because Salsa reads a capacity of
    /// 0 as unbounded.
    Flush,
}

impl MemoBudget {
    /// The capacity to set on a query declared with `lru = base` that keeps
    /// `per_worker` memos for each worker, or `None` to leave it alone.
    pub fn capacity(self, base: usize, per_worker: usize) -> Option<usize> {
        match self {
            MemoBudget::Pool { threads, scale } => memo_capacity(base, threads, per_worker, scale),
            MemoBudget::Restore { threads, scale } => {
                Some(memo_capacity(base, threads, per_worker, scale).unwrap_or(base))
            }
            MemoBudget::Flush => Some(1),
        }
    }
}

/// Memo capacity for a query whose single-threaded cap is `base`, on a pool of
/// `threads` workers, scaled by a user-supplied `scale`.
///
/// A query's LRU cap is a count of retained results. It must comfortably exceed
/// the number of workers that can hold a live entry at once, or workers evict
/// each other's in-flight memos and turn hits into re-executions.
///
/// The `threads * per_worker` term exists for that, and is deliberately sized so
/// it changes nothing at today's core counts — at 16 workers it returns `None`
/// and nothing is set: measured on pmd (3,322 files,
/// 24,663 bodies) at 1 and 16 workers, every query executes exactly once per
/// input — `full_cst` 3,322 times against an LRU of 64, `inference` 24,666
/// against an LRU of 128. Nothing is re-executed, because a batch analyzes each
/// file once and never revisits it, and evicting a memo nobody asks for again is
/// free. Raising the caps would buy memory, not speed: `full_cst` retains 84% of
/// what it allocates.
///
/// The term is insurance against a machine large enough for the premise to
/// become true — on 128 cores an LRU of 64 is smaller than the number of
/// simultaneously live parses — and `scale` is for the workload where the
/// premise is different in kind rather than in degree: an editor revisits files
/// on every keystroke, so a memo evicted there is re-executed for real.
/// Returns `None` when the result would equal `base` — the caller should then
/// leave the declared `lru = N` alone rather than re-asserting it. Setting a
/// capacity is not free even when the number is unchanged: on pmd, calling the
/// setter with the same values the attribute already declares moved the run from
/// 176,726,470 allocations to 186,530,302. The declared cap and an explicitly
/// set one of the same size are not the same thing, so the default path must not
/// touch it.
fn memo_capacity(base: usize, threads: usize, per_worker: usize, scale: usize) -> Option<usize> {
    let capacity = base
        .max(threads.saturating_mul(per_worker))
        .saturating_mul(scale.max(1));
    (capacity != base).then_some(capacity)
}
