// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guarded JVM class-file parsing, signatures, and reference extraction.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Invalid pool links report the earliest entry across dependency levels. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::entries_that_name_each_other_are_refused_before_they_are_linked` |
//! | Enclosing methods require valid name and descriptor text. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_validates_enclosing_method_text` |
//! | Bootstrap attribute scans have a work limit. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_bounds_bootstrap_attribute_scans` |
//! | Descriptor expansion counts types independently of name length. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_charges_descriptor_types_once_per_parameter` |
//! | Repeated metadata links cannot duplicate method annotations. | bytecode decoding | REQ-8662 | `class_parser::tests::class_read_guard_links_each_annotated_method_once` |
//! | A long or double occupies two pool slots. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_requires_both_slots_of_a_long_or_double` |
//! | Shared text consumes the expansion budget on each use. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_bounds_repeated_text_before_annotation_decoding` |
//! | Annotation depth and nested attributes are bounded. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_bounds_annotation_recursion_and_nested_attributes` |
//! | JVM class names preserve method descriptor boundaries. | bytecode decoding | REQ-8663 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_preserves_jvm_class_names_in_method_descriptors` |
//! | A signature is valid only in its grammar position. | bytecode decoding | REQ-8663 | `signature::tests::class_read_guard_rejects_malformed_signature_positions` |
//! | Repeated class entries name one text slot. | pure data structure or algorithm | — | `class_references::tests::class_read_guard_hashes_each_referenced_text_slot_once` |
//! | An incomplete bundle yields no partial pairs. | bytecode decoding | REQ-3100 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::incomplete_bundle_instructions_do_not_supply_partial_pairs` |
//! | Loaded strings follow the bytecode instructions. | bytecode decoding | REQ-3100 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::loaded_strings_follow_the_instructions` |
//! | Reserved parameter flags and malformed text recover together. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_combines_flag_and_text_recovery` |
//! | A signature nested deeper than the limit, or with over 255 array dimensions, is malformed. | error path that no source file can reach | REQ-9442 | `signature::tests::a_deeply_nested_signature_is_malformed` |
//! | Explicit unknown qualifiers retain provenance under defaults. | bytecode decoding | REQ-3101 | `nullability::tests::nullness_unspecified_keeps_its_provenance_under_a_parameter_default` |
//! | Annotations that state no nullability leave the class's default in force. | bytecode decoding | — | `nullability::tests::annotations_that_come_to_no_nullability_leave_the_default` |
//! | A class's parameter default yields to a stricter default of the same class. | bytecode decoding | — | `nullability::tests::a_parameter_default_yields_to_a_stricter_one_of_its_class` |
//! | A class file whose annotation values or attributes nest too deep is refused before the class reader recurses. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs::a_deeply_nested_attribute_is_refused` |
//! | A mutated real class file is read or refused without a panic. | error path that no source file can reach | REQ-9441 | `tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs::reader_never_panics_on_a_mutated_real_class` |

#[cfg(test)]
use vlie_test_support as _;

pub mod class_parser;
pub mod class_references;
mod signature;
mod nullability;

pub use class_references::{ClassReferences, top_level_class_key};
pub use nullability::{is_explicitly_unspecified};
pub use class_parser::{ParseError, parse_class_from_bytes};
