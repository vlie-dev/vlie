// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints, inline values, code lenses, and document colors.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A picked color changes the values alone and keeps names, comments and layout. | a pure data structure or algorithm | REQ-9845 | `tests/crates/vlie-ide-decorations-tests/src/view_colors.rs::a_presentation_keeps_what_stands_between_the_arguments` |
//! | All decorations wait for semantic availability in Java and Kotlin. | incremental recomputation | — | `tests/crates/vlie-ide-decorations-tests/src/contracts.rs::decorations_respect_availability_for_both_languages` |
//! | Unresolved hint parts preserve their positional slots. | a pure data structure or algorithm | REQ-9938 | `tests/crates/vlie-ide-decorations-tests/src/contracts.rs::unnamed_hint_parts_keep_their_slots_without_resolving_any_symbol` |
//! | A focused body query skips unrelated method declarations. | a pure data structure or algorithm | REQ-9853 | `tests/crates/vlie-ide-decorations-tests/src/contracts.rs::executable_body_selection_omits_unrelated_methods` |
//! | Flushing and restoring capacity preserves decoration values. | incremental recomputation | — | `tests/crates/vlie-ide-decorations-tests/src/contracts.rs::capacity_changes_preserve_hints_and_lenses` |
//! | Inlay hints update after a body edit. | incremental recomputation | REQ-9937 | `tests/crates/vlie-ide-decorations-tests/src/inlay_hints.rs::the_implicit_parameter_follows_an_edit` |
//! | Inline values honor shadowing at the stopped frame. | a pure data structure or algorithm | REQ-9853 | `tests/crates/vlie-ide-decorations-tests/src/view_inline_values.rs::kotlin_names_the_inner_of_two_shadowing_variables` |
//! | Reference lenses reuse targets until a reference edit. | incremental recomputation | REQ-9837 | `tests/crates/vlie-ide-decorations-tests/src/view_lenses.rs::reference_lenses_reuse_exact_targets_and_refresh_edited_uses` |
//! | Out-of-range and nonconstant source color channels emit no color. | a pure data structure or algorithm | REQ-9844 | `tests/crates/vlie-ide-decorations-tests/src/view_colors.rs::invalid_channel_values_and_unrelated_color_functions_are_not_reported` |
//! | Non-finite presentation channels produce no source edit. | an error path that no source file can reach | REQ-9845 | `tests/crates/vlie-ide-decorations-tests/src/view_colors.rs::nonfinite_channels_cannot_produce_a_source_edit` |
//! | Debugger stop spans and empty stops select lines for LF, CRLF and CR source. | a pure data structure or algorithm | REQ-1358 | `tests/crates/vlie-ide-decorations-tests/src/inline_values_contract.rs::debugger_stop_uses_lf_crlf_and_cr_as_line_boundaries` |
//! | Inline values track renamed bindings after an edit. | incremental recomputation | REQ-9853 | `tests/crates/vlie-ide-decorations-tests/src/inline_values_contract.rs::moving_the_debugger_stop_after_an_edit_drops_the_renamed_binding` |
//! | Literal calls of local-class methods use the source parameter names. | a pure data structure or algorithm | REQ-9935 | `tests/crates/vlie-ide-decorations-tests/src/inlay_hints.rs::local_class_calls_get_the_source_parameter_names_in_both_languages` |
//! | Only the first literal in a vararg slot gets a parameter hint. | a pure data structure or algorithm | REQ-9935 | `tests/crates/vlie-ide-decorations-tests/src/inlay_hints.rs::a_local_java_vararg_hints_only_the_first_literal_in_its_slot` |
//! | Interleaved initialization parts and methods report each color once. | a pure data structure or algorithm | REQ-9844 | `tests/crates/vlie-ide-decorations-tests/src/view_colors.rs::interleaved_kotlin_class_initializers_report_each_color_once` |
//! | Java color channels accept widened numeric constants in local classes. | a pure data structure or algorithm | REQ-9844 | `tests/crates/vlie-ide-decorations-tests/src/view_colors.rs::java_widens_byte_short_and_char_constant_channels_inside_a_local_class` |
//! | Zero-reference results are memoized until an edit introduces a use. | incremental recomputation | REQ-9837 | `tests/crates/vlie-ide-decorations-tests/src/view_lenses.rs::zero_reference_results_are_cached_and_revalidated_when_a_use_appears` |
//! | Stale lens symbols resolve to no targets after the declaration is removed. | incremental recomputation | REQ-9837, REQ-9939 | `tests/crates/vlie-ide-decorations-tests/src/view_lenses.rs::removed_lens_symbols_and_implementation_requests_for_them_return_no_targets` |
//! | Static and private interface methods do not get implementation lenses. | a pure data structure or algorithm | REQ-9939 | `tests/crates/vlie-ide-decorations-tests/src/view_lenses.rs::interface_private_and_static_methods_get_references_but_no_implementation_lens` |
//! | A cancelled inlay request unwinds without publishing partial hints. | incremental recomputation | REQ-9937 | `tests/crates/vlie-ide-decorations-tests/src/contracts.rs::cancelled_decoration_reads_propagate_instead_of_returning_partial_results` |
//! | Attached library source changes refresh parameter hints, documentation, and library-lens selections through the shared source reader. | incremental recomputation | REQ-9935, REQ-9938, REQ-9837 | `tests/crates/vlie-ide-decorations-tests/src/library_contract.rs::attached_library_source_updates_parameter_hints_docs_and_lens_targets` |
//! | Properties with recursive types have no inferred hint; independent properties still do. | a pure data structure or algorithm | REQ-8481 | `tests/crates/vlie-ide-decorations-tests/src/kotlin_declaration_hints.rs::kotlin_properties_only_hint_a_type_that_can_be_inferred` |
//! | A property initializer edit refreshes the getter's inferred type hint. | incremental recomputation | REQ-8481 | `tests/crates/vlie-ide-decorations-tests/src/kotlin_declaration_hints.rs::property_hints_follow_initializer_edits` |
//! | Java packed color edits preserve the long literal and round-trip clamped channels. | a pure data structure or algorithm | REQ-9844, REQ-9845 | `tests/crates/vlie-ide-decorations-tests/src/boundaries.rs::java_packed_color_presentation_writes_a_long_and_round_trips_clamped_channels` |
//! | Compose float channels retain named argument order and omitted alpha. | a pure data structure or algorithm | REQ-9844, REQ-9845 | `tests/crates/vlie-ide-decorations-tests/src/boundaries.rs::compose_float_channels_preserve_argument_order_and_default_alpha` |
//! | Cancellation unwinds all warm decoration requests and leaves succeeding answers intact. | incremental recomputation | — | `tests/crates/vlie-ide-decorations-tests/src/boundaries.rs::decoration_requests_observe_cancellation_even_when_their_answers_are_warm` |
//! | The decoration memo budget evicts body hints and lens targets, then restores reuse. | incremental recomputation | REQ-9837, REQ-9937 | `tests/crates/vlie-ide-decorations-tests/src/boundaries.rs::decoration_memo_budget_evicts_and_restores_body_hints_and_reference_lenses` |
//! | A replacement binary archive refreshes resolved parameter hints and invalidates stale library-lens selections. | incremental recomputation | REQ-9935, REQ-9938, REQ-9837 | `tests/crates/vlie-ide-decorations-tests/src/library_contract.rs::replacing_a_binary_archive_refreshes_hints_and_invalidates_old_library_lenses` |
//! | Missing binary MethodParameters names retain their argument slots in Java and Kotlin hints. | a pure data structure or algorithm | REQ-9935 | `tests/crates/vlie-ide-decorations-tests/src/library_contract.rs::binary_method_parameter_names_keep_missing_slots_in_java_and_kotlin` |

pub mod colors;
pub mod inlay_hints;
pub mod inline_values;
pub mod lenses;

use vlie_ide_declaration_rendering::{hover, library, render};
use vlie_ide_invalidation::declarations;
use vlie_ide_symbol_queries::navigation::Destination;
use vlie_ide_symbol_queries::{document, implementation, references, semantic, symbol};

pub(crate) mod navigation {
    pub use vlie_ide_declaration_rendering::library::destination_in;
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub(crate) mod structure {
    pub use vlie_ide_symbol_queries::structure::*;
}

/// Size editor decoration memo capacities for the workspace budget.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        inlay_hints::set_memo_capacity(db, cap);
        lenses::set_memo_capacity(db, cap);
    }
}
