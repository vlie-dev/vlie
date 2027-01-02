// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free Java/Kotlin CST formatting, comment attachment, ranges, and
//! canonical import layout (SPC-0340).
//!
//! Salsa-free document-IR formatter and language-agnostic Wadler-Lindig
//! printer for Java and Kotlin (`SPC-0340`).
//!
//! `vlie-formatter` operates strictly outside Salsa (`SPC-0110`): callers pass
//! either raw source text (via [`format_source`]) or an already-parsed
//! [`SyntaxNode`] (via [`format_node_with_source`], [`format_range`], and
//! [`line_indentation`]). Language-specific frontends lower the Java or Kotlin
//! CST into a `vlie_format_document::ir::FormatElement` intermediate representation with lossless
//! comment attachment (`REQ-1421`, `REQ-8203`) and verbatim `ERROR`/literal
//! preservation (`REQ-1422`), and the language-agnostic printer in `vlie_format_document::printer`
//! handles line breaking (`REQ-8207`), indentation, `BestFitting`
//! selection (`REQ-8217`), and `LineSuffix` flushing.
//!
//! # Testing
//!
//! The public API unit tests in `tests/crates/vlie-formatter-tests/` use
//! in-memory source strings and parsed CSTs. Document construction and
//! rendering decisions belong to `vlie-format-document` and its own
//! companion tests. The formatter has no system
//! ports requiring mocks. Fixture pairs in `tests/fixtures/` additionally
//! guard whole-file and range output. Fixture-driven tests and the large
//! stack-safety tests supplement focused tests of layout decisions.
//! Internal dispatch and recovery guards are exercised through valid and
//! recovered CSTs. Whole-file fixture comparisons and range snapshots are
//! fixture-backed, not counted as focused unit tests. The crate has no
//! incremental database or protocol surface.
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Formatting is idempotent. | a pure data structure or algorithm | REQ-1420 | `tests/it/formatting.rs::fixtures_match_their_golds` |
//! | Where lines break never changes the code, at any line width. | a pure data structure or algorithm | REQ-1420, REQ-8207 | `tests/it/formatting.rs::fixtures_keep_their_code_at_every_width` |
//! | Whitespace between tokens never decides what the output says. | a property over generated input | REQ-1420 | `tests/it/properties.rs::other_whitespace_between_tokens_keeps_the_code` |
//! | Generated Java programs keep their tokens, comments and tree. | a property over generated input | REQ-1420, REQ-1421 | `tests/it/properties.rs::java_formatting_is_idempotent_and_preserves_comments` |
//! | Generated Kotlin programs keep their tokens, comments and tree. | a property over generated input | REQ-1420, REQ-1421 | `tests/it/properties.rs::kotlin_formatting_is_idempotent_and_preserves_comments` |
//! | A comment at any Java token boundary stays, in order. | a property over generated input | REQ-1421, REQ-8203 | `tests/it/properties.rs::a_comment_at_any_java_token_boundary_survives` |
//! | A comment at any Kotlin token boundary stays, in order. | a property over generated input | REQ-1421, REQ-8203 | `tests/it/properties.rs::a_comment_at_any_kotlin_token_boundary_survives` |
//! | A comment attaches to its nearest meaningful node. | a pure data structure or algorithm | REQ-8203 | `tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs::comments_attach_to_what_they_describe` |
//! | An inline comment before closing punctuation belongs to what the punctuation closes. | a pure data structure or algorithm | REQ-8203 | `tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs::inline_comments_attach_inside_their_punctuation` |
//! | A comment inside a recovery region prints in its byte-exact source span. | a pure data structure or algorithm | REQ-1422 | `tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs::comments_inside_verbatim_regions_stay_unattached` |
//! | CST traversal maps every significant token and comment across empty nodes. | a pure data structure or algorithm | REQ-1421, REQ-1424 | `tests/it/comment_attachment.rs::kotlin_and_java_source_map_keeps_comments_and_significant_tokens` |
//! | Field range formatting excludes leading trivia and empty nodes emit no spans. | a pure data structure or algorithm | REQ-1424 | `tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs::trimmed_ranges_hold_no_trivia` |
//! | A Java `ERROR` region prints byte-identical. | a property over generated input | REQ-1422 | `tests/it/properties.rs::java_error_regions_are_preserved_verbatim` |
//! | A Kotlin `ERROR` region prints byte-identical. | a property over generated input | REQ-1422 | `tests/it/properties.rs::kotlin_error_regions_are_preserved_verbatim` |
//! | An unfinished Java file loses nothing. | a property over generated input | REQ-1421, REQ-1422 | `tests/it/properties.rs::an_unfinished_java_file_keeps_its_code` |
//! | An unfinished Kotlin file loses nothing. | a property over generated input | REQ-1421, REQ-1422 | `tests/it/properties.rs::an_unfinished_kotlin_file_keeps_its_code` |
//! | A region beside the block of a lambda prints each comment once. | a pure data structure or algorithm | REQ-1421 | `tests/it/formatting.rs::a_region_beside_the_block_of_a_lambda_prints_each_comment_once` |
//! | A file that ends inside a comment or literal gets no line break there. | a pure data structure or algorithm | REQ-1421, REQ-1422 | `tests/it/formatting.rs::a_file_that_ends_inside_a_token_gets_no_final_line_break` |
//! | The source map follows the source order. | a pure data structure or algorithm | REQ-1424 | `tests/it/formatting.rs::source_map_follows_source_order_across_deferred_comments` |
//! | Deep nesting never overflows the stack. | a pure data structure or algorithm | REQ-9889 | `tests/it/formatting.rs::deep_nesting_formats_without_overflowing_the_stack` |
//! | A Java range edit stays in its statement. | a pure data structure or algorithm | REQ-1424, REQ-8206 | `tests/it/range.rs::java_range_fixture_matches_gold` |
//! | A Kotlin range edit stays in its statement. | a pure data structure or algorithm | REQ-1424, REQ-8206 | `tests/it/range.rs::kotlin_range_fixture_matches_gold` |
//! | A cursor at a token boundary selects the next declaration and at EOF the last token. | a pure data structure or algorithm | REQ-8206 | `tests/it/range.rs::a_cursor_at_a_token_boundary_prefers_the_next_token_and_at_eof_keeps_the_last` |
//! | A range request at any token keeps the code of the file. | a property over generated input | REQ-1421, REQ-1424 | `tests/it/range.rs::a_request_at_any_token_keeps_the_code` |
//! | A range request in broken code stays in the broken region. | a pure data structure or algorithm | REQ-1422, REQ-1424 | `tests/it/range.rs::a_request_in_a_broken_region_stays_in_the_region` |
//! | A tokenless line has zero target indentation. | a pure data structure or algorithm | REQ-9860 | `tests/it/range.rs::a_line_without_any_token_has_zero_target_indentation` |
//! | A line's target indentation is the formatter's. | a pure data structure or algorithm | REQ-9860 | `tests/it/range.rs::line_indentation_matches_formatter_indent_for_java_and_kotlin` |
//! | A spliced region takes the formatter's layout on the file's indentation. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_replaced_region_is_laid_out_on_the_files_indentation` |
//! | A splice inside verbatim text has no edit. | a pure data structure or algorithm | REQ-1422, REQ-8359 | `tests/it/splice.rs::a_region_inside_verbatim_text_gives_no_edit` |
//! | A blank line in a spliced region gets no indentation. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_blank_line_in_a_region_gets_no_indentation` |
//! | A splice range that is no range of the text has no edit. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_region_that_is_no_range_of_the_text_gives_no_edit` |
//! | Java static imports sort last, or first where the setting says so. | a pure data structure or algorithm | REQ-3313, REQ-9934 | `tests/crates/vlie-formatter-tests/tests/it/import_layout_contract.rs::java_statics_can_sort_before_the_type_imports` |
//! | Kotlin alias imports sort by path, or last where the setting says so. | a pure data structure or algorithm | REQ-3313 | `tests/crates/vlie-formatter-tests/tests/it/import_layout_contract.rs::kotlin_aliases_can_sort_into_a_trailing_section` |
//! | Import section precedence overrides path order across all placement settings. | a pure data structure or algorithm | REQ-3313 | `tests/it/import_layout_contract.rs::import_section_precedence_overrides_path_order` |
//! | Whole-file whitespace options respect source line endings and preserve retained blank-line trivia. | a pure data structure or algorithm | REQ-8208 | `tests/it/formatting.rs::whole_document_whitespace_options_preserve_layout_trivia` |
//! | Whole-file whitespace options preserve literal, comment and recovery spans. | a pure data structure or algorithm | REQ-8208, REQ-1422 | `tests/it/formatting.rs::whitespace_options_preserve_literal_comment_and_recovery_spans` |
//! | Java array dimension annotations are separated from their brackets at a fixed point. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_type_use_annotation_keeps_spaces_between_array_dimensions` |
//! | Java binary chains break before each operator. | a pure data structure or algorithm | REQ-8207 | `tests/it/frontend_decisions.rs::java_multi_operator_chain_breaks_before_each_operator` |
//! | Kotlin arithmetic and boolean expressions break on their respective ASI-safe sides. | a pure data structure or algorithm | REQ-8207 | `tests/it/frontend_decisions.rs::kotlin_arithmetic_and_boolean_chains_break_on_opposite_sides` |
//! | Java call chains wrap multi-dot links and keep single-dot links tight. | a pure data structure or algorithm | REQ-8211 | `tests/it/frontend_decisions.rs::java_chained_calls_break_before_dots_but_a_single_dot_stays` |
//! | Sibling items retain at most one blank line. | a pure data structure or algorithm | REQ-8207 | `tests/it/frontend_decisions.rs::shared_sequence_keeps_at_most_one_blank_line_between_members` |
//! | Kotlin declaration spacing distinguishes type annotations from delegation. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_type_annotations_and_supertype_colons_have_different_spacing` |
//! | Java declaration and parameter annotations use different line breaks. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_annotations_stand_on_own_lines_for_declarations` |
//! | Overlapping range requests produce a single edit. | a pure data structure or algorithm | REQ-9859 | `tests/it/range.rs::overlapping_range_requests_merge_to_one_edit` |
//! | One unisolatable splice does not affect the positions of its neighbors. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::splice_keeps_region_order_and_an_unisolatable_region_has_its_own_none` |
//! | Each import kind renders its language-specific syntax. | a pure data structure or algorithm | REQ-3313 | `tests/it/import_layout_contract.rs::import_statements_render_each_supported_kind` |
//! | Empty files have no layout output or source map. | a pure data structure or algorithm | REQ-8208 | `tests/it/formatting.rs::empty_input_has_no_text_or_mapping_in_both_languages` |
//! | Another language is an error that names it. | an error path that no source file can reach | — | `tests/it/formatting.rs::other_languages_are_an_error` |
//! | Java ternary expressions break before both operators. | a pure data structure or algorithm | REQ-8207 | `tests/it/frontend_decisions.rs::java_ternary_breaks_before_both_operators` |
//! | Kotlin safe-call chains break before dots and retain tight single links. | a pure data structure or algorithm | REQ-8211 | `tests/it/frontend_decisions.rs::kotlin_safe_calls_break_with_dots_but_single_links_remain_tight` |
//! | Delimited argument lists wrap each argument when width is exceeded. | a pure data structure or algorithm | REQ-8207 | `tests/it/frontend_decisions.rs::shared_delimited_lists_wrap_each_argument_when_width_is_exceeded` |
//! | Java root separates packages import sections and types. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_root_separates_packages_import_sections_and_types` |
//! | Kotlin root separates packages imports and function declarations. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_root_separates_packages_imports_and_function_declarations` |
//! | Java annotation arguments keep commas and equals distinct. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_annotation_arguments_keep_commas_and_equals_distinct` |
//! | Java contextual non sealed modifier is one unit. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_contextual_non_sealed_modifier_is_one_unit` |
//! | Java annotation type keyword is tight. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_annotation_type_keyword_is_tight` |
//! | Java declaration names stay with type parameters and parameter lists. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_declaration_names_stay_with_type_parameters_and_parameter_lists` |
//! | Java varargs and array types have a space before the name. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_varargs_and_array_types_have_a_space_before_the_name` |
//! | Java explicit type arguments stay next to the method name. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_explicit_type_arguments_stay_next_to_the_method_name` |
//! | Java enhanced for and assert use spaced colons. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_enhanced_for_and_assert_use_spaced_colons` |
//! | Java postfix and method reference operators are tight. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_postfix_and_method_reference_operators_are_tight` |
//! | Java array initializers have spaced edges and wrap items. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_array_initializers_have_spaced_edges_and_wrap_items` |
//! | Java enum entries and members have distinct spacing. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_enum_entries_and_members_have_distinct_spacing` |
//! | Java if ladder and try clauses stay on closing brace line. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_if_ladder_and_try_clauses_stay_on_closing_brace_line` |
//! | Java module body directives are independent items. | a pure data structure or algorithm | — | `tests/it/frontend_decisions.rs::java_module_body_directives_are_independent_items` |
//! | Kotlin generic functions and extension receivers keep their spacing. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_generic_functions_and_extension_receivers_keep_their_spacing` |
//! | Kotlin decl annotations are separate from parameter annotations. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_decl_annotations_are_separate_from_parameter_annotations` |
//! | Kotlin bound and unbound callable references keep correct gaps. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_bound_and_unbound_callable_references_keep_correct_gaps` |
//! | Kotlin range and nullable operators stay tight. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_range_and_nullable_operators_stay_tight` |
//! | Kotlin lambda body has flat and expanded layouts. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_lambda_body_has_flat_and_expanded_layouts` |
//! | Kotlin trailing lambda has a space after the call. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_trailing_lambda_has_a_space_after_the_call` |
//! | Kotlin when entry negated keywords keep the bang adjacent. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_when_entry_negated_keywords_keep_the_bang_adjacent` |
//! | Kotlin index arguments are separated but brackets stay tight. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_index_arguments_are_separated_but_brackets_stay_tight` |
//! | Kotlin labels and labeled jumps stay adjacent. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_labels_and_labeled_jumps_stay_adjacent` |
//! | Kotlin enum entries and members have distinct spacing. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_enum_entries_and_members_have_distinct_spacing` |
//! | Kotlin scripts treat top level calls as items. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_scripts_treat_top_level_calls_as_items` |
//! | Kotlin string template whitespace is verbatim. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_string_template_whitespace_is_verbatim` |
//! | Kotlin elvis breaks before its operator and infix breaks after. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_elvis_breaks_before_its_operator_and_infix_breaks_after` |
//! | Kotlin property accessors are indented relative to property. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_property_accessors_are_indented_relative_to_property` |
//! | Kotlin empty lambda is tight and header only lambda has no body indent. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_empty_lambda_is_tight_and_header_only_lambda_has_no_body_indent` |
//! | A comment-only Kotlin root preserves its normalized comment text and source order. | a pure data structure or algorithm | REQ-8203 | `tests/it/comment_attachment.rs::kotlin_comment_only_root_owns_dangling_comments_in_source_order` |
//! | Parsing entry points report unsupported languages and format supported source. | an error path that no source file can reach | — | `tests/it/formatting.rs::parser_entry_point_rejects_unsupported_language` |
//! | A splice deletion at a file edge removes only surrounding trivia. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_splice_deletion_at_a_file_edge_removes_only_layout_trivia` |
//! | A deletion inside an ordinary identifier has no isolatable span. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_deletion_inside_an_ordinary_identifier_cannot_isolate_a_span` |
//! | A replaced region dedents lines relative to its first token. | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::a_spliced_region_rebases_dedented_lines_relative_to_its_first_token` |
//! | Multiple trailing lambdas remain separated in a recovered call. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_recovered_trailing_lambda_sequence_keeps_every_lambda_separated` |
//! | Java generic method annotations keep a separating space after the type parameters. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::java_generic_method_keeps_annotation_after_type_parameters` |
//! | Kotlin property accessors retain a following semicolon. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_property_accessors_preserve_the_following_semicolon` |
//! | A Kotlin empty when body remains compact. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::kotlin_empty_when_body_remains_compact` |
//! | An unfinished empty Java body keeps its trailing comment. | a pure data structure or algorithm | REQ-1421, REQ-8203 | `tests/it/frontend_decisions.rs::java_unclosed_empty_body_retains_its_line_comment_and_final_break` |
//! | Comment newlines normalize both CRLF and bare CR. | a pure data structure or algorithm | REQ-1421 | `tests/it/comment_attachment.rs::multiline_comment_normalizes_crlf_and_lone_carriage_return` |
//! | Leading comments of direct recovery tokens retain separate source spans. | a pure data structure or algorithm | REQ-1421, REQ-1422 | `tests/it/comment_attachment.rs::a_comment_leading_a_direct_recovery_token_keeps_its_own_mapping` |
//! | Detached comment-only fragments preserve their dangling comment. | a pure data structure or algorithm | REQ-1421 | `tests/it/comment_attachment.rs::a_detached_comment_only_fragment_formats_without_an_owner_token` |
//! | Untrimmed final newline insertion preserves existing blank lines. | a pure data structure or algorithm | REQ-8208 | `tests/it/formatting.rs::requested_final_newline_does_not_trim_existing_blank_lines` |
//! | Untrimmed whitespace keeps its association across deferred comments. | a pure data structure or algorithm | REQ-8208 | `tests/it/formatting.rs::untrimmed_whitespace_remains_attached_to_a_deferred_comment` |
//! | A blank-line probe that reparses into recovery has no target indentation. | a pure data structure or algorithm | REQ-9860 | `tests/it/range.rs::a_blank_line_probe_that_reenters_recovery_has_no_indentation` |
//! | Indentation inside a multiline mapped span uses its mapped end. | a pure data structure or algorithm | REQ-9860 | `tests/it/range.rs::indentation_inside_multiline_verbatim_text_uses_its_mapped_end` |
//! | Leading byte order marks have independent mapped spans. | a pure data structure or algorithm | REQ-1420 | `tests/it/formatting.rs::a_leading_byte_order_mark_has_its_own_span_and_no_separator` |
//! | Repaired siblings use general callable-reference and closing-brace spacing. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::recovered_siblings_keep_general_reference_and_closing_brace_spacing` |
//! | Repaired operator and call nodes without links preserve their operand. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::a_repaired_call_or_operator_without_its_operator_keeps_the_operand` |
//! | Repaired expression operands remain separated when operators are absent. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::repaired_expression_siblings_without_operator_tokens_remain_separated` |
//! | Repaired string pieces and lambdas preserve their contents. | a pure data structure or algorithm | REQ-1422 | `tests/it/frontend_decisions.rs::repaired_string_pieces_and_lambda_without_opener_keep_their_contents` |
//! | Mixed line endings preserve at most one blank line between members. | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::mixed_line_endings_preserve_one_blank_line_between_members` |
//! | Mismatched verbatim source falls back to CST text | a pure data structure or algorithm | REQ-1422 | `tests/it/frontend_decisions.rs::mismatched_verbatim_source_falls_back_to_cst_text` |
//! | Non-layout source gaps do not restore trailing whitespace | a pure data structure or algorithm | REQ-8208 | `tests/it/formatting.rs::retaining_trailing_whitespace_skips_form_feed_gaps` |
//! | A deferred final comment retains its text and source offsets | a pure data structure or algorithm | REQ-1421, REQ-8208 | `tests/it/formatting.rs::deferred_comment_past_the_final_token_keeps_its_text` |
//! | A child range ignores a cursor before its byte range | a pure data structure or algorithm | REQ-1424 | `tests/it/range.rs::range_formatting_on_a_child_ignores_a_cursor_before_its_start` |
//! | A moved separator inside a mismatched character prevents an edit | a pure data structure or algorithm | REQ-1424 | `tests/it/range.rs::range_formatting_rejects_a_moved_separator_inside_a_mismatched_character` |
//! | Trivia-only verbatim nodes allow a whitespace deletion | a pure data structure or algorithm | REQ-8359 | `tests/it/splice.rs::trivia_only_verbatim_nodes_do_not_protect_deletion_points` |
//! | Recovered newline tokens count only adjacent CRLF as one newline | a pure data structure or algorithm | REQ-1420 | `tests/it/frontend_decisions.rs::a_recovered_newline_token_counts_crlf_only_when_adjacent` |
//! | Generated disjoint range selections preserve unselected members | a property over generated input | REQ-1424, REQ-8206 | `tests/it/properties.rs::generated_disjoint_member_ranges_change_only_the_selected_members` |
//! | Generated arithmetic splices preserve surrounding whitespace | a property over generated input | REQ-8359 | `tests/it/properties.rs::generated_arithmetic_splices_do_not_copy_surrounding_layout` |
//! | Generated Unicode and moved comments preserve their byte spans | a property over generated input | REQ-1421, REQ-1420 | `tests/it/properties.rs::generated_whole_file_maps_preserve_unicode_text_and_deferred_comments` |
//! | Splice line endings preserve multiline literal bytes | a pure data structure or algorithm | REQ-1422, REQ-8359 | `tests/it/splice.rs::splice_rebases_layout_line_endings_without_changing_multiline_literal_bytes` |
//! | Splices copy comments in printed order with original line endings | a pure data structure or algorithm | REQ-1421, REQ-8359 | `tests/it/splice.rs::splice_copies_comments_in_printed_order_with_their_original_line_endings` |
//! | Generated call lists count their prefix and closing delimiter in both languages | a property over generated input | REQ-8207 | `tests/it/properties.rs::generated_call_lists_count_the_prefix_and_closing_delimiter_at_the_width_limit` |

