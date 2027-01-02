// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free generated typed Kotlin AST wrappers and builders.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Every concrete and alternate wrapper casts exactly its declared kinds. | property over generated input | REQ-8056 | `tests/crates/vlie-ast-kotlin-tests/tests/it/casts.rs::casts_accept_exactly_their_declared_kinds` |
//! | Generated accessors omit missing and error-wrapped children. | error path | REQ-1804 | `tests/crates/vlie-ast-kotlin-tests/tests/it/accessors.rs::every_generated_accessor_accepts_missing_and_error_wrapped_children` |
//! | Typed source, script and fragment roots have the Kotlin root kind. | pure data structure or algorithm | — | `tests/crates/vlie-ast-kotlin-tests/tests/it/typed_kotlin_ast.rs::kotlin_parse_entry_points_return_kt_source_file` |
//! | Label targets distinguish local and outer functions. | pure data structure or algorithm | — | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_label_targets.rs::a_return_leaves_one_function_only` |
//! | Quoted labels retain their unescaped names and tolerate absence. | error path | — | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_label_targets.rs::label_names_are_unquoted_and_missing_names_are_absent` |
//! | Identifiers retain valid spelling and reject forbidden characters. | error path | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make.rs::identifier_boundaries_and_empty_declarations` |
//! | Types preserve projections, qualifiers and grouping. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/types.rs::types_preserve_segments_projections_and_function_type_grouping` |
//! | Declarations retain their optional parts and body shapes. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/declarations.rs::declarations_preserve_parameters_receivers_and_bodies` |
//! | Expressions preserve labels, calls, when entries and escapes. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/expressions.rs::expressions_preserve_labels_calls_when_entries_and_template_escapes` |
//! | Operand grouping matches precedence and associativity. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/expressions.rs::operand_grouping_matches_kotlin_precedence_and_associativity` |
//! | Contextual type names and intersection receivers keep their slots. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/types.rs::contextual_type_segments_and_intersections_keep_their_slots` |
//! | Implicit labels stop at nested function and receiver boundaries. | pure data structure or algorithm | REQ-5852 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_label_targets.rs::implicit_labels_stop_at_function_and_receiver_boundaries` |
//! | Newline annotations preserve the operand tree. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/expressions.rs::newline_annotation_does_not_absorb_following_infix_operator` |
//! | Contextual member types and receiver grouping retain their slots. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/types.rs::contextual_member_type_and_function_receivers` |
//! | Mixed binary operators preserve both operand slots. | property over generated input | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/expressions.rs::mixed_binary_precedences_preserve_both_operand_slots` |
//! | A greater-than comparison cannot complete a speculative type argument list. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_make/expressions.rs::greater_than_does_not_close_a_speculative_type_argument_list` |
//! | Declared functions and class bodies bound implicit labels. | pure data structure or algorithm | — | `tests/crates/vlie-ast-kotlin-tests/tests/it/kotlin_label_targets.rs::returns_crossing_accessors_constructors_and_classes_are_outer` |

pub mod generated;
pub mod labels;
pub mod make;

pub use generated::*;

use vlie_syntax::parser::{Parse, ParseMode};

/// Parse a Kotlin source file into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin(source: &str, mode: ParseMode) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_as(source, mode)
}

/// Parse a Kotlin script (`.kts`) into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_script(source: &str, mode: ParseMode) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_script_as(source, mode)
}

/// Parse a Kotlin type reference into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_type(source: &str) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_type_as(source)
}

/// Parse a Kotlin expression into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_expr(source: &str) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_expr_as(source)
}
