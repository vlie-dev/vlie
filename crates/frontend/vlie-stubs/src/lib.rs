// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode stubs crate: parses `.class` files into `ClassStub` structs.
//!
//! This crate provides the ability to parse JVM bytecode files (.class) from JARs
//! into structured data suitable for use in language server operations like
//! completion, navigation, and type resolution.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Source-set keys retain the actual archive index and distinguish equal but separate indexes. | pure data structure or algorithm | REQ-3108 | `queries::tests::source_set_keys_keep_their_archive_index_alive_and_distinct` |
//! | Invalid pool links report the earliest entry across dependency levels. | bytecode decoding | REQ-8662 | `class_parser::tests::entries_that_name_each_other_are_refused_before_they_are_linked` |
//! | Enclosing methods require valid name and descriptor text. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_validates_enclosing_method_text` |
//! | Bootstrap attribute scans have a work limit. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_bounds_bootstrap_attribute_scans` |
//! | Descriptor expansion counts types independently of name length. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_charges_descriptor_types_once_per_parameter` |
//! | Repeated metadata links cannot duplicate method annotations. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_links_each_annotated_method_once` |
//! | Substring projections charge their full input. | bytecode decoding | REQ-3103 | `kotlin_metadata::tests::metadata_substring_budget_counts_the_source` |
//! | A member budget failure propagates to the container. | bytecode decoding | REQ-3103 | `kotlin_proto::tests::metadata_member_budget_exhaustion_fails_the_container` |
//! | Overload lookup reuses parsed descriptors. | bytecode decoding | REQ-3102 | `kotlin_metadata::tests::metadata_overloads_parse_descriptors_once` |
//! | Discarded annotations belong to a single declaration. | bytecode decoding | REQ-3102 | `kotlin_metadata::tests::metadata_discarded_annotations_are_linked_once` |
//! | Generated files use their individual digests. | bytecode decoding | REQ-3108 | `queries::tests::generated_class_hash_skips_directory_snapshot_and_caches_the_stub` |
//! | Stale directory probes share verification without cache admission. | bytecode decoding | REQ-3108 | `queries::tests::stale_directory_reads_verify_one_tree_without_publishing` |
//! | Runtime images bypass archive module and service scans. | bytecode decoding | REQ-3108 | `queries::tests::runtime_images_skip_zip_metadata_reads` |
//! | A verified negative module answer is reusable. | bytecode decoding | REQ-3110 | `queries::tests::proven_absent_module_uses_one_archive_read` |
//! | An unreadable archive or class adds no wildcard dependencies. | bytecode decoding | REQ-3108 | `queries::tests::unreadable_inputs_do_not_invent_external_references` |
//! | A stale session reuses the observed image. | bytecode decoding | REQ-3108 | `jimage::tests::stale_image_request_reuses_the_observed_image` |
//! | A long or double occupies two pool slots. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_requires_both_slots_of_a_long_or_double` |
//! | Shared text consumes the expansion budget on each use. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_bounds_repeated_text_before_annotation_decoding` |
//! | Annotation depth and nested attributes are bounded. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_bounds_annotation_recursion_and_nested_attributes` |
//! | JVM class names preserve method descriptor boundaries. | bytecode decoding | REQ-8663 | `class_parser::tests::class_read_guard_preserves_jvm_class_names_in_method_descriptors` |
//! | A signature is valid only in its grammar position. | bytecode decoding | REQ-8663 | `signature::tests::class_read_guard_rejects_malformed_signature_positions` |
//! | Repeated class entries name one text slot. | pure data structure or algorithm | — | `class_references::tests::class_read_guard_hashes_each_referenced_text_slot_once` |
//! | An incomplete bundle yields no partial pairs. | bytecode decoding | REQ-3100 | `class_parser::tests::incomplete_bundle_instructions_do_not_supply_partial_pairs` |
//! | Loaded strings follow the bytecode instructions. | bytecode decoding | REQ-3100 | `class_parser::tests::loaded_strings_follow_the_instructions` |
//! | Reserved parameter flags and malformed text recover together. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_combines_flag_and_text_recovery` |
//! | A restored ZIP64 rewrite cannot change the directory being parsed. | bytecode decoding | REQ-3108 | `jar::tests::zip64_identity_survives_a_restored_rewrite_during_parsing` |
//! | A restored ZIP rewrite cannot change the directory being parsed. | bytecode decoding | REQ-3108 | `jar::tests::zip_identity_survives_a_restored_rewrite_during_parsing` |
//! | Filename versions follow javac boundaries. | bytecode decoding | REQ-3110 | `automatic_module::tests::module_identity_uses_javac_filename_version_boundaries` |
//! | A module requires a readable archive and descriptor. | bytecode decoding | REQ-3110 | `automatic_module::tests::module_identity_requires_a_readable_archive_and_descriptor` |
//! | An invalid manifest name precludes filename fallback. | bytecode decoding | REQ-3110 | `automatic_module::tests::module_identity_rejects_invalid_manifest_names_without_filename_fallback` |
//! | The release selects a unique descriptor matching its module directory. | bytecode decoding | REQ-3108 | `jdk_modules::tests::module_identity_matches_the_unique_release_directory` |
//! | Component lookup ignores unrelated local headers. | bytecode decoding | REQ-3103 | `klib::tests::metadata_components_ignore_unrelated_local_headers` |
//! | Only direct fragment entries count. | bytecode decoding | REQ-3103 | `klib::tests::metadata_fragments_require_direct_children` |
//! | Qualified names require valid parent indices. | bytecode decoding | REQ-3103 | `kotlin_builtins::tests::metadata_qualified_names_require_valid_parent_indices` |
//! | Qualified names share resolved prefixes. | bytecode decoding | REQ-3103 | `kotlin_builtins::tests::metadata_shared_qualified_names_resolve_once` |
//! | Variant selection respects target boundaries. | bytecode decoding | REQ-3103 | `kotlin_project_structure::tests::metadata_feature_selection_compares_only_proper_target_prefixes` |
//! | An unreadable project structure differs from an absent one. | bytecode decoding | REQ-3103 | `kotlin_project_structure::tests::metadata_read_distinguishes_an_unreadable_structure_from_absence` |
//! | Invalid package and part names invalidate a module mapping. | bytecode decoding | REQ-3103 | `kotlin_module::tests::metadata_module_rejects_malformed_package_and_part_names` |
//! | Nested scopes share inherited tables. | bytecode decoding | REQ-3103 | `kotlin_proto::tests::metadata_nested_scopes_share_inherited_tables` |
//! | Wire field numbers must be in range. | bytecode decoding | REQ-3103 | `kotlin_proto::tests::metadata_rejects_out_of_range_field_numbers` |
//! | Generic arrays box elements and fields cannot be void. | bytecode decoding | REQ-3103 | `kotlin_proto::tests::metadata_uses_reference_array_elements_and_nonvoid_fields` |
//! | Repeated type messages share a byte limit. | bytecode decoding | REQ-3103 | `kotlin_proto::tests::metadata_repeated_type_messages_have_a_byte_limit` |
//! | Wire field counts are bounded. | bytecode decoding | REQ-3103 | `kotlin_proto::tests::metadata_field_counts_are_bounded` |
//! | Repeated JVM names share storage. | bytecode decoding | REQ-3102 | `kotlin_metadata::tests::metadata_repeated_jvm_names_share_storage` |
//! | Substring offsets count UTF-16 code units. | bytecode decoding | REQ-3102 | `kotlin_metadata::tests::metadata_substrings_count_utf16_code_units` |
//! | A unique arity match retains the structural descriptor. | bytecode decoding | REQ-3102 | `kotlin_metadata::tests::metadata_unique_arity_records_the_structural_signature` |
//! | A scheduled prefetch uses only admitted shared background workers. | concurrency or cancellation | REQ-3121 | `prefetch::tests::shared_prefetch_uses_only_admitted_workers` |
//! | Deprecated synthetic Kotlin declarations retain their versioned annotation facts. | pure data structure or algorithm | REQ-3102 | `kotlin_metadata::tests::discarded_deprecated_method_keeps_versioned_kotlin_annotations` |
//! | Ambiguous arity matching retains structural candidates without claiming any. | pure data structure or algorithm | REQ-3102 | `kotlin_metadata::tests::ambiguous_arity_claims_nothing` |
//! | Ambiguous relocation retains only the structural candidates matching the descriptor. | pure data structure or algorithm | REQ-3102 | `kotlin_metadata::relocation_tests::ambiguous_relocation_keeps_only_matching_candidates` |
//! | Ambiguous facade declarations retain their structural methods in the package name index. | pure data structure or algorithm | REQ-3102 | `library_callables::tests::ambiguous_facade_methods_stay_visible_in_index` |
//! | GC clears both stub memo generations and preserves concurrent decode locks. | concurrency or cancellation | — | `stub_memo::tests::stub_memo_compaction_preserves_flights_and_clears_both_generations` |
//! | A symbol index build stores its index and no class stub; a lookup stores the stub it asks for. | pure data structure or algorithm | REQ-8624 | `queries::tests::a_symbol_index_build_stores_no_stub_until_a_lookup_asks_for_it` |
//! | The stub memo remembers that a stub was stored across its generations. | pure data structure or algorithm | REQ-8624 | `stub_memo::tests::a_stored_stub_stays_stored` |
//! | A malformed class entry retains its binary name and parse failure while its healthy sibling loads. | bytecode decoding | REQ-6042 | `tests/it/jar_integration.rs::corrupt_class_entry_retains_its_name_and_healthy_sibling` |
//! | Class entry paths retain the binary name across archive formats. | bytecode decoding | REQ-6040 | `queries::tests::archive_entry_binary_names_preserve_class_identity` |
//! | Class directories require a readable module descriptor within the entry size limit. | bytecode decoding | REQ-6928 | `automatic_module::tests::a_class_directory_is_a_module_only_with_a_descriptor` |
//! | The stub and archive index formats match their versioned wire snapshot. | pure data structure or algorithm | REQ-3526 | `disk_cache::tests::wire_snapshot` |
//! | A cached archive index locates a stub with all class, member and parameter annotations intact. | pure data structure or algorithm | REQ-3526 | `disk_cache::tests::an_archive_index_locates_the_complete_annotated_stub` |
//! | Unreadable stubs retain their failure kind and reason in the persistent cache. | pure data structure or algorithm | REQ-3526 | `disk_cache::tests::unreadable_class_stubs_round_trip` |
//! | A class file whose annotation values or attributes nest too deep is refused before the class reader recurses. | error path that no source file can reach | REQ-9442 | `tests/it/class_reader_properties.rs::a_deeply_nested_attribute_is_refused` |
//! | A mutated real class file is read or refused without a panic. | error path that no source file can reach | REQ-9441 | `tests/it/class_reader_properties.rs::reader_never_panics_on_a_mutated_real_class` |
//! | A mutated Kotlin module file is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/it/kotlin_reader_properties.rs::a_mutated_module_file_never_panics` |
//! | A mutated Kotlin builtins resource is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/it/kotlin_reader_properties.rs::a_mutated_builtins_resource_never_panics` |
//! | A mutated klib fragment is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/it/kotlin_reader_properties.rs::a_mutated_klib_fragment_never_panics` |
//! | A mutated Kotlin source structure document is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/it/kotlin_reader_properties.rs::a_mutated_structure_document_never_panics` |
//! | A mutated archive is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/it/kotlin_reader_properties.rs::a_mutated_archive_never_panics` |
//! | A damaged runtime image reads or fails without a panic. | error path that no source file can reach | REQ-9470 | `tests/it/jimage.rs::a_damaged_image_reads_or_fails` |
//! | A signature nested deeper than the limit, or with over 255 array dimensions, is malformed. | error path that no source file can reach | REQ-9442 | `signature::tests::a_deeply_nested_signature_is_malformed` |
//! | An opened archive's module name comes from its own manifest. | bytecode decoding | REQ-3108 | `automatic_module::tests::opened_archive_uses_its_own_manifest_after_path_replacement` |
//! | A manifest recognizes main-section attributes regardless of ASCII case. | bytecode decoding | — | `automatic_module::tests::manifest_attributes_use_the_main_section_and_ignore_ascii_case` |
//! | A versioned module descriptor is eligible only in the archive's multi-release view. | bytecode decoding | — | `automatic_module::tests::versioned_module_descriptors_require_manifest_opt_in_and_release` |
//! | Indexing class names does not open unrelated ZIP local headers. | bytecode decoding | — | `jar::tests::class_index_does_not_open_unrelated_zip_entries` |
//! | Release views of one open signature archive keep their own class sets. | bytecode decoding | REQ-7931 | `jar::tests::ct_sym_release_views_share_one_open_archive` |
//! | A missing first class still exposes an archive replacement before cache admission. | bytecode decoding | REQ-3108 | `queries::tests::replacement_bytes_never_fill_the_stub_cache_for_the_old_archive` |
//! | Partial module descriptor lists are never admitted to the shared cache. | bytecode decoding | REQ-9779 | `jdk_modules::tests::incomplete_ct_sym_descriptor_list_is_not_cached` |
//! | A Kotlin metadata presence result is specific to one release view of an archive. | pure data structure or algorithm | REQ-3108 | `queries::tests::kotlin_presence_in_a_multi_release_jar_is_keyed_by_release` |
//! | Failed indexes remain transient while the warning is shared per path and caller context. | error path that no source file can reach | REQ-3108 | `queries::tests::transient_index_failures_share_the_warning_for_one_path` |
//! | Service descriptor changes select a new class-directory identity, including restored-mtime replacement. | incremental recomputation | REQ-3108 | `queries::class_directory::directory_service_changes_select_a_new_jar_identity` |
//! | Invalid part references invalidate a module mapping. | bytecode decoding | REQ-3103 | `kotlin_module::tests::invalid_kotlin_module_part_references_are_rejected` |
//! | Relocated parts reuse the final package index. | bytecode decoding | REQ-3103 | `kotlin_module::tests::relocated_parts_reuse_the_last_package_id` |
//! | One malformed Kotlin module file leaves the archive's class scanning open. | bytecode decoding | REQ-3103 | `jar::tests::a_malformed_module_mapping_requires_class_scanning` |
//! | Expanded names share a budget across module files. | pure data structure or algorithm | REQ-3103 | `kotlin_module::tests::expanded_module_names_share_a_budget_across_files` |
//! | Merged module parts keep first occurrence order. | pure data structure or algorithm | REQ-3103 | `kotlin_module::tests::module_merge_keeps_first_occurrence_order` |
//! | Explicit unknown qualifiers retain provenance under defaults. | bytecode decoding | REQ-3101 | `nullability::tests::nullness_unspecified_keeps_its_provenance_under_a_parameter_default` |
//! | Image reads reject changes even without a reliable stamp. | bytecode decoding | REQ-3108 | `jimage::tests::untrusted_stamp_cannot_admit_changed_resource_bytes` |
//! | Unhashed opens require current content. | bytecode decoding | REQ-3108 | `jimage::tests::untrusted_stamp_with_no_expected_hash_observes_current_image` |
//! | Verified image reads can cross block boundaries. | bytecode decoding | REQ-3108 | `jimage::tests::verified_image_ranges_cross_block_boundaries` |
//! | JImage rejects count mismatches and duplicate resource names. | bytecode decoding | REQ-6036 | `jimage::tests::image_rejects_resource_count_disagreement_and_duplicate_names` |
//! | Vacated workers count against the cap until completion. | concurrency or cancellation | REQ-3121 | `prefetch::tests::replacement_does_not_stack_workers_that_have_vacated_but_not_exited` |
//! | A saturated joiner runs its own prefetch and checks cancellation between archives. | concurrency or cancellation | REQ-3121 | `prefetch::tests::a_scheduler_worker_can_join_when_its_other_workers_are_occupied` |
//! | A runtime join avoids blocking receives. | concurrency or cancellation | REQ-3121 | `prefetch::tests::joining_shared_prefetch_in_runtime_context_does_not_panic` |
//! | A stopped join abandons unclaimed archives. | concurrency or cancellation | REQ-3121 | `prefetch::tests::a_stopped_join_abandons_its_unclaimed_queue` |
//! | Repair finds the directory despite prefixes and misleading comments. | bytecode decoding | REQ-3108 | `jar::tests::unicode_path_repair_handles_prefixes_and_zip_like_comment_bytes` |
//! | Duplicate ZIP names select the last entry. | bytecode decoding | REQ-3108 | `jar::tests::duplicate_zip_entries_serve_the_last_class_once` |
//! | Manifest class-path references name decoded local paths. | configuration, project-model or command-line parsing | REQ-6966 | `jar::tests::manifest_class_path_decodes_local_uri_references` |
//! | Only a valid module class header can declare a module. | bytecode decoding | REQ-3108 | `jdk_modules::descriptor::tests::only_a_single_module_attribute_of_module_info_defines_a_descriptor` |
//! | Expanded descriptor names share a limit. | bytecode decoding | REQ-3108 | `jdk_modules::descriptor::tests::repeated_pool_names_cannot_expand_a_module_descriptor_without_bound` |
//! | Library cache leases keep the shared store open for readers and retire it when dropped. | concurrency or cancellation | REQ-6214 | `disk_cache::tests::library_cache_lease_retires_when_dropped_and_reopens_cleanly` |
//! | Delayed queued publishers keep retired archive stubs rejected and prune markers on commit. | concurrency or cancellation | REQ-1155 | `cache_writer::tests::delayed_queued_stub_stays_retired_and_prunes_marker_on_commit` |
//! | A stale `JarId` lookup after archive retirement and marker pruning stores nothing under the old hash. | concurrency or cancellation | REQ-1155, REQ-3108 | `queries::tests::stale_jar_id_lookup_after_retirement_and_pruning_stores_nothing_under_old_hash` |
//! | Prefetch holds a library cache lease only while workers are active and releases it on cancel or unwind. | concurrency or cancellation | REQ-3121 | `prefetch::tests::prefetch_holds_library_cache_lease_while_active_and_releases_on_cancel_and_unwind` |
//! | A class directory without a hash is read by each database. | configuration, project-model or command-line parsing | REQ-3108 | `queries::class_directory::a_class_directory_without_a_hash_is_not_remembered` |
//! | Annotations that state no nullability leave the class's default in force. | bytecode decoding | — | `nullability::tests::annotations_that_come_to_no_nullability_leave_the_default` |
//! | A class's parameter default yields to a stricter default of the same class. | bytecode decoding | — | `nullability::tests::a_parameter_default_yields_to_a_stricter_one_of_its_class` |