mod comments;
mod cst;
pub mod imports;
mod java;
mod kotlin;
pub mod range;
pub mod splice;

use text_size::{TextRange, TextSize};
use thiserror::Error;
use vlie_core::Language;
use vlie_format_document::{LayoutOptions, ir, printer};
pub use vlie_format_document::{Printed, SourceMapEntry};
use vlie_syntax::{ParseMode, SyntaxNode};

pub use range::{format_range, line_indentation};
pub use vlie_core::IndentStyle;

/// Formatting options controlling layout and whole-document whitespace (`REQ-8208`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FormatOptions {
    /// Whether indentation uses spaces or tabs.
    pub indent_style: IndentStyle,
    /// Number of columns per indentation level (default: `4`).
    pub indent_width: u8,
    /// Maximum target line width in columns (default: `120`).
    pub line_width: u16,
    /// Trim trailing whitespace in layout trivia.
    pub trim_trailing_whitespace: bool,
    /// Insert a final newline in a nonempty complete document.
    pub insert_final_newline: bool,
    /// Trim extra newlines at the end of a complete document.
    pub trim_final_newlines: bool,
    /// How imports are ordered and grouped.
    pub imports: imports::ImportLayout,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            indent_style: IndentStyle::Spaces,
            indent_width: 4,
            line_width: 120,
            trim_trailing_whitespace: true,
            insert_final_newline: true,
            trim_final_newlines: true,
            imports: imports::ImportLayout::default(),
        }
    }
}

