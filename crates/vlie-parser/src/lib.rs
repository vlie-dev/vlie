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
//! | A missing Kotlin token produces a point without consuming the next token. | pure data structure or algorithm | REQ-1191 | `parser::tests::kotlin_missing_token_is_a_point_before_the_unconsumed_token` |
//! | An unset Kotlin expectation context asserts in debug and reports a catch-all in release. | error path that no source file can reach | REQ-7600 | `parser::tests::kotlin_missing_context_asserts_in_debug_and_reports_a_catch_all_in_release` |
//! | Structural verification detects trivia represented by a composite CST node. | an error path that no source file can reach | REQ-8408 | `structural::tests::strict_check_cst_detects_composite_trivia` |
//! | The lexer diagnostics and both parse modes share one lex of each file revision. | incremental recomputation | REQ-6215 | `queries::tests::a_revision_is_lexed_once_for_diagnostics_and_both_parses` |
//! | Open-document single-character edits update the cached token snapshot instead of re-lexing the file. | incremental recomputation | REQ-6215 | `queries::token_cache_tests::single_character_edit_lexes_only_affected_range_and_matches_fresh_lex` |
//! | A stale or mismatched `ReparseBase` falls back to a full lex matching a fresh lex. | incremental recomputation | REQ-6215 | `queries::token_cache_tests::stale_or_mismatched_reparse_base_falls_back_to_full_lex` |
//! | Changing a file's language rejects a stale body reparse base. | incremental recomputation | REQ-1039 | `queries::token_cache_tests::body_edit_with_stale_language_matches_fresh_parse` |
//! | Invalid open-document edit offsets are rejected before input mutation. | an error path that no source file can reach | — | `queries::token_cache_tests::open_document_edit_rejects_split_character` |
//! | Markdown documentation token runs reject invalid ordering and attachment. | an error path that no source file can reach | REQ-6834 | `doc_comment::tests::markdown_reader_rejects_invalid_token_runs` |
//! | Long Unicode documentation references retain character offsets. | property over generated input | — | `doc_comment::reference::tests::tokens_in_long_unicode_reference_keep_character_offsets` |
//! | Deep expression-body return walks preserve the finding without recursion. | property over generated input | REQ-6552 | `analysis::kotlin::syntax_shape::cf_tests::expression_body_return_walk_handles_long_left_associative_chain` |
//! | Repeated generated sibling labels retain independent scopes. | property over generated input | REQ-6548 | `analysis::kotlin::label::tests::duplicate_label_walk_keeps_generated_sibling_scopes_independent` |
//! | Trivia-only edits anywhere in an open file (including outside bodies and inside large bodies) reuse cached tokens without running a full-file lex. | incremental recomputation | REQ-8017 | `queries::trivia_edit_tests::java_trivia_only_edits_reuse_cached_tokens` |
//! | Constructed Java fragments preserve their green trees in full parses, including operand slots. | pure data structure or algorithm | REQ-8359 | `tests/it/java_make.rs::operand_contexts` |
//! | Constructed Kotlin fragments preserve their green trees in full source and script parses. | pure data structure or algorithm | REQ-8359 | `tests/it/kotlin_make.rs::expressions_preserve_labels_calls_when_entries_and_template_escapes` |
//! | Incremental `TokenCache` edits preserve exact tokens, offsets, lexer diagnostics, and checkpoints across edits. | incremental recomputation | REQ-1650 | `token_cache::tests::sequential_edits_preserve_exact_equivalence_and_checkpoints` |
//! | Every declaration kind that carries modifiers has a row in the modifier table for each context it can appear in. | pure data structure or algorithm | REQ-4209 | `analysis::java::modifier::tests::modifier_table_has_a_row_for_every_declaration_kind` |
//! | Text block stripping decides trailing whitespace and inconsistent indentation as `String::stripIndent` does. | pure data structure or algorithm | REQ-4081 | `analysis::java::text_block::tests::stripped_closing_line_and_content_trailers_count` |
//! | The end of a Java file is reported after the errors before it. | pure data structure or algorithm | — | `parser::java::tests::the_end_of_the_file_is_reported_after_an_error_before_it` |
//! | A lexical error in a closed comment ends no file early. | pure data structure or algorithm | — | `parser::java::tests::an_error_in_a_closed_comment_leaves_the_end_of_the_file_alone` |
//! | Both parse modes read a Java body whose opening brace is missing up to its closing one. | pure data structure or algorithm | — | `parser::java::tests::a_body_without_its_brace_is_read_whole` |
//! | A comma beside a missing name stands for a Java variable. | pure data structure or algorithm | — | `parser::java::tests::a_comma_stands_for_a_variable_without_a_name` |
//! | A rejected `var` array reports the `;` missing after it once, past an error in its initializer. | pure data structure or algorithm | REQ-4101 | `queries::tests::a_rejected_var_array_reports_its_missing_semicolon_once` |
//! | The root traversal frame survives every pop. | pure data structure or algorithm | REQ-7605 | `analysis::context::tests::syntax_validator_frame_stack_preserves_root` |
//! | Built-in checks complete on arbitrary and mutated source trees. | property over generated input | REQ-7605 | `analysis::tests::syntax_validator_handles_malformed_sources` |
//! | A check emits identical diagnostics inside and outside the full check set. | pure data structure or algorithm | REQ-1862 | `analysis::tests::syntax_validator_checks_are_independent` |
//! | Repeated walks give identical sorted diagnostics. | pure data structure or algorithm | REQ-1863 | `analysis::tests::syntax_validator_output_is_deterministic` |
//! | The syntax validator collects more than 100 findings. | pure data structure or algorithm | REQ-1273, REQ-1864 | `analysis::tests::syntax_validator_diagnostics_are_uncapped` |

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
