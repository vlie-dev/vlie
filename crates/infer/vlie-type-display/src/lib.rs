// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Human-readable type rendering and structured type text.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A new `TypePrinter` defaults to max depth 3, Kotlin style, and short names. | pure data structure or algorithm | REQ-2100 | `tests/it/styles_parts_and_depth.rs::defaults_follow_spec` |
//! | Signed and unsigned integer literal types render according to Kotlin-style and Java-style rules. | pure data structure or algorithm | REQ-2101 | `tests/it/primitives_and_kinds.rs::integer_literal_signed_and_unsigned_render_in_both_styles` |
//! | Primitive types render with short and qualified spellings in Kotlin and Java styles. | pure data structure or algorithm | REQ-2101 | `tests/it/primitives_and_kinds.rs::all_primitives_short_and_qualified_in_both_styles` |
//! | Primitive and reference arrays render in both Kotlin and Java styles. | pure data structure or algorithm | REQ-2101 | `tests/it/primitives_and_kinds.rs::primitive_and_reference_arrays_in_both_styles` |
//! | Function types render in both Kotlin and Java styles across arity, receiver, suspend, and nullability forms. | pure data structure or algorithm | REQ-2101 | `tests/it/primitives_and_kinds.rs::function_types_cover_arity_receiver_suspend_and_nullability` |
//! | Kotlin style appends `?`/`!` nullability suffixes and Java style omits them. | pure data structure or algorithm | REQ-2102 | `tests/it/primitives_and_kinds.rs::nullability_suffixes` |
//! | `display_type_arg` renders invariant, covariant, contravariant, and star projections in both styles. | pure data structure or algorithm | REQ-2103 | `tests/it/generics_and_captures.rs::type_arg_all_variants_kotlin_and_java` |
//! | Function and intersection types parenthesize under non-empty suffixes. | pure data structure or algorithm | REQ-2104 | `tests/it/primitives_and_kinds.rs::intersection_types_and_parenthesization_rules` |
//! | An all-nullable intersection suppresses a redundant outer `?` suffix. | pure data structure or algorithm | REQ-2104 | `tests/it/primitives_and_kinds.rs::all_nullable_intersection_suppresses_outer_question_mark` |
//! | Depth truncation stops at `max_depth` across arrays, applied args, outer types, functions, intersections, flexible types, and captures. | pure data structure or algorithm | REQ-2105 | `tests/it/styles_parts_and_depth.rs::truncation_applies_across_every_nested_kind` |
//! | Mapped and unmapped classes spell in the reader's language under short and qualified settings. | pure data structure or algorithm | REQ-2106, REQ-2152 | `tests/it/styles_parts_and_depth.rs::mapped_and_unmapped_classes_spell_in_reader_language` |
//! | `display_parts` merges adjacent unnamed text, preserves `TypeId` links on mapped and inner names, and joins to `display_type`. | pure data structure or algorithm | REQ-2152 | `tests/it/styles_parts_and_depth.rs::display_parts_merges_unnamed_text_and_links_applied_bases` |
//! | Capture numbering persists across calls on one printer and terminates on mutually bounded cycles. | pure data structure or algorithm | REQ-2101 | `tests/it/generics_and_captures.rs::mutually_bounded_captures_keep_one_number_through_each_other` |
//! | F-bounded captures decode capture self-placeholders back to their own capture number. | pure data structure or algorithm | REQ-2101 | `tests/it/generics_and_captures.rs::f_bounded_capture_decodes_self_placeholder` |

/// Type text and structured components for presentation.
pub mod type_printer;

pub use type_printer::{TypePart, TypePrinter};