impl FormatOptions {
    /// Builds options from the three layout settings.
    #[must_use]
    pub const fn new(indent_style: IndentStyle, indent_width: u8, line_width: u16) -> Self {
        Self {
            indent_style,
            indent_width,
            line_width,
            trim_trailing_whitespace: true,
            insert_final_newline: true,
            trim_final_newlines: true,
            imports: imports::ImportLayout::new(
                vlie_core::StaticImports::Last,
                vlie_core::AliasImports::Sorted,
            ),
        }
    }

    /// Returns these options with `imports` as the import layout.
    #[must_use]
    pub const fn with_imports(mut self, imports: imports::ImportLayout) -> Self {
        self.imports = imports;
        self
    }
}

/// The spans whose text lies in `range` of `source`, by index. `None` when
/// part of the text there has no span of its own, as inside a verbatim region:
/// an edit made from the others would delete it.
fn spans_covering(
    source: &str,
    spans: &[[SourceMapEntry; 2]],
    range: TextRange,
) -> Option<std::ops::Range<usize>> {
    let blank = |from: TextSize, to: TextSize| {
        source
            .get(usize::from(from)..usize::from(to))
            .is_some_and(|gap| gap.trim_ascii().is_empty())
    };
    let first = spans.partition_point(|[start, _]| start.source_offset < range.start());
    let after = spans.partition_point(|[_, end]| end.source_offset <= range.end());
    let mut covered = range.start();
    for [start, end] in spans.get(first..after)? {
        if !blank(covered, start.source_offset) {
            return None;
        }
        covered = end.source_offset;
    }
    blank(covered, range.end()).then_some(first..after)
}

