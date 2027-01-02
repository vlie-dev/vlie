// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-independent formatting document IR and layout printer.
//!
//! The formatter lowers source syntax to this crate's document model.
//! Rendering uses only layout options and returns text and source offsets.
//!
//! # Testing
//!
//! All construction and rendering decisions use small in-memory document
//! values. Fragment rendering and token joining are exercised through the
//! formatter's public source and splice APIs as well. This crate has no
//! file, process or network ports. Source language contracts belong to the
//! formatter rather than the document layer.
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Empty and singleton lists have canonical shapes. | a pure data structure or algorithm | — | `tests/it/ir_contract.rs::empty_and_singleton_lists_have_canonical_shapes` |
//! | Line constructors distinguish all four modes. | a pure data structure or algorithm | — | `tests/it/ir_contract.rs::line_constructors_distinguish_all_four_modes` |
//! | Grouping preserves content and expansion flag. | a pure data structure or algorithm | — | `tests/it/ir_contract.rs::grouping_preserves_content_and_expansion_flag` |
//! | Suffix constructors preserve content and inline flag. | a pure data structure or algorithm | — | `tests/it/ir_contract.rs::suffix_constructors_preserve_content_and_inline_flag` |
//! | Best fitting keeps variant order and empty choices. | a pure data structure or algorithm | — | `tests/it/ir_contract.rs::best_fitting_keeps_variant_order_and_empty_choices` |
//! | Source and verbatim constructors preserve byte ranges. | a pure data structure or algorithm | — | `tests/it/ir_contract.rs::source_and_verbatim_constructors_preserve_byte_ranges` |
//! | Empty text emits no source map and does not consume a break. | a pure data structure or algorithm | REQ-1424 | `tests/it/ir_contract.rs::empty_text_emits_no_source_map_and_does_not_consume_a_break` |
//! | Leading breaks and trailing spaces emit no layout trivia. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::leading_breaks_and_trailing_spaces_emit_no_layout_trivia` |
//! | Consecutive breaks collapse to the largest requested break. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::consecutive_breaks_collapse_to_the_largest_requested_break` |
//! | A verbatim newline satisfies the final break. | a pure data structure or algorithm | REQ-1422 | `tests/it/ir_contract.rs::a_verbatim_newline_satisfies_the_final_break` |
//! | A soft line is empty at the exact width and breaks one column below. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::a_soft_line_is_empty_at_the_exact_width_and_breaks_one_column_below` |
//! | An expanded group breaks inside an otherwise flat group. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::an_expanded_group_breaks_inside_an_otherwise_flat_group` |
//! | A group counts the continuation on the current line. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::a_group_counts_the_continuation_on_the_current_line` |
//! | A group does not count the continuation after a hard break. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::a_group_does_not_count_the_continuation_after_a_hard_break` |
//! | Unicode columns and source map byte offsets are independent. | a pure data structure or algorithm | REQ-1424 | `tests/it/ir_contract.rs::unicode_columns_and_source_map_byte_offsets_are_independent` |
//! | Zero indent width uses one column in both styles. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::zero_indent_width_uses_one_column_in_both_styles` |
//! | An explicit space counts at the flat width limit. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::group_counts_an_explicit_space_at_the_width_limit` |
//! | The first line of a multiline variant must fit. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::first_line_of_multiline_variant_must_fit` |
//! | Nested choices are measured using their first variant. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::nested_choice_measures_its_first_variant` |
//! | Tab width counts in variant measurement. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::tab_width_counts_in_variant_measurement` |
//! | Variants check all lines and fall back even when none fit. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::variants_check_all_lines_and_fall_back_even_when_none_fit` |
//! | A group counts only the first line of following verbatim text. | a pure data structure or algorithm | REQ-1422 | `tests/it/ir_contract.rs::a_group_counts_only_the_first_line_of_following_verbatim_text` |
//! | Variant measures only first line of following verbatim text. | a pure data structure or algorithm | REQ-1422 | `tests/it/ir_contract.rs::variant_measures_only_first_line_of_following_verbatim_text` |
//! | Nested empty variants do not prevent a group from fitting. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::nested_empty_variants_do_not_prevent_a_group_from_fitting` |
//! | Empty text inside a variant does not take a column. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::empty_text_inside_a_variant_does_not_take_a_column` |
//! | Group breaks when exceeding line width. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::group_breaks_when_exceeding_line_width` |
//! | Best fitting picks flattest fitting variant. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::best_fitting_picks_flattest_fitting_variant` |
//! | Line suffix flushes before next hard break and eof. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::line_suffix_flushes_before_next_hard_break_and_eof` |
//! | Queued line suffixes keep their own lines at breaks and eof. | a pure data structure or algorithm | REQ-1421, REQ-8203 | `tests/it/printer.rs::queued_line_suffixes_keep_their_own_lines_at_breaks_and_eof` |
//! | Deferred suffixes preserve their own indentation and restore the requested break depth. | a pure data structure or algorithm | REQ-8203 | `tests/it/printer.rs::deferred_suffixes_restore_the_breaks_requested_indentation` |
//! | Best fitting measures suffix width at each flush. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::best_fitting_measures_suffix_width_at_each_flush` |
//! | Best fitting counts a suffix in the same line continuation. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::best_fitting_counts_a_suffix_in_the_same_line_continuation` |
//! | Best fitting rejects text that would overtake a line suffix. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::best_fitting_rejects_text_that_would_overtake_a_line_suffix` |
//! | Best fitting accounts for a suffix queued before the choice. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::best_fitting_accounts_for_a_suffix_queued_before_the_choice` |
//! | Line suffix boundary flushes only when suffix is pending. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::line_suffix_boundary_flushes_only_when_suffix_is_pending` |
//! | Line suffix inside group forces group to break. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::line_suffix_inside_group_forces_group_to_break` |
//! | An inline suffix counts in the line and forces no break. | a pure data structure or algorithm | REQ-8217 | `tests/it/printer.rs::an_inline_suffix_counts_in_the_line_and_forces_no_break` |
//! | Best fitting lets a separator pass a line suffix. | a pure data structure or algorithm | REQ-8217, REQ-8203 | `tests/it/printer.rs::best_fitting_lets_a_separator_pass_a_line_suffix` |
//! | Texts that would join get a space. | a pure data structure or algorithm | — | `tests/it/printer.rs::texts_that_would_join_get_a_space` |
//! | Texts that touch in the source stay together. | a pure data structure or algorithm | — | `tests/it/printer.rs::texts_that_touch_in_the_source_stay_together` |
//! | A separating space counts in the width. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::a_separating_space_counts_in_the_width` |
//! | No break drops the space or break after it. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::no_break_drops_the_space_or_break_after_it` |
//! | Empty line emits single blank line with no trailing spaces. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::empty_line_emits_single_blank_line_with_no_trailing_spaces` |
//! | Tabs indent style emits tabs. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::tabs_indent_style_emits_tabs` |
//! | Verbatim and source text populate source map. | a pure data structure or algorithm | REQ-1424 | `tests/it/printer.rs::verbatim_and_source_text_populate_source_map` |
//! | Nested layouts share their alternatives. | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::nested_layouts_share_their_alternatives` |
//! | Deeply nested ir does not overflow stack. | a pure data structure or algorithm | REQ-9889 | `tests/it/printer.rs::deeply_nested_ir_does_not_overflow_stack` |
//! | Flat soft spaces emit nothing at line starts. | a pure data structure or algorithm | REQ-8207 | `tests/it/ir_contract.rs::flat_soft_space_never_indents_a_line_start` |
//! | No-break markers consume no measured width. | a pure data structure or algorithm | REQ-8207, REQ-8217 | `tests/it/ir_contract.rs::no_break_is_widthless_in_group_and_variant_measurement` |
//! | A pending suffix boundary breaks a candidate but ends a continuation. | a pure data structure or algorithm | REQ-8207, REQ-8203 | `tests/it/ir_contract.rs::a_pending_suffix_boundary_distinguishes_group_and_continuation` |
//! | Suffix groups stop measuring at a queued newline. | a pure data structure or algorithm | REQ-8207, REQ-1421 | `tests/it/ir_contract.rs::a_suffix_group_does_not_measure_beyond_its_queued_newline` |
//! | Empty nested choices consume no variant width. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::empty_nested_choice_takes_no_width_in_variant_measurement` |
//! | Shared nested groups preserve their cached hard-break requirement across variants. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::shared_nested_group_keeps_its_break_requirement_in_each_alternative` |
//! | Multiline variants with an empty first line still measure later lines. | a pure data structure or algorithm | REQ-8217 | `tests/it/ir_contract.rs::a_multiline_variant_with_an_empty_first_line_checks_later_width` |
//! | Generated groups have exact width limits and byte maps | a property over generated input | REQ-8207, REQ-1424 | `tests/it/properties.rs::generated_group_layout_has_exact_width_boundary_and_byte_map` |
//! | Generated verbatim regions preserve byte-exact mapped spans and fragments | a property over generated input | REQ-1422, REQ-1424 | `tests/it/properties.rs::generated_verbatim_regions_retain_all_bytes_and_map_only_their_spans` |
//! | Generated deferred suffixes retain source-order span mappings | a property over generated input | REQ-1421, REQ-1424 | `tests/it/properties.rs::generated_suffix_reordering_preserves_original_span_order` |
//! | Generated layout variants choose the first fitting layout | a property over generated input | REQ-8217 | `tests/it/properties.rs::generated_best_fitting_chooses_first_variant_at_its_exact_limit` |
//! | Generated delimited groups obey flat and broken edge width boundaries | a property over generated input | REQ-8207 | `tests/it/properties.rs::generated_delimited_groups_keep_tight_flat_edges_and_rebase_broken_edges` |
//! | Every compound operator seam has a separating-space decision | a pure data structure or algorithm | REQ-1420 | `tests/it/printer.rs::every_operator_seam_is_protected_when_the_source_tokens_are_apart` |
//! | Token seams distinguish Unicode, labels and numeric fractions | a pure data structure or algorithm | REQ-1420 | `tests/it/printer.rs::token_seams_distinguish_unicode_identifiers_labels_and_numeric_fractions` |
//! | Consecutive breaks preserve the most recent indentation | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::pending_indentation_belongs_to_the_last_of_consecutive_breaks` |
//! | Empty elements preserve a pending no-break marker | a pure data structure or algorithm | REQ-8207 | `tests/it/printer.rs::a_no_break_marker_is_consumed_by_text_not_by_empty_elements` |

