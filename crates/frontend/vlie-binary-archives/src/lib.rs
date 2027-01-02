// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binary archive, JDK image, KLIB, and module descriptor readers.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A stale session reuses the observed image. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/jimage_public.rs::stale_image_request_reuses_the_observed_image` |
//! | A restored ZIP64 rewrite cannot change the directory being parsed. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/jar_directory_identity_and_limits.rs::zip64_identity_survives_a_restored_rewrite_during_parsing` |
//! | A restored ZIP rewrite cannot change the directory being parsed. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/jar_directory_identity_and_limits.rs::zip_identity_survives_a_restored_rewrite_during_parsing` |
//! | Filename versions follow javac boundaries. | bytecode decoding | REQ-3110 | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::module_identity_uses_javac_filename_version_boundaries` |
//! | A module requires a readable archive and descriptor. | bytecode decoding | REQ-3110 | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::module_identity_requires_a_readable_archive_and_descriptor` |
//! | An invalid manifest name precludes filename fallback. | bytecode decoding | REQ-3110 | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::module_identity_rejects_invalid_manifest_names_without_filename_fallback` |
//! | Component lookup ignores unrelated local headers. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/klib_archive.rs::metadata_components_ignore_unrelated_local_headers` |
//! | Only direct fragment entries count. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/klib_facade_identity.rs::metadata_fragments_require_direct_children` |
//! | Variant selection respects target boundaries. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_project_structure.rs::metadata_feature_selection_compares_only_proper_target_prefixes` |
//! | An unreadable project structure differs from an absent one. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_project_structure.rs::metadata_read_distinguishes_an_unreadable_structure_from_absence` |
//! | Class directories require a readable module descriptor within the entry size limit. | bytecode decoding | REQ-6928 | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::a_class_directory_is_a_module_only_with_a_descriptor` |
//! | Declared module metadata applies to JARs and exploded modules, excluding other archive formats. | bytecode decoding | REQ-3110, REQ-6928 | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::a_declared_module_needs_a_descriptor_or_a_manifest_name` |
//! | An opened archive's module name comes from its own manifest. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/opened_archive_manifest.rs::opened_archive_uses_its_own_manifest_after_path_replacement` |
//! | A manifest recognizes main-section attributes regardless of ASCII case. | bytecode decoding | — | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::manifest_attributes_use_the_main_section_and_ignore_ascii_case` |
//! | A versioned module descriptor is eligible only in the archive's multi-release view. | bytecode decoding | — | `tests/crates/vlie-binary-library-tests/tests/it/automatic_module_names.rs::versioned_module_descriptors_require_manifest_opt_in_and_release` |
//! | Indexing class names does not open unrelated ZIP local headers. | bytecode decoding | — | `tests/crates/vlie-binary-library-tests/tests/it/jar_archive_reads.rs::class_index_does_not_open_unrelated_zip_entries` |
//! | Release views of one open signature archive keep their own class sets. | bytecode decoding | REQ-7931 | `tests/crates/vlie-binary-library-tests/tests/it/jar_archive_reads.rs::ct_sym_release_views_share_one_open_archive` |
//! | One malformed Kotlin module file leaves the archive's class scanning open. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/jar_archive_reads.rs::a_malformed_module_mapping_requires_class_scanning` |
//! | Image reads reject changes even without a reliable stamp. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/runtime_image_identity.rs::untrusted_stamp_cannot_admit_changed_resource_bytes` |
//! | Unhashed opens require current content. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/runtime_image_identity.rs::untrusted_stamp_with_no_expected_hash_observes_current_image` |
//! | Verified image reads can cross block boundaries. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/runtime_image_identity.rs::verified_image_ranges_cross_block_boundaries` |
//! | JImage rejects count mismatches and duplicate resource names. | bytecode decoding | REQ-6036 | `tests/crates/vlie-binary-library-tests/tests/it/jimage_public.rs::image_rejects_resource_count_disagreement_and_duplicate_names` |
//! | Repair finds the directory despite prefixes and misleading comments. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/jar_directory_identity_and_limits.rs::unicode_path_repair_handles_prefixes_and_zip_like_comment_bytes` |
//! | Duplicate ZIP names select the last entry. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/jar_archive_reads.rs::duplicate_zip_entries_serve_the_last_class_once` |
//! | Manifest class-path references name decoded local paths. | configuration, project-model or command-line parsing | REQ-6966 | `tests/crates/vlie-binary-library-tests/tests/it/jar_archive_reads.rs::manifest_class_path_decodes_local_uri_references` |
//! | Only a valid module class header can declare a module. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/binary_module_descriptor.rs::only_a_single_module_attribute_of_module_info_defines_a_descriptor` |
//! | Expanded descriptor names share a limit. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/binary_module_descriptor.rs::repeated_pool_names_cannot_expand_a_module_descriptor_without_bound` |
//! | A malformed class entry retains its binary name and parse failure while its healthy sibling loads. | bytecode decoding | REQ-6042 | `tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs::corrupt_class_entry_retains_its_name_and_healthy_sibling` |
//! | A mutated klib fragment is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs::a_mutated_klib_fragment_never_panics` |
//! | A mutated Kotlin source structure document is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs::a_mutated_structure_document_never_panics` |
//! | A mutated archive is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs::a_mutated_archive_never_panics` |
//! | A damaged runtime image reads or fails without a panic. | error path that no source file can reach | REQ-9470 | `tests/crates/vlie-binary-library-tests/tests/it/jimage.rs::a_damaged_image_reads_or_fails` |
//! | Truncated jimage headers, indexes, and resources return structured errors rather than panicking. | error path that no source file can reach | REQ-6036 | `tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs::jimage_rejects_truncated_headers_indexes_resources_and_directories` |
//! | `VerifiedFile` and `BlockDigests` verify reads across plain/hashed boundaries and reject out-of-range seeks. | bytecode decoding | REQ-3108 | `tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs::verified_file_and_block_digests_validate_ranges_reads_and_seeks` |
//! | `kotlin_stdlib` validates stdlib jar names and inspects missing, unusable, oversized, and readable jars. | configuration, project-model or command-line parsing | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/macos_jdk_discovery.rs::kotlin_stdlib_validates_names_and_inspects_archive_availability` |
//! | JDK 8 `rt.jar` discovery, boot companion JARs, and jimage anonymous class filtering follow JVM rules. | configuration, project-model or command-line parsing | REQ-8623 | `tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs::jdk_rt_jar_boot_companions_and_jimage_entry_filtering` |
//! | `module_descriptor` decodes full JPMS attributes (`requires`, `exports`, `opens`, `uses`, `provides`, `ModulePackages`, `ModuleResolution`) and flags incomplete JDK descriptor lists. | bytecode decoding | REQ-9779 | `tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs::module_descriptor_decodes_full_attributes_and_incomplete_jimage_lists` |
//! | `jar`, `automatic_module`, `klib`, and `kotlin_project_structure` handle edge errors, empty `unique_name`, and cycle-safe source-set ordering. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs::jar_klib_automatic_module_and_project_structure_edge_cases` |

