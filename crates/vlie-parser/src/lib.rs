// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parser and lexer infrastructure for the Vlie language server platform.
//!
//! This crate provides:
//! - Lexers for Java and Kotlin
//! - Line index for byte offset ↔ line/column conversion
//! - Shared parser infrastructure (events, markers, tree sink)
//! - Parse entry points producing lossless Rowan green trees
//! - Salsa tracked queries for parsing
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Java type arguments in an expression end at an exact closer that a type can follow. | pure data structure or algorithm | REQ-8052 | `parser::java::lookahead::angles::tests::type_arguments_need_an_exact_closer_and_a_suffix` |
//! | A Java parse reads each token a bounded number of times, however constructs repeat or nest. | pure data structure or algorithm | REQ-8530 | `parser::java::lookahead::tests::a_parse_reads_each_token_a_bounded_number_of_times` |
//! | A missing part reports once and the declarations after it are kept, in both languages. | pure data structure or algorithm | REQ-7601 | `tests/it/fault_recovery.rs` |
//! | An answer found past the recursion budget is not given within it. | pure data structure or algorithm | REQ-9889 | `parser::core::speculation::tests::an_answer_found_past_the_budget_is_not_given_within_it` |
//! | A tree that holds an `ERROR` node comes with an error, in both languages and in module descriptors. | property over generated input | REQ-7601 | `tests/it/parser_properties.rs::java_parse_reports_every_error_node` |
//! | The tree sink places an end-of-file diagnostic at a point on a UTF-8 boundary. | pure data structure or algorithm | REQ-1773 | `parser::tests::tree_sink_next_token_error_is_a_point_at_eof` |
//! | Leading trivia follows the token’s parent and trailing trivia belongs to the root. | pure data structure or algorithm | REQ-1771, REQ-1772 | `parser::tests::tree_sink_attaches_leading_trivia_to_the_next_tokens_parent_and_trailing_trivia_to_root` |
//! | Repeated inspection without consuming a token exhausts parser fuel and returns EOF. | error path that no source file can reach | REQ-1744 | `parser::tests::fuel_exhaustion_returns_eof` |
//! | A missing Kotlin token produces a point without consuming the next token. | pure data structure or algorithm | REQ-1191 | `parser::tests::kotlin_missing_token_is_a_point_before_the_unconsumed_token` |
//! | An unset Kotlin expectation context asserts in debug and reports a catch-all in release. | error path that no source file can reach | REQ-7600 | `parser::tests::kotlin_missing_context_asserts_in_debug_and_reports_a_catch_all_in_release` |
//! | Structural verification detects trivia represented by a composite CST node. | an error path that no source file can reach | REQ-8408 | `structural::tests::strict_check_cst_detects_composite_trivia` |
//! | The lexer diagnostics and both parse modes share one lex of each file revision. | incremental recomputation | REQ-6215 | `queries::tests::a_revision_is_lexed_once_for_diagnostics_and_both_parses` |
//! | Open-document single-character edits update the cached token snapshot instead of re-lexing the file. | incremental recomputation | REQ-6215 | `queries::token_cache_tests::single_character_edit_lexes_only_affected_range_and_matches_fresh_lex` |
//! | A stale or mismatched `ReparseBase` falls back to a full lex matching a fresh lex. | incremental recomputation | REQ-6215 | `queries::token_cache_tests::stale_or_mismatched_reparse_base_falls_back_to_full_lex` |
//! | Trivia-only edits anywhere in an open file (including outside bodies and inside large bodies) reuse cached tokens without running a full-file lex. | incremental recomputation | REQ-8017 | `queries::trivia_edit_tests::java_trivia_only_edits_reuse_cached_tokens` |
//! | Constructed Java fragments preserve their green trees in full parses, including operand slots. | pure data structure or algorithm | REQ-8359 | `tests/it/java_make.rs::operand_contexts` |
//! | Constructed Kotlin fragments preserve their green trees in full source and script parses. | pure data structure or algorithm | REQ-8359 | `tests/it/kotlin_make.rs::expressions_preserve_labels_calls_when_entries_and_template_escapes` |
//! | Incremental `TokenCache` edits preserve exact tokens, offsets, lexer diagnostics, and checkpoints across edits. | incremental recomputation | REQ-1650 | `token_cache::tests::sequential_edits_preserve_exact_equivalence_and_checkpoints` |

pub mod analysis;
pub mod ast;
pub mod counters;
pub mod doc_comment;
pub mod lexer;
pub mod line_index;
pub mod parser;
pub mod positioning;
pub mod queries;
pub mod structural;
pub mod token_cache;

pub use lexer::java::token_stream;
pub use lexer::kotlin_literal::{identifier_name, kotlin_string_ref_name};
pub use lexer::{LexOutput, Token};
pub use line_index::LineIndex;
pub use parser::reparse::{
    Language, TextEdit, apply_edits, find_reparse_boundary, incremental_reparse,
};
pub use parser::{
    AstNode, Diagnostic, Parse, ParseMode, SyntaxElement, SyntaxNode, SyntaxToken, VlieLang,
    is_java_module_info_path, parse_java, parse_java_at, parse_java_module, parse_java_raw,
    parse_kotlin, parse_kotlin_raw, parse_kotlin_script,
};
pub use queries::parse_text;
pub use vlie_common::DiagnosticKind;
