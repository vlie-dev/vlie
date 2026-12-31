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
//! | Library cache leases keep the shared store open for readers and retire it when dropped. | concurrency or cancellation | REQ-6214 | `disk_cache::tests::library_cache_lease_retires_when_dropped_and_reopens_cleanly` |
//! | Delayed queued publishers keep retired archive stubs rejected and prune markers on commit. | concurrency or cancellation | REQ-1155 | `cache_writer::tests::delayed_queued_stub_stays_retired_and_prunes_marker_on_commit` |
//! | A stale `JarId` lookup after archive retirement and marker pruning stores nothing under the old hash. | concurrency or cancellation | REQ-1155, REQ-3108 | `queries::tests::stale_jar_id_lookup_after_retirement_and_pruning_stores_nothing_under_old_hash` |
//! | Prefetch holds a library cache lease only while workers are active and releases it on cancel or unwind. | concurrency or cancellation | REQ-3121 | `prefetch::tests::prefetch_holds_library_cache_lease_while_active_and_releases_on_cancel_and_unwind` |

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

/// Core data model for bytecode stubs.
pub use class_stub::{
    AnnotationEnumConstant, ArrayParamElement, ClassKind, ClassStub, ConstantValue, Deprecation,
    FqName, InvocationKind, JavaNullabilityAnnotation, KotlinClassInfo, KotlinClassKind,
    KotlinValueParam, MemberKind, MemberNullability, MemberSignature, MemberStub, Modality,
    Nullability, PreviewApi, ProcessorSupport, ReadNotes, RequiresIdentity, TypeArg, TypeKind,
    TypeParam, TypeRef, UnreadableClass, Visibility, is_signature_polymorphic,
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
pub use nullability::is_null_unmarked_fqn;
pub use prefetch::{Prefetch, prefetch_archives};
pub use proprietary::jdk_proprietary_packages;
pub use queries::{has_kotlin_metadata, jdk_has_class_at, jdk_release_view};

/// Accounting for time spent lazily decoding the classpath into stubs.
pub use timing::{reset_stub_decode_elapsed, stub_decode_elapsed};

/// The module a JAR is, and the automatic module name of a plain
/// (non-modular) JAR, read from the file outside any database.
pub use automatic_module::{
    JarModule, automatic_module_name, declared_module as declared_archive_module,
    jar_module as archive_module,
};

/// JDK detection and access.
pub use jdk::{
    JdkError, JdkSearch, JdkSource, archive_version_fingerprint, check_jdk_readable, detect_jdk,
    inspect_jdk, jdk_at, jdk_boot_companion_jars, jdk_jar_entry, list_jdk_classes,
    list_jdk_entries, read_jdk_class,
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
pub use kotlin_stdlib::{StdlibAvailability, detect_kotlin_stdlib, inspect_kotlin_stdlib};

/// Salsa tracked queries for bytecode stubs.
pub use library_callables::{ANY_RECEIVER, LibraryCallable, LibraryCallableKind, LibraryCallables};
pub use library_symbols::{
    LibraryClassName, LibrarySymbolEntry, LibrarySymbolIndex, LibrarySymbolKind, library_class_name,
};
pub use queries::{
    ClassLocation, IndexBuilds, MergedClassIndex, StubDb, archive_service_providers,
    classpath_class_index, classpath_class_references, classpath_jar_indexes, index_builds,
    jar_callable_index, jar_class_index, jar_class_references, jar_module, jar_module_name,
    jar_services, jar_symbol_index, lookup_class_stub, service_providers, set_memo_capacity,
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
