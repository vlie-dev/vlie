// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure foundational types, FileId, ContentHash, Language, language
//! versions, JLS character tables, and ProcessRunner.
//!
//! Foundational pure types shared across Vlie crates: file identities,
//! logical paths, Java/Kotlin language versions and feature tables, Java
//! identifier character classes, nullability models, KMP metadata, and the
//! external process port.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | The ASCII fast paths agree with the Unicode general category table for all 128 ASCII characters. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/java_ident.rs::the_ascii_fast_path_agrees_with_the_category_table` |
//! | Java identifier character classes follow JLS 3.8 outside ASCII and differ from Rust's own predicates. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/java_ident.rs::an_identifier_follows_the_java_character_classes` |
//! | A logical path is below its root at a segment boundary, also after a Windows verbatim prefix. | a pure data structure or algorithm | REQ-7423 | `tests/crates/vlie-core-tests/tests/paths.rs::logical_paths_are_below_their_root_at_a_segment_boundary` |
//! | A Windows root is found in each spelling, plain and escaped. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlie-core-tests/tests/paths.rs::a_root_is_stripped_in_each_spelling` |
//! | Relative path joins preserve native symlink parent traversal outside Windows verbatim roots. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/paths.rs::join_path_preserves_native_join_for_ordinary_paths` |
//! | A suggestion has the fewest edits, ignoring case, and is the first of equals. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/spelling.rs::picks_the_fewest_edits_and_the_first_of_equals` |
//! | Primitive patterns have a preview window from Java 23 through Java 27. | a pure data structure or algorithm | REQ-6224 | `tests/crates/vlie-core-tests/tests/versions.rs::primitive_patterns_preview_window` |
//! | Piped process input, captured streams, failing exits and inherited environment overrides and removals agree across native and scripted adapters. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::piped_process_contract_holds_for_mock_and_os_adapter` |
//! | Sparse file identity storage retains one physical value per source and every view resolves to that value. | a pure data structure or algorithm | REQ-1086 | `tests/file_identity.rs::sparse_file_table_has_four_physical_slots_and_views_share_the_primary_slot` |
//! | File tables cloned for temporary revisions share identity allocation but retain independent physical values. | a pure data structure or algorithm | REQ-8253 | `tests/file_identity.rs::file_table_clones_share_allocation_but_keep_their_own_physical_values` |
//! | Live allocation issues the maximum identity once and refuses allocation at the reserved boundary. | an error path that no source file can reach | REQ-8253 | `tests/file_identity.rs::allocator_issues_max_once_and_panics_at_reserved_boundary` |
//! | A new live allocator refuses a reserved starting identity. | an error path that no source file can reach | REQ-8253 | `tests/file_identity.rs::allocator_rejects_reserved_initial_id` |
//! | A runtime image hashes all its bytes despite a ZIP-like footer. | pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-core-tests/tests/file_identity.rs::runtime_image_hash_includes_bytes_before_a_zip_like_tail` |
//! | ZIP64 locator archives hash as whole files even with small legacy fields. | pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-core-tests/tests/file_identity.rs::zip64_locator_requires_a_whole_file_hash_even_with_small_legacy_fields` |
//! | Valid dense and bounded sparse snapshot namespaces pass validation. | a pure data structure or algorithm | REQ-8253 | `tests/crates/vlie-core-tests/tests/snapshot_namespace.rs::valid_dense_and_sparse_snapshot_namespaces_succeed` |
//! | Reserved, out-of-range, overly sparse, duplicate, and excess snapshot IDs are rejected. | an error path that no source file can reach | REQ-8253 | `tests/crates/vlie-core-tests/tests/snapshot_namespace.rs::snapshot_namespace_rejects_reserved_out_of_range_sparse_duplicate_and_excess_ids` |
//! | Every default named import is in the order its binary search needs. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/kmp.rs::every_default_named_import_is_found` |
//! | A Kotlin release suffix leaves its language version, and a number no release has gives none. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/versions.rs::a_kotlin_release_suffix_leaves_its_language_version` |
//! | A signed Kotlin version is malformed. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/versions.rs::a_signed_kotlin_version_is_malformed` |
//! | A named language feature switch beats an opt-in flag in either order. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/kotlin_features.rs::a_named_switch_beats_an_opt_in_flag_in_either_order` |
//! | `-progressive` leaves off a change that kotlinc keeps out of it. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/kotlin_features.rs::progressive_leaves_the_flexible_type_argument_change_off` |
//! | `-Xintrinsic-const-evaluation` opts in to its feature. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/kotlin_features.rs::the_intrinsic_const_evaluation_flag_opts_in` |
//! | An annotation kotlinc never reads is ignored under every option. | configuration, project-model or command-line parsing | REQ-9721 | `tests/crates/vlie-core-tests/tests/java_nullability.rs::an_annotation_kotlinc_never_reads_stays_ignored_under_every_option` |
//! | A content hash reads back from 32 hexadecimal digits and from no other text. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/file_identity.rs::a_hash_reads_back_from_hexadecimal_digits_alone` |
//! | A change time out of a clock's range never settles. | an error path that no source file can reach | REQ-3108 | `tests/crates/vlie-core-tests/tests/file_stamp_settling.rs::a_change_time_out_of_range_never_settles` |
//! | User roots are absolute. | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-core-tests/tests/user_config_paths.rs::user_config_dir_ignores_empty_and_relative_values` |
//! | A charset answers to its canonical name and its aliases in any case. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/java_charset.rs::a_charset_answers_to_its_canonical_name_and_its_aliases_in_any_case` |
//! | No charset name belongs to two charsets. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/java_charset.rs::no_name_belongs_to_two_charsets` |
//! | An import setting reads its own words alone. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/settings.rs::an_import_setting_reads_its_own_words_alone` |
//! | Unset lint, analysis, and script settings use the documented shared defaults. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/settings.rs::shared_defaults_match_the_configuration_contract` |
//! | Unset import, indentation, and refactoring settings use the documented defaults. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/settings.rs::an_unset_setting_has_the_documented_default` |
//! | A pool sizes a memo for its workers and leaves a declared size alone. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/settings.rs::a_pool_sizes_a_memo_for_its_workers_and_leaves_a_declared_size_alone` |
//! | Generated source directories match complete path components. | a pure data structure or algorithm | REQ-7423 | `tests/crates/vlie-core-tests/tests/generated.rs::matches_whole_components_only` |
//! | A directory can contain generated source only when it leads to a recognized generated directory. | a pure data structure or algorithm | REQ-7423 | `tests/crates/vlie-core-tests/tests/generated.rs::a_directory_leads_to_a_generated_one_by_whole_names` |
//! | Source extensions select the supported JVM language or unknown. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/language.rs::language_from_extension_maps_jvm_extensions_and_unknown` |
//! | A Java module descriptor requires the exact final path component. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/language.rs::a_module_descriptor_is_the_last_segment_of_its_path` |
//! | Undecodable bytes render as uppercase hexadecimal pairs in order. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/undecodable.rs::hex_keeps_leading_zeros_and_the_order_of_the_bytes` |
//! | An absolute XDG cache home takes precedence on every platform. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/cache_path_platforms.rs::xdg_cache_home_wins_on_every_platform` |
//! | Java feature gates preserve their documented final releases. | a pure data structure or algorithm | REQ-6224 | `tests/crates/vlie-core-tests/tests/version.rs::feature_table_keeps_the_existing_gates` |
//! | An unknown or malformed charset name is rejected. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/java_charset.rs::a_name_that_only_resembles_a_charset_names_none` |
//! | Only a JVM target imports the Java packages by default. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/kmp.rs::only_a_jvm_target_imports_the_java_packages_by_default` |
//! | A child process gets the directory and the environment of its request. | an error path that no source file can reach | — | `tests/crates/vlie-core-tests/tests/process.rs::a_child_gets_the_directory_and_the_environment_of_its_request` |
//! | A type record has one normal form in every component. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/type_record.rs::a_type_is_normalized_in_every_component` |
//! | The byte offset and the UTF-16 offset of a character lead to one position. | a property over generated input | — | `tests/crates/vlie-core-tests/tests/type_record.rs::prop_byte_and_utf16_offsets_of_a_character_agree` |
//! | Any UTF-16 units survive modified UTF-8 and a cut. | a property over generated input | — | `tests/crates/vlie-core-tests/tests/jvm_string.rs::prop_any_units_survive_modified_utf8_and_a_cut` |
//! | An archive is identified by its central directory. | a pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-core-tests/tests/file_identity.rs::an_archive_is_identified_by_its_central_directory` |
//! | An archive that changes while it is hashed has no hash. | an error path that no source file can reach | REQ-3108 | `tests/crates/vlie-core-tests/tests/file_identity.rs::an_archive_that_changes_while_it_is_hashed_has_no_hash` |
//! | A canonical target follows links and refuses a dangling one. | an error path that no source file can reach | — | `tests/crates/vlie-core-tests/tests/paths.rs::a_canonical_target_follows_links_and_refuses_a_dangling_one` |
//! | Canonical targets preserve link resolution errors. | an error path that no source file can reach | — | `tests/crates/vlie-core-tests/tests/paths.rs::a_canonical_target_preserves_link_resolution_errors` |
//! | A malformed nullability option changes nothing. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/java_nullability.rs::a_malformed_option_changes_nothing` |
//! | The defaults of a scope are decided for each position alone. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/java_nullability.rs::defaults_are_decided_for_each_position_alone` |
//! | Each opt-in flag enables its own Kotlin feature alone. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/kotlin_features.rs::each_opt_in_flag_enables_its_own_feature_alone` |
//! | A kotlinc argument takes its value after `=` or from the next word. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/kotlinc_args.rs::a_value_stands_after_an_equals_sign_or_in_the_next_word` |
//! | The last setting of a kotlinc switch counts, and `=false` turns it off. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/kotlin_features.rs::an_opt_in_flag_is_a_switch_whose_last_setting_counts` |
//! | A kotlinc change holds from its own release on. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/kotlinc_changes.rs::each_change_holds_from_its_own_release` |
//! | A Java feature is a preview up to the release that finalizes it. | a pure data structure or algorithm | — | `tests/crates/vlie-core-tests/tests/versions.rs::every_feature_is_a_preview_up_to_its_release` |
//! | Each javac option with a separate argument takes the next word. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-core-tests/tests/javac_args.rs::every_option_with_a_separate_argument_takes_the_next_word` |
//!
//! The user directories are read from the process environment by thin
//! wrappers, whose rules the tests of the injected environment cover. The
//! branches for Windows paths run in the Windows job of CI, because their
//! rules are those of the standard library on that system.

