// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Symbol identity, navigation, spelling, scope, and reference type
//! helpers.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Diagnostic range trimming removes trivia and orders syntax findings by trimmed start and code. | pure data structure or algorithm | REQ-3419 | `tests/it/trim_and_memo.rs::trim_ranges_orders_syntax_prefix_on_trimmed_start_and_code_and_keeps_tail_order` |
//! | Multi-view diagnostic merging strips labels when every view reports an item and sorts partial labels. | pure data structure or algorithm | — | `tests/it/analysis_views.rs::an_item_every_view_reports_appears_once_unlabelled` |
//! | Java annotation syntax extraction decodes marker, single-element, normal, and `@Target` contexts. | pure data structure or algorithm | — | `tests/it/annotation_syntax.rs::annotation_applies_to_checks_every_element_type_on_source_annotations` |
//! | Named argument resolution indexes callee parameters once and performs one lookup per named argument. | property over generated input | REQ-9929 | `tests/it/argument_labels.rs::named_arguments_probe_each_label_once` |
//! | Body-class member resolution preserves constructor properties without shadowing body properties. | pure data structure or algorithm | — | `tests/it/body_classes.rs::non_property_constructor_param_does_not_shadow_body_property` |
//! | Receiver-key traversal revisits type parameters when reached again at shallower bound depth. | pure data structure or algorithm | — | `tests/it/callable_receiver_keys.rs::receiver_keys_revisits_type_param_at_shallower_depth` |
//! | Kotlin top-level callable queries enforce private, internal, and friend visibility boundaries. | pure data structure or algorithm | — | `tests/it/callables.rs::internal_visibility_across_same_module_friend_non_friend_and_friend_archive` |
//! | Every Kotlin standard-library table entry has a unique key and id and matches its own lookup. | pure data structure or algorithm | — | `tests/it/kotlin_stdlib.rs::no_two_entries_share_a_key_or_an_id` |
//! | Reference-type supertype closure traverses breadth-first and terminates on inheritance cycles. | pure data structure or algorithm | — | `tests/it/reference_types.rs::closure_visits_supertypes_breadth_first_and_handles_cycles` |
//! | A relocated JVM accessor or backing field resolves to the same property slot. | bytecode decoding | REQ-3102 | `tests/it/symbol_identity.rs::property_of_resolves_relocated_property_accessors_and_field` |
//! | Scope helpers separate class headers from bodies and enforce Kotlin non-capturing member boundaries. | pure data structure or algorithm | — | `tests/it/scope_helpers_type_params.rs::type_param_owners_kotlin_respects_non_capturing_boundaries_and_via_child` |
//! | Aliased Kotlin references find short and braced string-template uses alongside value references. | pure data structure or algorithm | REQ-9929 | `tests/it/spelling_aliases.rs::aliased_uses_finds_short_string_template_reference` |
//! | Kotlin compound assignments and increments on Java properties resolve to both getter and setter. | pure data structure or algorithm | REQ-9929 | `tests/it/navigation_lookup.rs::kotlin_compound_assignment_and_increment_on_java_property_return_getter_and_setter` |
//! | Constructor delegation keywords resolve to their delegated constructors while plain `this` expressions do not. | pure data structure or algorithm | REQ-9929 | `tests/it/navigation_lookup.rs::delegation_name_at_and_delegation_symbol_at_handle_kotlin_and_non_delegation_tokens` |
//! | Escaped package names follow changes to Kotlin and Java visibility. | incremental recomputation | REQ-1330 | `tests/it/navigation_qualified.rs::quoted_package_tracks_callable_and_type_edits_in_both_languages` |
//! | Navigation targets resolve methods, fields, and properties declared inside local and anonymous classes. | pure data structure or algorithm | REQ-1330 | `tests/it/navigation_targets.rs::anonymous_member_node_body_member_item_and_def_target_for_body_classes` |
//! | Class initialization bindings map Kotlin properties and Java compact-constructor components to their class members. | pure data structure or algorithm | REQ-1330 | `tests/it/navigation_targets.rs::class_property_maps_kotlin_init_properties_and_java_record_compact_ctor_components` |
//! | Unnamed Kotlin companion objects resolve from their keywords and update across edits. | incremental recomputation | REQ-1330 | `tests/it/navigation_companion.rs::incremental_edits_renaming_companion_and_enclosing_class_update_results` |
//! | Process-wide analysis work counters stay ordered by phase across every pipeline layer. | pure data structure or algorithm | — | `tests/counters.rs::symbol_counters_and_work_counts_report_every_layer` |

pub mod annotation_syntax;
pub mod argument_labels;
pub mod body_classes;
pub mod callables;
pub mod counters;
pub mod kotlin_stdlib;
pub mod navigation;
pub mod reference_types;
pub mod scope_helpers;
pub mod spelling;
pub mod symbol;
pub mod views;

pub use scope_helpers::{file_availability, is_test_source};

use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

/// Size this crate's LRU memo capacities to `cap`.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    argument_labels::set_memo_capacity(db, cap);
}

/// Trim every range in `out` to significant tokens, then order its first
/// `syntax_len` entries, the syntax stage's, on the trimmed ranges.
///
/// A range marks significant tokens only, because the tree attaches trivia
/// to the following node and a node's range would otherwise start on the
/// line above (REQ-3419). It runs before anything compares positions,
/// because a recovery node that starts in trivia otherwise sorts ahead of
/// the diagnostic it shares a position with.
///
/// # Panics
///
/// Panics if `syntax_len` exceeds the length of `out`, or, in debug
/// builds, a diagnostic range still starts or ends in trivia.
pub fn trim_ranges(db: &dyn Db, file: SourceFile, out: &mut [Diagnostic], syntax_len: usize) {
    if out.is_empty() {
        return;
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let file_id = file.file_id(db);
    for d in out.iter_mut() {
        d.range = vlie_parse_queries::positioning::significant_range(&root, d.range);
        // A related range in another file comes from that file's
        // `decl_name_ranges`, which trims it there.
        if let Some(context) = d.context.as_mut() {
            for r in context.related.iter_mut().filter(|r| r.file == file_id) {
                r.range = vlie_parse_queries::positioning::significant_range(&root, r.range);
            }
        }
        debug_assert!(
            vlie_parse_queries::positioning::is_significant(&root, d.range),
            "{} range {:?} starts or ends in trivia",
            d.code(),
            d.range
        );
    }
    // Lexer codes before parser codes at one position, so the
    // one-Error-per-position rule keeps the first stage's report.
    out[..syntax_len].sort_by_key(|d| (d.range.start(), d.code()));
}
