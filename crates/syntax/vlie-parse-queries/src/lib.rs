// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked full/diet parse and incremental reparse queries.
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
//! | Java type arguments in an expression end at an exact closer that a type can follow. | pure data structure or algorithm | REQ-8052 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/java_angles.rs::type_arguments_need_an_exact_closer_and_a_suffix` |
//! | A Java parse reads each token a bounded number of times, however constructs repeat or nest. | pure data structure or algorithm | REQ-8530 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/java_lookahead.rs::a_parse_reads_each_token_a_bounded_number_of_times` |
//! | A missing Java part reports once and keeps the following declaration. | pure data structure or algorithm | REQ-7601 | `tests/crates/vlie-parser-tests/tests/it/fault_recovery.rs::java_each_fault_is_reported_once_and_keeps_what_follows` |
//! | A missing Kotlin part reports once and keeps the following declaration. | pure data structure or algorithm | REQ-7601 | `tests/crates/vlie-parser-tests/tests/it/fault_recovery.rs::kotlin_each_fault_is_reported_once_and_keeps_what_follows` |
//! | An answer found past the recursion budget is not given within it. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/parser_speculation.rs::an_answer_found_past_the_budget_is_not_given_within_it` |
//! | A tree that holds an `ERROR` node comes with an error, in both languages and in module descriptors. | property over generated input | REQ-7601 | `tests/crates/vlie-parser-tests/tests/it/parser_properties.rs::java_parse_reports_every_error_node` |
//! | The tree sink places an end-of-file diagnostic at a point on a UTF-8 boundary. | pure data structure or algorithm | REQ-1773 | `tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs::tree_sink_next_token_error_is_a_point_at_eof` |
//! | Leading trivia follows the token’s parent and trailing trivia belongs to the root. | pure data structure or algorithm | REQ-1771, REQ-1772 | `tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs::tree_sink_attaches_leading_trivia_to_the_next_tokens_parent_and_trailing_trivia_to_root` |
//! | Repeated inspection without consuming a token exhausts parser fuel and returns EOF. | error path that no source file can reach | REQ-1744 | `tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs::fuel_exhaustion_returns_eof` |
//! | A grammar that runs out of fuel leaves no text out of the tree. | error path that no source file can reach | REQ-1744 | `tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs::a_grammar_that_runs_out_of_fuel_loses_no_text` |
//! | A missing Kotlin token produces a point without consuming the next token. | pure data structure or algorithm | REQ-1191 | `tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs::kotlin_missing_token_is_a_point_before_the_unconsumed_token` |
//! | An unset Kotlin expectation context asserts in debug and reports a catch-all in release. | error path that no source file can reach | REQ-7600 | `tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs::kotlin_missing_context_asserts_in_debug_and_reports_a_catch_all_in_release` |
//! | Structural verification detects trivia represented by a composite CST node. | an error path that no source file can reach | REQ-8408 | `tests/crates/vlie-parser-tests/tests/it/structural_validation.rs::strict_check_cst_detects_composite_trivia` |
//! | The lexer diagnostics and both parse modes share one lex of each file revision. | incremental recomputation | REQ-6215 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs::a_revision_is_lexed_once_for_diagnostics_and_both_parses` |
//! | Open-document single-character edits update the cached token snapshot instead of re-lexing the file. | incremental recomputation | REQ-6215 | `tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs::single_character_edit_lexes_only_affected_range_and_matches_fresh_lex` |
//! | A stale or mismatched `ReparseBase` falls back to a full lex matching a fresh lex. | incremental recomputation | REQ-6215 | `tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs::stale_or_mismatched_reparse_base_falls_back_to_full_lex` |
//! | Changing a file's language rejects a stale body reparse base. | incremental recomputation | REQ-1039 | `tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs::body_edit_with_stale_language_matches_fresh_parse` |
//! | Invalid open-document edit offsets are rejected before input mutation. | an error path that no source file can reach | — | `tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs::open_document_edit_rejects_split_character` |
//! | Markdown documentation token runs reject invalid ordering and attachment. | an error path that no source file can reach | REQ-6834 | `tests/crates/vlie-parser-tests/tests/it/documentation_comments.rs::markdown_reader_rejects_invalid_token_runs` |
//! | Long Unicode documentation references retain character offsets. | property over generated input | — | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/doc_references.rs::tokens_in_long_unicode_reference_keep_character_offsets` |
//! | Deep expression-body return walks preserve the finding without recursion. | property over generated input | REQ-6552 | `tests/crates/vlie-syntax-check-kotlin-tests/src/control_flow.rs::expression_body_return_walk_handles_long_left_associative_chain` |
//! | Repeated generated sibling labels retain independent scopes. | property over generated input | REQ-6548 | `tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs::duplicate_label_walk_keeps_generated_sibling_scopes_independent` |
//! | Trivia-only edits anywhere in an open file (including outside bodies and inside large bodies) reuse cached tokens without running a full-file lex. | incremental recomputation | REQ-8017 | `tests/crates/vlie-parser-tests/tests/it/query_api/trivia_edit.rs::java_trivia_only_edits_reuse_cached_tokens` |
//! | Constructed Java fragments preserve their green trees in full parses, including operand slots. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-parser-tests/tests/it/java_make.rs::operand_contexts` |
//! | Constructed Kotlin fragments preserve their green trees in full source and script parses. | pure data structure or algorithm | REQ-8359 | `tests/crates/vlie-parser-tests/tests/it/kotlin_make.rs::expressions_preserve_labels_calls_when_entries_and_template_escapes` |
//! | The `.ungram` grammars describe the trees the parsers build, and each generated accessor returns the children of its slot. | pure data structure or algorithm | REQ-1803, REQ-1804, REQ-8056 | `tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs::java_accessors_return_the_children_of_their_slots` |
//! | No accessor panics on a tree with an error in it, and no two accessors of a node return one child. | pure data structure or algorithm | REQ-1804 | `tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs::java_accessors_share_no_child_of_a_damaged_tree` |
//! | An accessor returns nothing when the child it names is missing, and not the next child of its kind. | pure data structure or algorithm | REQ-1804 | `tests/crates/vlie-parser-tests/tests/it/ast_slots.rs::a_branch_of_a_java_statement_is_not_the_other_one` |
//! | A child behind a skipped entry of a repeated slot, or behind a node that has no slot, keeps its slot. | pure data structure or algorithm | REQ-1804 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/parser_slots.rs::a_node_without_a_slot_stands_in_the_place_of_a_child_that_is_always_there` |
//! | A Java annotation annotates the declaration that holds it, and the children of a node are read once for all its annotations. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/annotations.rs::the_children_of_a_node_are_read_once_for_all_its_annotations` |
//! | Tokens and lexer diagnostics start and end at character boundaries. | pure data structure or algorithm | REQ-1501 | `tests/crates/vlie-parser-tests/tests/it/lexer_properties.rs::tokens_and_diagnostics_stay_on_character_boundaries` |
//! | Lexing costs one pass over the text however often an unfinished construct repeats. | pure data structure or algorithm | REQ-1501 | `tests/crates/vlie-parser-tests/tests/it/lexer_properties.rs::a_repeated_unfinished_construct_is_read_once` |
//! | An edit that changes the lexer mode replaces every cached token below it. | incremental recomputation | REQ-1651 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs::a_mode_change_above_cached_tokens_reaches_all_of_them` |
//! | Checkpoints inside deeply nested Kotlin templates take less room than the text. | pure data structure or algorithm | REQ-1650 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs::checkpoints_of_deeply_nested_templates_stay_small` |
//! | A body reparse equals a full parse at every edit position in and around strings, text blocks, comments and broken code, or declines. | incremental recomputation | REQ-1039 | `tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs::every_edit_of_literals_comments_and_broken_files_matches_or_declines` |
//! | A body reparse equals a full parse or declines around the error cap. | incremental recomputation | REQ-1745 | `tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs::edits_around_the_error_cap_match_or_decline` |
//! | A body reparse equals a full parse or declines around the recursion budget. | incremental recomputation | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs::edits_around_the_recursion_budget_match_or_decline` |
//! | An edit inside a body nested in another picks the inner one, and an edit that also covers the outer body's text picks the outer one. | incremental recomputation | REQ-1693 | `tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs::java_edit_in_a_local_class_method_picks_the_inner_body` |
//! | A body reparse of a generated edit of a CST fixture equals a full parse, or declines. | incremental recomputation | REQ-9441 | `tests/crates/vlie-parser-tests/tests/it/parser_properties.rs::java_incremental_reparse_equals_a_full_parse` |
//! | Incremental `TokenCache` edits preserve exact tokens, offsets, lexer diagnostics, and checkpoints across edits. | incremental recomputation | REQ-1650 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs::sequential_edits_preserve_exact_equivalence_and_checkpoints` |
//! | Every declaration kind that carries modifiers has a row in the modifier table for each context it can appear in. | pure data structure or algorithm | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/modifier.rs::modifier_table_has_a_row_for_every_declaration_kind` |
//! | Text block stripping decides trailing whitespace and inconsistent indentation as `String::stripIndent` does. | pure data structure or algorithm | REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::stripped_closing_line_and_content_trailers_count` |
//! | The end of a Java file is reported after the errors before it. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/java_declaration_recovery.rs::the_end_of_the_file_is_reported_after_an_error_before_it` |
//! | A lexical error in a closed comment ends no file early. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/java_declaration_recovery.rs::an_error_in_a_closed_comment_leaves_the_end_of_the_file_alone` |
//! | Both parse modes read a Java body whose opening brace is missing up to its closing one. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/java_declaration_recovery.rs::a_body_without_its_brace_is_read_whole` |
//! | A comma beside a missing name stands for a Java variable. | pure data structure or algorithm | — | `tests/crates/vlie-parser-tests/tests/it/java_declaration_recovery.rs::a_comma_stands_for_a_variable_without_a_name` |
//! | A rejected `var` array reports the `;` missing after it once, past an error in its initializer. | pure data structure or algorithm | REQ-4101 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs::a_rejected_var_array_reports_its_missing_semicolon_once` |
//! | The root traversal frame survives every pop. | pure data structure or algorithm | REQ-7605 | `tests/crates/vlie-parser-tests/tests/it/syntax_contracts/syntax_context.rs::syntax_validator_frame_stack_preserves_root` |
//! | Built-in checks complete on arbitrary and mutated source trees. | property over generated input | REQ-7605 | `tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs::syntax_validator_handles_malformed_sources` |
//! | A check emits identical diagnostics inside and outside the full check set. | pure data structure or algorithm | REQ-1862 | `tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs::syntax_validator_checks_are_independent` |
//! | Repeated walks give identical sorted diagnostics. | pure data structure or algorithm | REQ-1863 | `tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs::syntax_validator_output_is_deterministic` |
//! | The syntax validator collects more than 100 findings. | pure data structure or algorithm | REQ-1273, REQ-1864 | `tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs::syntax_validator_diagnostics_are_uncapped` |
//! | Java expressions survive `MAX_DEPTH` nesting on the default thread stack, stay lossless past the limit and preserve following declarations. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs::java_parser_survives_max_depth_nested_expressions_on_default_stack` |
//! | Java statements survive `MAX_DEPTH` nesting on the default thread stack, stay lossless past the limit and preserve following declarations. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs::java_parser_survives_max_depth_nested_statements_on_default_stack` |
//! | Kotlin expressions survive `MAX_DEPTH` nesting on the default thread stack, stay lossless past the limit and preserve following declarations. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs::kotlin_parser_survives_max_depth_nested_expressions_on_default_stack` |
//! | Kotlin statements survive `MAX_DEPTH` nesting on the default thread stack, stay lossless past the limit and preserve following declarations. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs::kotlin_parser_survives_max_depth_nested_statements_on_default_stack` |
//! | Orphaned Java `case`/`default` switch groups inside a block report `J01076` once and wrap all trailing switch groups in one `ERROR` node. | pure data structure or algorithm | REQ-4176 | `tests/crates/vlie-parser-tests/tests/it/deep_nesting_default_stack.rs::java_orphaned_switch_groups_wrap_all_groups_in_one_error` |
//! | `diet_cst` and `full_cst` reuse on unchanged inputs, rerun on mutation, and backdate downstream diagnostic queries on identical resets. | incremental recomputation | REQ-8153 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::diet_and_full_cst_reuse_mutate_and_backdate_on_identical_reset` |
//! | Cancellation during a parse query unwinds cleanly via `salsa::Cancelled` and leaves the database usable. | concurrency and cancellation | REQ-9420 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::parse_query_cancellation_unwinds_cleanly_and_db_recovers` |
//! | `set_diet_capacity` and `set_memo_capacity` evict excess LRU memos on sweep and restore reuse capacity without altering parse results. | incremental recomputation | REQ-9897 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::diet_capacity_and_memo_budget_control_eviction_and_keep_results` |
//! | `syntax_diagnostics` gates Java `< V21` semicolons and stamps `JavacStage` (`Lexer`, `Syntax`, `Attribution`) on Java findings. | pure data structure or algorithm | REQ-1273, REQ-3915 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::java_extraneous_semicolon_version_gating_and_javac_stage_tagging` |
//! | `syntax_diagnostics` gates Kotlin `KDuplicateSuspendModifier` and `KNullableTypeMultiple` by target compiler version and `check_enabled`. | configuration | REQ-3915 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::kotlin_version_gating_and_check_enabled_toggle_in_syntax_diagnostics` |
//! | `syntax_diagnostics` suppresses empty-range syntax-check findings at offsets already reported by a parser error. | pure data structure or algorithm | REQ-1273 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::empty_range_syntax_check_finding_suppressed_at_parser_error_offset` |
//! | Java `diet_cst` matches `full_cst` outside skipped stubs for valid and broken files. | pure data structure or algorithm | REQ-1681 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::diet_cst_matches_full_cst_outside_skipped_bodies_for_valid_and_broken_java` |
//! | Kotlin `diet_cst` matches `full_cst` outside skipped stubs for valid and broken files and scripts. | pure data structure or algorithm | REQ-1681 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::diet_cst_matches_full_cst_outside_skipped_bodies_for_valid_and_broken_kotlin` |
//! | Generated valid and broken Java and Kotlin inputs preserve diet-vs-full CST parity outside skipped stubs. | property over generated input | REQ-1681, REQ-9441 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::generated_broken_java_and_kotlin_diet_matches_full_outside_stubs` |
//! | Kotlin lookahead token reads scale linearly and enforce the 512-token type-argument speculation limit. | pure data structure or algorithm | REQ-8530 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::kotlin_lookahead_token_reads_scale_linearly_and_enforce_512_token_type_arg_limit` |
//! | Kotlin incremental reparse matches full parse or declines on deterministic error-bordered edits in full and diet modes. | incremental recomputation | REQ-1039 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::kotlin_incremental_reparse_with_errors_on_both_sides_deterministic` |
//! | Generated Kotlin edits with syntax errors on both sides match full parse or decline and exercise the incremental path. | property over generated input | REQ-1039, REQ-9441 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::kotlin_incremental_reparse_with_errors_on_both_sides_matches_or_declines` |
//! | Kotlin single-token deletions and duplications stay lossless, respect the error cap, and keep trailing declarations in full and diet modes. | pure data structure or algorithm | REQ-1185, REQ-1745 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::kotlin_single_token_deletion_and_duplication_stay_lossless_and_keep_trailing_decl` |
//! | Kotlin depth-limit entries emit `KInternalLimit` and stay lossless on a 2 MiB stack. | error path that no source file can reach | REQ-9889 | `tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs::kotlin_depth_exceeded_entries_stay_lossless_and_emit_internal_limit` |
//! | Canonical Java and Kotlin token-soup vocabularies cover every lexer keyword, delimiter, and operator `SyntaxKind`. | pure data structure or algorithm | REQ-9441 | `tests/crates/vlie-parser-tests/tests/it/parser_properties.rs::canonical_token_soup_covers_every_java_and_kotlin_keyword_and_operator` |