/// A single byte-range replacement produced by formatting.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextEdit {
    /// Byte range in the original source text replaced by [`Self::new_text`].
    pub range: TextRange,
    /// Replacement text.
    pub new_text: String,
}

/// Errors returned when formatting cannot run for the requested input.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FormatError {
    /// Formatting is not supported for this language.
    #[error("Vlie formats Java and Kotlin files, not {0:?}")]
    UnsupportedLanguage(Language),
}

/// Formats the already-parsed CST root node of `source` into formatted text
/// plus a source map.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_node_with_source(
    root: &SyntaxNode,
    source: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    let comments = comments::Comments::from_root(root);
    let mut printed = format_with_comments(root, source, language, options, &comments)?;
    if !(options.trim_trailing_whitespace
        && options.insert_final_newline
        && options.trim_final_newlines)
    {
        apply_whitespace(
            source,
            &mut printed,
            options,
            cst::ends_open(root, language),
        );
    }
    Ok(printed)
}

/// Split layout trivia into the horizontal text before each logical line
/// ending and the remaining unterminated horizontal text. CRLF counts once.
fn trivia_lines(mut trivia: &str) -> (Vec<&str>, &str) {
    let mut lines = Vec::new();
    while let Some(at) = trivia.find(['\r', '\n']) {
        lines.push(&trivia[..at]);
        let ending = if trivia[at..].starts_with("\r\n") {
            2
        } else {
            1
        };
        trivia = &trivia[at + ending..];
    }
    (lines, trivia)
}