pub mod config_defaults;
mod file_id;
mod generated;
mod import_order;
mod indent;
mod java_charset;
mod java_ident;
mod java_nullability;
mod javac_args;
mod jvm_string;
mod kmp;
mod kotlin_features;
mod kotlinc_args;
mod kotlinc_changes;
mod language;
/// Path resolution.
pub mod path;
pub mod process;
mod spelling;
#[cfg(feature = "serde")]
pub mod type_record;
mod undecodable;
mod user_config_path;
mod version;

pub use file_id::{
    ContentHash, FileId, FileIdAllocator, FileStamp, FileTable, SERVICE_DESCRIPTOR_PREFIX,
    SnapshotIdentityError, SnapshotIdentityNamespace, classpath_service_name,
};
pub use generated::{GENERATED_SOURCE_DIRS, is_generated_source_path, may_hold_generated_source};
pub use import_order::{AliasImports, StaticImports};
pub use indent::IndentStyle;
pub use java_charset::java_charset;
pub use java_ident::{
    is_java_identifier_chars as is_java_identifier, is_java_identifier_chars,
    is_java_identifier_ignorable, is_java_identifier_part, is_java_identifier_start,
};
pub use java_nullability::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, JavaNullness,
    JavaQualifier, JavaScopeDefault, JavaScopeDefaults, JavaTypePosition, JavaTypePositions,
    is_java_scope_default_fqn, is_mutability_annotation_fqn, java_nullness_annotation,
};
pub use javac_args::javac_option_takes_value;
pub use jvm_string::JvmString;
pub use kmp::{
    KOTLIN_DEFAULT_NAMED_IMPORTS, KmpMetadataVisibility, TargetPlatform,
    kotlin_default_named_import,
};
pub use kotlin_features::{KOTLIN_FEATURES, KotlinFeature, KotlinFeatureKind, KotlinFeatures};
pub use kotlinc_args::{KotlincArgument, kotlinc_arguments};
pub use kotlinc_changes::{KotlinCompilerVersion, KotlincChange};
pub use language::{Language, is_java_module_info_path};
pub use path::{
    Backslash, Platform, RootSpelling, below_logical_root, canonical_target,
    configured_user_cache_dir, join_path, logical_path, path_from_bytes, path_from_logical,
    replace_root, repo_group_cache_dir, require_under, user_cache_dir,
};
pub use process::{OsProcessRunner, ProcessOutput, ProcessRequest, ProcessRunner};
pub use spelling::closest_name;
pub use undecodable::{Undecodable, UndecodableSequence};
pub use user_config_path::{user_config_dir, user_config_dir_in};
pub use version::{
    FeatureStatus, JAVA_FEATURES, JavaFeature, JavaFeatureRow, JavaVersion, KotlinVersion,
    ParseKotlinVersionError, TargetVersions, parse_jdk_release_feature_version,
};

/// What each crate's `set_memo_capacity` sizes its LRU-bounded queries for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MemoBudget {
    /// A pool of `threads` workers, `scale` times wider. A query whose size
    /// equals its declared `lru` is left alone, because setting a capacity
    /// costs allocations even at the declared size.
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
    /// it sweeps. The value is 1 because Salsa reads a capacity of 0 as
    /// unbounded.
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

fn memo_capacity(base: usize, threads: usize, per_worker: usize, scale: usize) -> Option<usize> {
    let capacity = base
        .max(threads.saturating_mul(per_worker))
        .saturating_mul(scale.max(1));
    (capacity != base).then_some(capacity)
}