#[cfg(test)]
use vlie_test_support as _;

mod automatic_module;
mod cache_lifecycle;
mod cache_writer;
mod class_parser;
mod class_references;
mod class_stub;
mod disk_cache;
mod jar;
mod jdk;
mod jdk_modules;
mod jimage;
mod klib;
mod kotlin_builtins;
mod kotlin_metadata;
pub mod kotlin_model;
mod kotlin_module;
mod kotlin_names;
mod kotlin_project_structure;
mod kotlin_proto;
mod kotlin_stdlib;
mod library_callables;
mod library_symbols;
mod nullability;
mod prefetch;
mod proprietary;
mod queries;
mod signature;
mod stub_memo;
mod symbol_cache;
mod timing;
mod verified;

/// Core data model for bytecode stubs.
pub use class_stub::{
    AnnotationEnumConstant, ArrayParamElement, ClassKind, ClassStub, ConstantValue, Deprecation,
    FqName, InvocationKind, JavaTypeAnnotation, KotlinClassInfo, KotlinClassKind, KotlinValueParam,
    MemberKind, MemberNullability, MemberSignature, MemberStub, Modality, Nullability, PreviewApi,
    ProcessorSupport, ReadNotes, RequiresIdentity, TypeArg, TypeParam, TypeRef, UnreadableClass,
    Visibility, is_signature_polymorphic,
};

