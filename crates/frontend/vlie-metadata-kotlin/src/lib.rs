// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin metadata decoding, reconciliation, built-in declarations,
//! module mappings, and name decoding.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Substring projections charge their full input. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::metadata_substring_budget_counts_the_source` |
//! | A member budget failure propagates to the container. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_proto_limits.rs::metadata_member_budget_exhaustion_fails_the_container` |
//! | Overload lookup reuses parsed descriptors. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::metadata_overloads_parse_descriptors_once` |
//! | Discarded annotations belong to a single declaration. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::metadata_discarded_annotations_are_linked_once` |
//! | Qualified names require valid parent indices. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs::metadata_qualified_names_require_valid_parent_indices` |
//! | Qualified names share resolved prefixes. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/fragment_name_budget.rs::metadata_shared_qualified_names_resolve_once` |
//! | Invalid package and part names invalidate a module mapping. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_module_mapping.rs::metadata_module_rejects_malformed_package_and_part_names` |
//! | Nested scopes share inherited tables. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_proto_limits.rs::metadata_nested_scopes_share_inherited_tables` |
//! | Wire field numbers must be in range. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs::metadata_rejects_out_of_range_field_numbers` |
//! | Generic arrays box elements and fields cannot be void. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs::metadata_uses_reference_array_elements_and_nonvoid_fields` |
//! | Repeated type messages share a byte limit. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs::metadata_repeated_type_messages_have_a_byte_limit` |
//! | Wire field counts are bounded. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs::metadata_field_counts_are_bounded` |
//! | Repeated JVM names share storage. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::metadata_repeated_jvm_names_share_storage` |
//! | Substring offsets count UTF-16 code units. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs::metadata_substrings_count_utf16_code_units` |
//! | A unique arity match retains the structural descriptor. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::metadata_unique_arity_records_the_structural_signature` |
//! | Deprecated synthetic Kotlin declarations retain their versioned annotation facts. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::discarded_deprecated_method_keeps_versioned_kotlin_annotations` |
//! | Ambiguous arity matching retains structural candidates without claiming any. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs::ambiguous_arity_claims_nothing` |
//! | Ambiguous relocation retains only the structural candidates matching the descriptor. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/metadata_relocation_reconciliation.rs::ambiguous_relocation_keeps_only_matching_candidates` |
//! | Invalid part references invalidate a module mapping. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_module_mapping.rs::invalid_kotlin_module_part_references_are_rejected` |
//! | Relocated parts reuse the final package index. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_module_mapping.rs::relocated_parts_reuse_the_last_package_id` |
//! | Expanded names share a budget across module files. | pure data structure or algorithm | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_module_mapping.rs::expanded_module_names_share_a_budget_across_files` |
//! | Merged module parts keep first occurrence order. | pure data structure or algorithm | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_module_mapping.rs::module_merge_keeps_first_occurrence_order` |
//! | A mutated Kotlin module file is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs::a_mutated_module_file_never_panics` |
//! | A mutated Kotlin builtins resource is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs::a_mutated_builtins_resource_never_panics` |
//! | A mutated Kotlin klib fragment is read or refused without a panic. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs::a_mutated_klib_fragment_never_panics` |
//! | Mapped JVM types, mutable inherited collections, and boxed receiver keys resolve consistently. | pure data structure or algorithm | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_name_keys.rs::kotlin_inherited_name_prefers_mutable_collections_and_falls_back` |
//! | Descriptor parsing rejects void arrays, empty class names, over-arity, and trailing bytes. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs::descriptor_parser_rejects_malformed_and_oversized_inputs` |
//! | Value-class `-impl` reconciliation links unboxed overrides safely and rejects 0-param `-impl`. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs::value_class_impl_reconciliation_and_zero_param_guard` |
//! | Extension properties do not steal backing fields and preserve setter receiver nullability. | bytecode decoding | REQ-9890 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs::extension_property_does_not_steal_backing_field_and_keeps_setter_receiver_nullability` |
//! | Fragment decoding synthesizes object `INSTANCE`, enum entries, root facades, and `var` accessors while hiding `HIDDEN` deprecated members. | bytecode decoding | REQ-3102 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_proto_coverage.rs::fragment_decodes_object_enum_root_facade_and_hidden_deprecated_filtering` |
//! | Protobuf decoding handles every annotation value variant, full contracts, wire errors, and recovers across malformed sibling declarations. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_proto_coverage.rs::proto_decodes_annotation_values_contracts_and_skips_malformed_siblings` |
//! | `JvmNames` falls back to `d2` on out-of-range predefined indices, propagates `NamesTooLarge`, and handles 8-to-7 markers. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_proto_coverage.rs::jvm_names_and_payload_handle_predefined_bounds_and_8_to_7_encoding` |
//! | `.kotlin_module` enforces version-word limits, >=1.4 flags, deduplication, and empty merge results. | bytecode decoding | REQ-3103 | `tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs::kotlin_module_checks_version_limits_flags_and_merge_boundaries` |

pub mod kotlin_builtins;
pub mod kotlin_metadata;
pub mod kotlin_module;
pub mod kotlin_names;
pub mod kotlin_proto;

pub use kotlin_builtins::{
    erased_type_argument as kotlin_metadata_stub_type_argument,
    erased_type_ref as kotlin_metadata_stub_type_ref,
};
pub use kotlin_module::{KotlinModuleMapping, KotlinPackagePart, parse_kotlin_module};
pub use kotlin_names::{kotlin_inherited_name, kotlin_mapped_name, receiver_key};
