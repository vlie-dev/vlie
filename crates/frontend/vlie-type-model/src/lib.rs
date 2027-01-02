// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Interned type representation, nullability, and mapped Java/Kotlin
//! type conversions.
//!
//! All resolved types are Salsa-interned [`Type`] values for O(1) equality.
//! [`InferTy`] is the separate, transient representation used only while a
//! single body is being inferred.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Captures bounded by each other are one interned type each, whichever bound they are read through. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/it/type_model/capture.rs::mutually_bounded_captures_read_through_each_other_as_themselves` |
//! | A capture outside a cycle takes the place of its placeholder in the bounds that name it. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/it/type_model/capture.rs::a_capture_no_cycle_leads_back_to_is_put_in_the_bounds_that_name_it` |
//! | A rewrite of a capture's bounds reaches the whole cycle, so its captures stay one group. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/it/type_model/capture.rs::mapping_the_bounds_of_a_capture_keeps_its_cycle_one_group` |
//! | A capture that is its own bound is bounded by the error type. | an error path that no source file can reach | REQ-1202 | `tests/crates/vlie-type-tests/tests/it/type_model/capture.rs::a_capture_that_is_its_own_bound_is_bounded_by_the_error_type` |
//! | Following upper bounds ends for a chain that leads back into itself. | an error path that no source file can reach | REQ-1202 | `tests/crates/vlie-type-tests/tests/it/type_model/capture.rs::a_chain_of_upper_bounds_that_never_ends_reads_as_the_error_type` |
//! | `InferTy` does not implement `salsa::SalsaValue` and cannot enter Salsa outputs. | pure data structure or algorithm | REQ-2007 | `tests/crates/vlie-type-tests/tests/it/type_model/infer_ty.rs::infer_ty_does_not_implement_salsa_value` |
//! | Allocations for a chain of captures grow proportionally to its parameters, from either end. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/capture_group_work.rs::a_chain_of_captures_allocates_proportionally` |
//! | Allocations for captures that share a capture in their bounds grow proportionally to those bounds. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/capture_group_work.rs::bounds_that_share_a_capture_allocate_proportionally` |
//! | Allocations for a cycle of captures with a shared bound grow proportionally. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/capture_group_work.rs::a_cycle_with_a_shared_bound_allocates_proportionally` |
//! | A component of a dependency graph comes after the ones it leads to. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::a_component_comes_after_the_ones_it_leads_to` |
//! | Each reachable adjacency row and edge is read once in breadth-first order. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::breadth_first_reads_each_reachable_row_and_edge_once` |
//! | Sibling bound indices read each parameter name and bound once. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::sibling_bound_indices_read_each_name_and_bound_once` |
//! | A shared placeholder invokes the replacement once in each walk. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/capture_bounds.rs::a_shared_capture_placeholder_is_replaced_once_per_walk` |
//! | Both bounds of every capture in a group are supplied once to a rewrite. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/capture_bounds.rs::each_capture_in_a_group_passes_its_bounds_to_the_rewrite_once` |
//! | A part a type holds many times is walked once. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/kind.rs::a_part_a_type_holds_many_times_is_walked_once` |
//! | A walk over a deeply nested type doesn't recurse. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/it/type_model/kind.rs::a_deeply_nested_type_is_walked_without_recursion` |
//! | A chain of constants that double each other's length stays bounded. | pure data structure or algorithm | REQ-6806 | `tests/crates/vlie-type-tests/tests/it/type_model/constant_string.rs::a_long_string_keeps_its_length_and_no_text` |
//! | Two constant strings too long to keep are equal when their units are. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_string.rs::long_strings_are_equal_when_their_units_are` |
//! | A surrogate pair split between two constant strings too long to keep joins. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_string.rs::a_pair_split_between_long_strings_joins` |
//! | A string of any length is folded as a constant. | pure data structure or algorithm | REQ-6806 | `tests/crates/vlie-type-tests/tests/it/type_model/constant.rs::a_string_far_beyond_what_a_class_file_holds_is_still_a_constant` |
//! | Every `NaN` is one constant, whatever its bits. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant.rs::every_nan_is_one_constant` |
//! | Two nodes of a graph share a component exactly when each reaches the other. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::every_small_graph_is_divided_by_mutual_reachability` |
//! | A long graph has dependency-ordered components without recursion. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::a_long_chain_is_ordered_without_recursion` |
//! | A flag of a part reaches every type that holds the part. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/kind_flags.rs::a_flag_reaches_every_type_that_holds_the_part` |
//! | A class is a Java type by its package, not by how the package's name begins. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/kind_flags.rs::a_class_of_java_lang_or_below_is_a_java_type` |
//! | A type parameter is found and replaced in every part of a type. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/structure.rs::a_type_parameter_is_found_and_replaced_in_every_part` |
//! | A warning enhancement is applied in every part of a type. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/warning.rs::an_enhancement_is_applied_in_every_part` |
//! | Java's numeric promotion covers every pair of primitive types. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::binary_promotion_takes_the_widest_operand_and_at_least_int` |
//! | A cast of a constant exists exactly where the language has the conversion. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_folding.rs::casts_that_do_not_exist_have_no_value` |
//! | Kotlin's unsigned arithmetic wraps at the width of its result and never divides by zero. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_unsigned.rs::arithmetic_wraps_at_the_width_of_its_result` |
//! | The eight primitive types have distinct Java wrappers, Kotlin names and specialized arrays. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/primitive.rs::a_primitive_has_its_names_in_both_languages` |
//! | Only a primitive name in the exact language namespace identifies a primitive. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/primitive.rs::a_name_of_another_class_is_no_primitive` |
//! | Every recognized nullability annotation has its exact family and meaning. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/mapping.rs::a_recognized_annotation_has_a_family_and_a_nullability` |
//! | An unrelated annotation or an incorrect qualification is not recognized. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/mapping.rs::an_annotation_is_recognized_by_its_whole_name` |
//! | The annotation prefilter accepts only supported simple names. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/mapping.rs::only_simple_names_pass_the_prefilter` |
//! | Not-null types are subtypes of all three nullability levels. | pure data structure or algorithm | REQ-2001 | `tests/crates/vlie-type-tests/tests/it/type_model/nullability.rs::not_null_is_subtype_of_everything` |
//! | Nullable and unknown types do not satisfy not-null requirements. | pure data structure or algorithm | REQ-2001 | `tests/crates/vlie-type-tests/tests/it/type_model/nullability.rs::nullable_is_subtype_only_of_non_not_null_targets` |
//! | Unknown nullability is accepted only by unknown or nullable targets. | pure data structure or algorithm | REQ-2001 | `tests/crates/vlie-type-tests/tests/it/type_model/nullability.rs::unknown_is_subtype_only_of_non_not_null_targets` |
//! | Canonical types retain their unique nullability. | pure data structure or algorithm | REQ-2001 | `tests/crates/vlie-type-tests/tests/it/type_model/type_nullability.rs::a_kind_with_one_nullability_keeps_it` |
//! | Changing top-level nullability preserves the arguments. | pure data structure or algorithm | REQ-2001 | `tests/crates/vlie-type-tests/tests/it/type_model/type_nullability.rs::the_top_changes_and_the_arguments_stay` |
//! | Platform nullability is stripped recursively except from null and variables. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/type_nullability.rs::stripping_reaches_every_part_but_null_and_variables` |
//! | Java and Kotlin have distinct null representations. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/type_nullability.rs::null_has_a_type_in_each_language` |
//! | Each type flag is distinct and the empty flag intersects none. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/flags.rs::each_flag_is_told_from_every_other` |
//! | Only inference variables and transient captures are solver state. | pure data structure or algorithm | REQ-2007 | `tests/crates/vlie-type-tests/tests/it/type_model/flags.rs::solver_state_is_infer_var_or_transient_capture` |
//! | An inference variable id preserves its index and distinct indices differ. | pure data structure or algorithm | REQ-2007 | `tests/crates/vlie-type-tests/tests/it/type_model/infer_ty.rs::inference_var_id_round_trips_index` |
//! | Integer and floating literal inference markers are distinct. | pure data structure or algorithm | REQ-2007 | `tests/crates/vlie-type-tests/tests/it/type_model/infer_ty.rs::int_and_float_literal_are_distinct` |
//! | Equal interned types have one identity. | pure data structure or algorithm | REQ-2000 | `tests/crates/vlie-type-tests/tests/it/type_model/structure.rs::a_type_made_twice_is_one_interned_value` |
//! | Only unbounded generic projections are reifiable. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/structure.rs::reifiable_types_keep_nothing_that_erasure_loses` |
//! | A star or an upper bound of Java Object is an unbounded wildcard. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/structure.rs::an_unbounded_wildcard_has_no_bound_or_object` |
//! | Every type argument exposes its stored bound except a star. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/structure.rs::an_unbounded_wildcard_has_no_bound_or_object` |
//! | A replacement retains its occurrence nullability and warning. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/structure.rs::a_replaced_part_keeps_the_nullability_and_warning_around_it` |
//! | Warnings retain provenance and are applied only for the selected origin. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/warning.rs::only_the_enhancements_of_the_wanted_origin_are_applied` |
//! | Replacing a warning does not change the underlying type. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/warning.rs::a_second_enhancement_replaces_the_first` |
//! | A capture placeholder is distinct from a normal type parameter. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/it/type_model/capture_bounds.rs::a_placeholder_is_told_from_the_parameter_of_its_index` |
//! | A capture group preserves the site and nullability of each capture. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/it/type_model/capture_bounds.rs::the_captures_of_a_group_share_site_and_nullability` |
//! | A placeholder that has no capture stays in the bound. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/it/type_model/capture_bounds.rs::a_placeholder_without_a_capture_stays` |
//! | An edge outside the graph is ignored. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/graph.rs::an_edge_to_no_node_is_ignored` |
//! | Integer arithmetic wraps, while division or remainder by zero is absent. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_folding.rs::int_operators_fold` |
//! | Long arithmetic and shifts preserve the long width. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_folding.rs::long_operators_fold` |
//! | Java floating comparison obeys IEEE ordering, including NaN. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_folding.rs::comparisons_fold_at_every_numeric_type` |
//! | Java boolean operators follow their truth tables. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_folding.rs::boolean_operators_fold_as_truth_tables` |
//! | An integer constant narrows only within the target range. | pure data structure or algorithm | REQ-2057 | `tests/crates/vlie-type-tests/tests/it/type_model/constant_folding.rs::a_constant_narrows_when_its_value_fits` |
//! | All Java equality operand combinations use JLS 15.21. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::equality_is_symmetric_and_the_same_for_both_operators` |
//! | A wrapper behaves as its primitive except in reference equality. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::a_wrapper_is_read_as_its_primitive` |
//! | Java shifts preserve the promoted width of their left operand. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::a_shift_has_the_promoted_type_of_its_left_operand` |
//! | Java bitwise operators take two integral or two boolean operands. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::bitwise_operators_take_two_integers_or_two_booleans` |
//! | Java unary operators accept exactly the allowed primitive families. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::unary_operators_follow_jls_15_15` |
//! | Only concatenation accepts a string beside another value. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_operators.rs::plus_alone_takes_a_string` |
//! | Floating values render in Java notation at the specified magnitudes. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_float_text.rs::the_form_changes_at_the_documented_magnitudes` |
//! | Floating infinities and NaN have the specified text. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_float_text.rs::a_value_that_is_no_number_has_a_name` |
//! | The exact UTF-16 retention limit is preserved. | pure data structure or algorithm | REQ-6806 | `tests/crates/vlie-type-tests/tests/it/type_model/constant_string.rs::a_string_is_kept_up_to_the_limit` |
//! | A constant string length saturates at the largest count. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_string.rs::a_length_past_the_largest_count_saturates` |
//! | Unsigned values retain their width and truncate excess bits. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_unsigned.rs::a_value_keeps_the_low_bits_of_its_width` |
//! | Conversion from floating point to unsigned saturates. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_unsigned.rs::a_floating_number_converts_by_saturating` |
//! | Unsigned shifts fill with zeros and take an integer distance. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_unsigned.rs::shifts_take_an_int_distance_and_fill_with_zeros` |
//! | Unsigned equality and comparisons use the full magnitude. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_unsigned.rs::comparisons_read_the_whole_magnitude` |
//! | Unsupported unsigned operators and signed operands yield no value. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_model/constant_unsigned.rs::other_operators_and_signed_operands_have_no_value` |
//!
//! The root module only reexports these types and has no separate decisions.
//! Compiler verdicts for full expressions are held by the diagnostics gold
//! fixtures. Unit tests cover the representation and operator contracts
//! directly without parsing a file or loading external data.

pub mod constant;
mod flags;
pub mod graph;
mod infer_ty;
mod kind;
pub mod mapping;
mod nullability;
mod primitive;
mod type_arg;

pub use flags::TypeFlags;
pub use infer_ty::{InferTy, InferenceVarId};
pub use kind::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Type, TypeKind,
    WarningEnhancement, WarningEnhancementOrigin,
};
pub use nullability::Nullability;
pub use primitive::PrimitiveType;
pub use type_arg::TypeArg;