pub mod automatic_module;
pub mod jar;
pub mod jdk;
pub mod jimage;
/// Klib readers.
pub mod klib;
mod kotlin_project_structure;
/// Kotlin stdlib readers.
pub mod kotlin_stdlib;
pub mod module_descriptor;
/// Verified readers.
pub mod verified;

pub use automatic_module::{
    JarModule, automatic_module_name, declared_module as declared_archive_module,
    jar_module as archive_module,
};
pub use jar::{
    JarBytes, JarClassIndex, JarReader, is_ct_sym_path, is_multi_release_jar,
    is_multi_release_jar_file, manifest_class_path, manifest_class_path_from_file, open_archive,
    open_archive_file,
};
pub use jdk::{
    JdkError, JdkSearch, JdkSource, archive_version_fingerprint, check_jdk_readable, detect_jdk,
    detect_jdk_with_runner, inspect_jdk, java_home_macos, jdk_at, jdk_boot_companion_jars,
    jdk_jar_entry, list_jdk_entries, read_jdk_class,
};
pub use jimage::JImageError;
pub use klib::{CompositeArchive, KlibContents, is_klib_path, read_klib};
pub use kotlin_project_structure::{
    PROJECT_STRUCTURE_ENTRY, PlatformResolution, ProjectStructure, ProjectStructureError,
};
pub use kotlin_stdlib::{
    StdlibAvailability, detect_kotlin_stdlib, inspect_kotlin_stdlib, open_kotlin_stdlib,
};
pub use module_descriptor::{
    ModuleDescriptor, ModuleExports, ModuleOpens, ModuleProvides, ModuleRequires,
    module_descriptor_from_class_bytes,
};