/// Pair retained line endings from left to right. When several source blank
/// lines collapse into one, the first blank line supplies its whitespace.
fn retain_gap<'a>(
    source: &'a str,
    output: &str,
    offset: usize,
    insertions: &mut Vec<(usize, &'a str)>,
) {
    // Every unmapped output gap consists of printer-generated layout trivia.
    if !source.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
        return;
    }
    let (lines, _) = trivia_lines(source);
    for ((at, _), whitespace) in output.match_indices('\n').zip(lines) {
        if !whitespace.is_empty() {
            insertions.push((offset + at, whitespace));
        }
    }
}

/// Restore only unmapped layout trivia, leaving literal, comment and
/// recovery spans byte-identical.
fn apply_whitespace(source: &str, printed: &mut Printed, options: &FormatOptions, ends_open: bool) {
    let mut insertions = Vec::new();
    if !options.trim_trailing_whitespace {
        // Pair gaps by their preceding mapped text, rather than assuming
        // source and output have the same ordering (line suffixes can move).
        let spans = printed.spans();
        let mut gaps: Vec<_> = spans
            .iter()
            .enumerate()
            .map(|(index, [start, end])| {
                let next_source = spans
                    .get(index + 1)
                    .map(|[next, _]| usize::from(next.source_offset));
                (
                    usize::from(start.output_offset),
                    usize::from(end.output_offset),
                    usize::from(end.source_offset),
                    next_source,
                )
            })
            .collect();
        gaps.sort_unstable_by_key(|(start, _, _, _)| *start);
        if let (Some([start, _]), Some((first_output, _, _, _))) = (spans.first(), gaps.first()) {
            retain_gap(
                &source[..usize::from(start.source_offset)],
                &printed.code[..*first_output],
                0,
                &mut insertions,
            );
        }
        for pair in gaps.windows(2) {
            let (_, end_output, end_source, next_source) = &pair[0];
            let (next_output, _, _, _) = &pair[1];
            if let Some(next_source) = next_source
                && end_source <= next_source
                && end_output <= next_output
            {
                retain_gap(
                    &source[*end_source..*next_source],
                    &printed.code[*end_output..*next_output],
                    *end_output,
                    &mut insertions,
                );
            }
        }
    }

    // EOF is bounded independently in both coordinate spaces: a delayed
    // comment may be the last printed span but not the last source span.
    let source_end = printed
        .source_map
        .iter()
        .map(|entry| usize::from(entry.source_offset))
        .max()
        .unwrap_or(0);
    let output_end = printed
        .source_map
        .iter()
        .map(|entry| usize::from(entry.output_offset))
        .max()
        .unwrap_or(0);
    if !ends_open
        && source[source_end..]
            .trim_matches([' ', '\t', '\r', '\n'])
            .is_empty()
        && printed.code[output_end..]
            .trim_matches([' ', '\t', '\r', '\n'])
            .is_empty()
    {
        let (lines, tail) = trivia_lines(&source[source_end..]);
        let protected_tail = &printed.code[printed.code[..output_end]
            .trim_end_matches(['\r', '\n'])
            .len()..output_end];
        let protected = trivia_lines(protected_tail).0.len();
        let mut desired = lines.len() + protected;
        if options.insert_final_newline {
            if !options.trim_trailing_whitespace && !tail.is_empty() {
                desired += 1;
            } else if output_end > 0 {
                desired = desired.max(1);
            }
        }
        if options.trim_final_newlines {
            desired = desired.min(1);
        }
        desired = desired.saturating_sub(protected);
        printed.code.truncate(output_end);
        for index in 0..desired {
            if !options.trim_trailing_whitespace {
                if let Some(whitespace) = lines.get(index) {
                    printed.code.push_str(whitespace);
                } else {
                    // Final-newline insertion adds at most one line beyond
                    // those retained from the source.
                    printed.code.push_str(tail);
                }
            }
            printed.code.push('\n');
        }
        if !options.trim_trailing_whitespace
            && !options.insert_final_newline
            && desired == lines.len()
        {
            printed.code.push_str(tail);
        }
    }

    if !insertions.is_empty() {
        let mut code = String::new();
        let mut from = 0;
        let mut shifts = Vec::new();
        for (at, whitespace) in insertions {
            code.push_str(&printed.code[from..at]);
            code.push_str(whitespace);
            shifts.push((at, code.len() - at));
            from = at;
        }
        code.push_str(&printed.code[from..]);
        for entry in &mut printed.source_map {
            let at = usize::from(entry.output_offset);
            let before = shifts.partition_point(|(offset, _)| *offset < at);
            if let Some((_, shift)) = before.checked_sub(1).and_then(|index| shifts.get(index)) {
                entry.output_offset += TextSize::try_from(*shift)
                    .expect("invariant: formatted text fits in a TextSize");
            }
        }
        printed.code = code;
    }
}

