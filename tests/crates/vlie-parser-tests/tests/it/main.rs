// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexer, syntax, Java and Kotlin parser, AST, incremental parse, and
//! syntax-check tests.
//!
//! The lexer and parser integration tests, built as one test binary so a
//! change relinks one executable instead of one per file. `layer_lexer` and
//! `layer_cst` stay their own binaries, because each runs its own harness.

use vlie_test_support as _;

mod ast_accessors;
mod ast_slots;
mod deep_nesting_default_stack;
mod documentation_comments;
mod documentation_deprecation;
mod edit_durability;
mod fault_recovery;
mod java_declaration_recovery;
mod java_lexer_error_recovery_diagnostics;
mod java_make;
mod java_parser_api;
mod kotlin_annotations;
mod kotlin_declaration_recovery;
mod kotlin_destructuring;
mod kotlin_label_targets;
mod kotlin_lexer_errors;
mod kotlin_make;
mod kotlin_parser_api;
mod kotlin_stub_expansion;
mod lexer_properties;
mod lexing_api;
mod line_positions;
mod operator_precedence;
mod parser_properties;
mod parser_recovery_budgets;
mod query_api;
mod structural_validation;
mod syntax_api;
mod syntax_contracts;
mod token_cache;
mod type_param_owners;
mod typed_java_ast;
mod typed_kotlin_ast;