/// The outside classes an archive's class files name.
pub use class_references::{ClassReferences, top_level_class_key};

/// The Kotlin declaration model decoded from metadata, and the Kotlin
/// library formats read for it.
pub use klib::{CompositeArchive, KlibContents, is_klib_path, read_klib};
pub use kotlin_builtins::{
    erased_type_argument as kotlin_metadata_stub_type_argument,
    erased_type_ref as kotlin_metadata_stub_type_ref,
};
pub use kotlin_model::{
    KotlinClassifier, KotlinEffectKind, KotlinInvocationKind, KotlinMemberInfo, KotlinModifiers,
    KotlinPropertyRole, KotlinType, KotlinTypeAlias, KotlinTypeParameter, KotlinTypeProjection,
    KotlinVariance, KotlinVisibility,
};
pub use kotlin_module::{KotlinModuleMapping, KotlinPackagePart, parse_kotlin_module};
pub use kotlin_names::{kotlin_inherited_name, kotlin_mapped_name, receiver_key};
pub use kotlin_project_structure::{
    PROJECT_STRUCTURE_ENTRY, PlatformResolution, ProjectStructure, ProjectStructureError,
};

/// JAR reading and class indexing.
pub use jar::{
    JarBytes, JarClassIndex, JarReader, is_ct_sym_path, is_multi_release_jar,
    is_multi_release_jar_file, manifest_class_path, manifest_class_path_from_file, open_archive,
    open_archive_file,
};
pub use nullability::is_explicitly_unspecified;
pub use prefetch::{Prefetch, prefetch_archives};
pub use proprietary::jdk_proprietary_packages;
pub use queries::{has_kotlin_metadata, jdk_has_class_at, jdk_release_view};

