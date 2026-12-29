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
//! | Speculation checks the continuation after a whole generic closer and leaves the token stream and events intact. | pure data structure or algorithm | REQ-8052 | `parser::java::types::tests::java_type_argument_probe_rolls_back` |
//! | The tree sink places an end-of-file diagnostic at a point on a UTF-8 boundary. | pure data structure or algorithm | REQ-1773 | `parser::tests::tree_sink_next_token_error_is_a_point_at_eof` |
//! | Leading trivia follows the token’s parent and trailing trivia belongs to the root. | pure data structure or algorithm | REQ-1771, REQ-1772 | `parser::tests::tree_sink_attaches_leading_trivia_to_the_next_tokens_parent_and_trailing_trivia_to_root` |
//! | Repeated inspection without consuming a token exhausts parser fuel and returns EOF. | error path that no source file can reach | REQ-1744 | `parser::tests::fuel_exhaustion_returns_eof` |
//! | A bump at the end of the file asserts in debug and consumes nothing in release. | error path that no source file can reach | REQ-1744 | `parser::tests::bump_at_the_end_asserts_in_debug_and_consumes_nothing_in_release` |
//! | A grammar that runs out of fuel leaves no text out of the tree. | error path that no source file can reach | REQ-1744 | `parser::tests::a_grammar_that_runs_out_of_fuel_loses_no_text` |
//! | A missing Kotlin token produces a point without consuming the next token. | pure data structure or algorithm | REQ-1191 | `parser::tests::kotlin_missing_token_is_a_point_before_the_unconsumed_token` |
//! | An unset Kotlin expectation context asserts in debug and reports a catch-all in release. | error path that no source file can reach | REQ-7600 | `parser::tests::kotlin_missing_context_asserts_in_debug_and_reports_a_catch_all_in_release` |
//! | Structural verification detects trivia represented by a composite CST node. | an error path that no source file can reach | REQ-8408 | `structural::tests::strict_check_cst_detects_composite_trivia` |
//! | The lexer diagnostics and both parse modes share one lex of each file revision. | incremental recomputation | REQ-6215 | `queries::tests::a_revision_is_lexed_once_for_diagnostics_and_both_parses` |
//! | Open-document single-character edits update the cached token snapshot instead of re-lexing the file. | incremental recomputation | REQ-6215 | `queries::token_cache_tests::single_character_edit_lexes_only_affected_range_and_matches_fresh_lex` |
//! | A stale or mismatched `ReparseBase` falls back to a full lex matching a fresh lex. | incremental recomputation | REQ-6215 | `queries::token_cache_tests::stale_or_mismatched_reparse_base_falls_back_to_full_lex` |
//! | Trivia-only edits anywhere in an open file (including outside bodies and inside large bodies) reuse cached tokens without running a full-file lex. | incremental recomputation | REQ-8017 | `queries::trivia_edit_tests::java_trivia_only_edits_reuse_cached_tokens` |
//! | Constructed Java fragments preserve their green trees in full parses, including operand slots. | pure data structure or algorithm | REQ-8359 | `tests/it/java_make.rs::operand_contexts` |
//! | Constructed Kotlin fragments preserve their green trees in full source and script parses. | pure data structure or algorithm | REQ-8359 | `tests/it/kotlin_make.rs::expressions_preserve_labels_calls_when_entries_and_template_escapes` |
//! | Tokens and lexer diagnostics start and end at character boundaries. | pure data structure or algorithm | REQ-1501 | `tests/it/lexer_properties.rs::tokens_and_diagnostics_stay_on_character_boundaries` |
//! | Lexing costs one pass over the text however often an unfinished construct repeats. | pure data structure or algorithm | REQ-1501 | `tests/it/lexer_properties.rs::a_repeated_unfinished_construct_is_read_once` |
//! | An edit that changes the lexer mode replaces every cached token below it. | incremental recomputation | REQ-1651 | `token_cache::tests::a_mode_change_above_cached_tokens_reaches_all_of_them` |
//! | Checkpoints inside deeply nested Kotlin templates take less room than the text. | pure data structure or algorithm | REQ-1650 | `token_cache::tests::checkpoints_of_deeply_nested_templates_stay_small` |
//! | A body reparse equals a full parse at every edit position in and around strings, text blocks, comments and broken code, or declines. | incremental recomputation | REQ-1039 | `tests/it/reparse_properties.rs::every_edit_of_literals_comments_and_broken_files_matches_or_declines` |
//! | A body reparse equals a full parse or declines for a random replacement that crosses constructs. | incremental recomputation | REQ-8081 | `tests/it/reparse_properties.rs::a_random_replacement_across_constructs_matches_or_declines` |
//! | A body reparse equals a full parse or declines around the error cap. | incremental recomputation | REQ-1745 | `tests/it/reparse_properties.rs::edits_around_the_error_cap_match_or_decline` |
//! | A body reparse equals a full parse or declines around the recursion budget. | incremental recomputation | REQ-9889 | `tests/it/reparse_properties.rs::edits_around_the_recursion_budget_match_or_decline` |
//! | Incremental `TokenCache` edits preserve exact tokens, offsets, lexer diagnostics, and checkpoints across edits. | incremental recomputation | REQ-1650 | `token_cache::tests::sequential_edits_preserve_exact_equivalence_and_checkpoints` |
//! | Every declaration kind that carries modifiers has a row in the modifier table for each context it can appear in. | pure data structure or algorithm | REQ-4209 | `analysis::java::modifier::tests::modifier_table_has_a_row_for_every_declaration_kind` |
//! | Text block stripping decides trailing whitespace and inconsistent indentation as `String::stripIndent` does. | pure data structure or algorithm | REQ-4081 | `analysis::java::text_block::tests::stripped_closing_line_and_content_trailers_count` |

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
    is_java_module_info_path, parse_java, parse_java_at, parse_java_module, parse_kotlin,
    parse_kotlin_script,
};
pub use queries::parse_text;
pub use vlie_common::DiagnosticKind;