pub mod ir;
pub mod printer;

use text_size::TextSize;
use vlie_core::IndentStyle;

/// The settings used by the document printer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayoutOptions {
    /// Whether indentation uses spaces or tabs.
    indent_style: IndentStyle,
    /// Columns per indentation level.
    indent_width: u8,
    /// Target line width in columns.
    line_width: u16,
}

impl LayoutOptions {
    /// Builds the layout settings used to render a document.
    #[must_use]
    pub const fn new(indent_style: IndentStyle, indent_width: u8, line_width: u16) -> Self {
        Self {
            indent_style,
            indent_width,
            line_width,
        }
    }
}

/// One correspondence point between an original source byte offset and a
/// formatted output byte offset, emitted by [`printer::print`] for range
/// slicing (`REQ-1424`, `REQ-8206`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceMapEntry {
    /// Byte offset in the original source text.
    pub source_offset: TextSize,
    /// Byte offset in [`Printed::code`].
    pub output_offset: TextSize,
}

/// Output of printing a [`ir::FormatElement`] tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printed {
    /// Formatted UTF-8 source text.
    pub code: String,
    /// Start and end points for each emitted source span in source order.
    /// Output offsets can go backwards when a line suffix prints late.
    pub source_map: Vec<SourceMapEntry>,
}

impl Printed {
    /// The mapped texts in source order. No two overlap.
    pub fn spans(&self) -> &[[SourceMapEntry; 2]] {
        self.source_map.as_chunks::<2>().0
    }
}