/// Accounting for time spent lazily decoding the classpath into stubs.
pub use timing::stub_decode_elapsed;

/// The module a JAR is, and the automatic module name of a plain
/// (non-modular) JAR, read from the file outside any database.
pub use automatic_module::{
    JarModule, automatic_module_name, declared_module as declared_archive_module,
    jar_module as archive_module,
};

/// JDK detection and access.
pub use jdk::{
    JdkError, JdkSearch, JdkSource, archive_version_fingerprint, check_jdk_readable, detect_jdk,
    detect_jdk_with_runner, inspect_jdk, java_home_macos, jdk_at, jdk_boot_companion_jars,
    jdk_jar_entry, list_jdk_classes, list_jdk_entries, read_jdk_class,
};

/// The JDK's module descriptors.
pub use jdk_modules::{
    ModuleDescriptor, ModuleExports, ModuleOpens, ModuleProvides, ModuleRequires,
    jdk_module_archive_for_file, jdk_module_archive_for_platform, jdk_module_archive_for_release,
    jdk_module_descriptors_for_archive, jdk_module_descriptors_for_file,
    jdk_module_descriptors_for_release, module_descriptor_from_class_bytes,
};

/// Kotlin standard-library JAR detection.
pub use jimage::JImageError;
pub use kotlin_stdlib::{
    StdlibAvailability, detect_kotlin_stdlib, inspect_kotlin_stdlib, open_kotlin_stdlib,
};