fn format_with_comments(
    root: &SyntaxNode,
    source: &str,
    language: Language,
    options: &FormatOptions,
    comments: &comments::Comments,
) -> Result<Printed, FormatError> {
    let frontend = match language {
        Language::Java => java::format_root,
        Language::Kotlin | Language::KotlinScript => kotlin::format_root,
        other => return Err(FormatError::UnsupportedLanguage(other)),
    };
    // Both parsers can wrap a leading byte order mark in a recovery node.
    // Keep it outside declaration spacing and retain its source span.
    let children = cst::significant_children(root, comments);
    let mut body = children.as_slice();
    let mut parts = Vec::new();
    if let Some((first, rest)) = body.split_first()
        && source.get(std::ops::Range::<usize>::from(first.text_range())) == Some("\u{feff}")
    {
        parts.push(ir::source_text("\u{feff}", first.text_range()));
        body = rest;
    }
    if body.is_empty() {
        if comments.has_dangling(root) {
            parts.extend(comments.format_dangling(root));
            parts.push(ir::hard_line());
        }
    } else {
        parts.push(frontend(body, source, comments));
    }
    let doc = ir::list(parts);
    let layout = LayoutOptions::new(
        options.indent_style,
        options.indent_width,
        options.line_width,
    );
    if cst::ends_open(root, language) {
        return Ok(printer::print_fragment(&doc, &layout));
    }
    Ok(printer::print(&doc, &layout))
}