pub mod analysis;
pub mod ast;
pub use vlie_documentation_comment as doc_comment;
/// Work counters for lexing, parsing, and syntax checks.
pub mod counters {
    pub use vlie_lexing::counters::{FILES_LEXED, TOKENS_LEXED};
    pub use vlie_syntax::counters::{
        DIET_PARSES, EVENTS_DISCARDED, FULL_PARSES, PARSE_EVENTS, POSITION_STEPS, ROLLBACKS,
        SYNTAX_CHECK_FILES, SYNTAX_CHECK_VISITS,
    };

    /// All lexing, parsing, and syntax-check work counters in pipeline order.
    pub fn snapshot() -> Vec<vlie_runtime::counters::WorkCount> {
        let mut counts = vlie_lexing::counters::snapshot();
        counts.extend(vlie_syntax::counters::snapshot());
        counts
    }
}
pub use vlie_lexing::lexer;
pub use vlie_syntax::line_index;
pub mod parser;
pub use vlie_syntax::positioning;
pub mod queries;
pub use vlie_lexing::token_cache;
pub use vlie_syntax::structural;

pub use lexer::java::token_stream;
pub use lexer::kotlin_literal::{identifier_name, kotlin_string_ref_name};
pub use lexer::{LexOutput, Token};
pub use line_index::LineIndex;
pub use parser::core::MAX_ERRORS_PER_FILE;
pub use parser::reparse::{
    Language, TextEdit, apply_edits, find_reparse_boundary, incremental_reparse,
};
pub use parser::{
    AstNode, Diagnostic, Parse, ParseMode, SyntaxElement, SyntaxNode, SyntaxToken, VlieLang,
    is_java_module_info_path, parse_java, parse_java_at, parse_java_module, parse_kotlin,
    parse_kotlin_script,
};
pub use queries::parse_text;
pub use vlie_diagnostics::DiagnosticKind;