/// Salsa tracked queries for bytecode stubs.
pub use library_callables::{ANY_RECEIVER, LibraryCallable, LibraryCallableKind, LibraryCallables};
pub use library_symbols::{
    LibraryClassName, LibrarySymbolEntry, LibrarySymbolIndex, LibrarySymbolKind, library_class_name,
};
pub use queries::{
    ClassLocation, IndexBuilds, MergedClassIndex, archive_service_providers, classpath_class_index,
    classpath_class_references, classpath_jar_indexes, index_builds, jar_callable_index,
    jar_class_index, jar_class_references, jar_module, jar_module_name, jar_services,
    jar_symbol_index, lookup_class_stub, service_providers, set_memo_capacity,
};
pub use stub_memo::{clear_stub_memo, evict_cold_stub_archives, stub_memo_size};

/// Disk cache for parsed stubs.
pub use cache_writer::{drain_stub_cache, flush_stub_cache};
pub use disk_cache::{
    CacheError, LibraryCacheLease, clear_library_cache, compact_library_cache, default_cache_dir,
    invalidate_stale_cache, library_cache_status, open_stub_cache, open_stub_cache_at,
    record_archives,
};

/// Error type for stub parsing failures.
pub use class_parser::ParseError;

/// Parse a `.class` file from raw bytes into a `ClassStub`.
pub fn parse_class_from_bytes(bytes: &[u8]) -> Result<ClassStub, ParseError> {
    class_parser::parse_class_from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nullability_defaults() {
        assert_eq!(Nullability::default(), Nullability::Unknown);
        assert_eq!(MemberNullability::default(), MemberNullability::Unknown);
    }

    #[test]
    fn class_kind_default() {
        assert_eq!(ClassKind::default(), ClassKind::Class);
    }

    #[test]
    fn visibility_order() {
        assert!(Visibility::Public < Visibility::Protected);
        assert!(Visibility::Protected < Visibility::Package);
        assert!(Visibility::Package < Visibility::Private);
    }
}
