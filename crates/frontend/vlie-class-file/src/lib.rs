// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-file decoding, JVM signatures, and reference extraction.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Invalid pool links report the earliest entry across dependency levels. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::entries_that_name_each_other_are_refused_before_they_are_linked` |
//! | Enclosing methods require valid name and descriptor text. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_validates_enclosing_method_text` |
//! | Bootstrap attribute scans have a work limit. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_bounds_bootstrap_attribute_scans` |
//! | Descriptor expansion counts types independently of name length. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_charges_descriptor_types_once_per_parameter` |
//! | Repeated metadata links cannot duplicate method annotations. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_parameter_shapes.rs::class_read_guard_links_each_annotated_method_once` |
//! | A member of a Java class keeps its own annotations. | bytecode decoding | REQ-6301 | `tests/crates/vlie-binary-library-tests/tests/it/java_annotations.rs::a_java_member_keeps_its_own_annotations` |
//! | A long or double occupies two pool slots. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_requires_both_slots_of_a_long_or_double` |
//! | Shared text consumes the expansion budget on each use. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_bounds_repeated_text_before_annotation_decoding` |
//! | Annotation depth and nested attributes are bounded. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_bounds_annotation_recursion_and_nested_attributes` |
//! | JVM class names preserve method descriptor boundaries. | bytecode decoding | REQ-8663 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_preserves_jvm_class_names_in_method_descriptors` |
//! | A signature is valid only in its grammar position. | bytecode decoding | REQ-8663 | `tests/crates/vlie-binary-library-tests/tests/it/jvm_signature_grammar.rs::class_read_guard_rejects_malformed_signature_positions` |
//! | Repeated class entries name one text slot. | pure data structure or algorithm | — | `tests/crates/vlie-binary-library-tests/tests/it/class_reference_pool.rs::class_read_guard_hashes_each_referenced_text_slot_once` |
//! | An incomplete bundle yields no partial pairs. | bytecode decoding | REQ-3100 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::incomplete_bundle_instructions_do_not_supply_partial_pairs` |
//! | Loaded strings follow the bytecode instructions. | bytecode decoding | REQ-3100 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::loaded_strings_follow_the_instructions` |
//! | Reserved parameter flags and malformed text recover together. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_reads.rs::class_read_guard_combines_flag_and_text_recovery` |
//! | A signature nested deeper than the limit is malformed. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/jvm_signature_grammar.rs::a_deeply_nested_signature_is_malformed` |
//! | An array signature with more than 255 dimensions is malformed. | error path that no source file can reach | REQ-8663 | `tests/crates/vlie-binary-library-tests/tests/it/jvm_signature_grammar.rs::an_array_signature_has_at_most_255_dimensions` |
//! | Explicit unknown qualifiers retain provenance under defaults. | bytecode decoding | REQ-3101 | `tests/crates/vlie-binary-library-tests/tests/it/bytecode_nullability_defaults.rs::nullness_unspecified_keeps_its_provenance_under_a_parameter_default` |
//! | Annotations that state no nullability leave the class's default in force. | bytecode decoding | — | `tests/crates/vlie-binary-library-tests/tests/it/bytecode_nullability_defaults.rs::annotations_that_come_to_no_nullability_leave_the_default` |
//! | A class's parameter default yields to a stricter default of the same class. | bytecode decoding | — | `tests/crates/vlie-binary-library-tests/tests/it/bytecode_nullability_defaults.rs::a_parameter_default_yields_to_a_stricter_one_of_its_class` |
//! | A class file whose annotation values or attributes nest too deep is refused before the class reader recurses. | error path that no source file can reach | REQ-9442 | `tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs::a_deeply_nested_attribute_is_refused` |
//! | A mutated real class file is read or refused without a panic. | error path that no source file can reach | REQ-9441 | `tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs::reader_never_panics_on_a_mutated_real_class` |
//! | Arbitrary bytes never panic the class-file reader. | property over generated input | REQ-9441 | `tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs::reader_never_panics_on_arbitrary_bytes` |
//! | Fuzzing the class-file and module-descriptor readers never panics on arbitrary bytes. | property over generated input | REQ-9442 | `fuzz/fuzz_targets/class_reader.rs` |
//! | Permitted subclasses, record components, constant values, and bad constant values decode per JVMS. | bytecode decoding | REQ-9772 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::class_parser_decodes_permitted_subclasses_records_and_field_constants` |
//! | Deprecation, preview, restricted, value-based, profile, documented, targets, safe-varargs, and retention notes decode accurately. | bytecode decoding | REQ-9772 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::class_parser_decodes_jdk_and_annotation_metadata_flags` |
//! | Interface methods on class versions below 52 are rejected except `<clinit>`, and future attributes are recorded. | bytecode decoding | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::old_interface_methods_and_future_attributes_follow_javac_rules` |
//! | Constant-pool zero counts, invalid StackMapTable tags, trailing attribute bytes, and invalid modified UTF-8 are handled safely. | error path that no source file can reach | REQ-8662 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::limits_and_class_file_reject_zero_pool_bad_stack_map_and_invalid_utf8` |
//! | Non-BMP pool text opens class references, leading `$` simple names keep identity, and archive references join cleanly. | pure data structure or algorithm | — | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::class_references_handles_non_bmp_leading_dollar_and_joined_archives` |
//! | Dual-target array element annotations do not annotate the array type itself, and invisible scope annotations deduplicate. | bytecode decoding | REQ-3101 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::nullability_excludes_array_element_annotations_and_deduplicates_scopes` |
//! | Generic signatures decode throws clauses, upper-bounded wildcards, all primitives, and 3-level nested classes. | bytecode decoding | REQ-8663 | `tests/crates/vlie-binary-library-tests/tests/it/class_file_coverage.rs::signature_grammar_covers_throws_wildcards_primitives_and_deep_nesting` |

pub mod class_parser;
pub mod class_references;
/// Java annotation and default nullness decoding.
pub mod nullability;
/// JVM signature grammar.
pub mod signature;

pub use class_parser::{ParseError, parse_class_from_bytes};
pub use class_references::{ClassReferences, top_level_class_key};
pub use nullability::is_explicitly_unspecified;