/// What ends the lines of `source`: a carriage return and a line feed where
/// one of its lines ends so, else a line feed.
pub fn line_ending(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// `text` with each of its lines ended by `ending`.
pub fn with_line_ending(text: String, ending: &str) -> String {
    if ending == "\n" {
        text
    } else {
        text.replace("\r\n", "\n").replace('\n', ending)
    }
}

/// Parses and formats raw Java or Kotlin source text outside Salsa.
///
/// # Errors
///
/// Returns [`FormatError::UnsupportedLanguage`] for languages other than
/// Java, Kotlin and Kotlin scripts.
pub fn format_source(
    source: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    format_source_at("", source, language, options)
}

/// Parses the syntax tree that the formatter uses for a logical file path.
///
/// The Java name `module-info.java` selects a module descriptor. Kotlin
/// and Kotlin scripts select their respective parser entry points.
/// Unsupported languages return an error.
fn parse_cst(path: &str, source: &str, language: Language) -> Result<SyntaxNode, FormatError> {
    Ok(match language {
        Language::Java => vlie_parser_java::parse_java_at_raw(path, source, ParseMode::Full).cst(),
        Language::Kotlin => vlie_parser_kotlin::parse_kotlin_raw(source, ParseMode::Full).cst(),
        Language::KotlinScript => {
            vlie_parser_kotlin::parse_kotlin_script_raw(source, ParseMode::Full).cst()
        }
        other => return Err(FormatError::UnsupportedLanguage(other)),
    })
}

/// Parses and formats raw source text of the file at `path`, outside Salsa.
///
/// `path` is the file's logical path or its name: a Java file named
/// `module-info.java` is read as a module descriptor, as the parse queries
/// read it, and every other path as an ordinary compilation unit.
///
/// # Errors
///
/// As [`format_source`].
pub fn format_source_at(
    path: &str,
    source: &str,
    language: Language,
    options: &FormatOptions,
) -> Result<Printed, FormatError> {
    let root = parse_cst(path, source, language)?;
    format_node_with_source(&root, source, language, options)
}
