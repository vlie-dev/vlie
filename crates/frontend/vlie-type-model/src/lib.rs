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
//! | Captures bounded by each other are one interned type each, whichever bound they are read through. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/capture_model.rs::mutually_bounded_captures_read_through_each_other_as_themselves` |
//! | A capture outside a cycle takes the place of its placeholder in the bounds that name it. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/capture_model.rs::a_capture_no_cycle_leads_back_to_is_put_in_the_bounds_that_name_it` |
//! | A rewrite of a capture's bounds reaches the whole cycle, so its captures stay one group. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-type-tests/tests/capture_model.rs::mapping_the_bounds_of_a_capture_keeps_its_cycle_one_group` |
//! | A capture that is its own bound is bounded by the error type. | an error path that no source file can reach | REQ-1202 | `tests/crates/vlie-type-tests/tests/capture_model.rs::a_capture_that_is_its_own_bound_is_bounded_by_the_error_type` |
//! | Following upper bounds ends for a chain that leads back into itself. | an error path that no source file can reach | REQ-1202 | `tests/crates/vlie-type-tests/tests/capture_model.rs::a_chain_of_upper_bounds_that_never_ends_reads_as_the_error_type` |
//! | `InferTy` does not implement `salsa::SalsaValue` and cannot enter Salsa outputs. | pure data structure or algorithm | REQ-2007 | `tests/crates/vlie-type-tests/tests/infer_ty_model.rs::infer_ty_does_not_implement_salsa_value` |
//! | Making a group of captures takes work proportional to its parameters and the names in their bounds. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/capture_group_work.rs::a_capture_groups_work_grows_with_its_bounds` |
//! | The bounds of a cycle of captures are rewritten once. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/capture_group_work.rs::the_bounds_of_a_cycle_are_rewritten_once` |
//! | Cycle breaking in declaration order revisits only affected components. | pure data structure or algorithm | REQ-6009 | `tests/crates/vlie-type-tests/tests/it/type_graph.rs::cycle_breaking_revisits_only_affected_components` |
//! | A component of a dependency graph comes after the ones it leads to. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/it/type_graph.rs::a_component_comes_after_the_ones_it_leads_to` |
//! | A part a type holds many times is walked once. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/type_kind_model.rs::a_part_a_type_holds_many_times_is_walked_once` |
//! | A walk over a deeply nested type doesn't recurse. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-type-tests/tests/type_kind_model.rs::a_deeply_nested_type_is_walked_without_recursion` |
//! | A chain of constants that double each other's length stays bounded. | pure data structure or algorithm | REQ-6806 | `tests/crates/vlie-type-tests/tests/constant_string.rs::a_long_string_keeps_its_length_and_no_text` |
//! | Two constant strings too long to keep are equal when their units are. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/constant_string.rs::long_strings_are_equal_when_their_units_are` |
//! | A surrogate pair split between two constant strings too long to keep joins. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/constant_string.rs::a_pair_split_between_long_strings_joins` |
//! | A string of any length is folded as a constant. | pure data structure or algorithm | REQ-6806 | `tests/crates/vlie-type-tests/tests/constant_model.rs::a_string_far_beyond_what_a_class_file_holds_is_still_a_constant` |
//! | Every `NaN` is one constant, whatever its bits. | pure data structure or algorithm | — | `tests/crates/vlie-type-tests/tests/constant_model.rs::every_nan_is_one_constant` |

pub mod constant;
mod flags;
pub mod graph;
mod infer_ty;
mod kind;
pub mod mapping;
mod nullability;
mod primitive;
mod type_arg;

#[cfg(feature = "test-utils")]
pub use kind::SETTLED;

pub use flags::TypeFlags;
pub use infer_ty::{InferTy, InferenceVarId};
pub use kind::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Type, TypeKind,
    WarningEnhancement, WarningEnhancementOrigin,
};
pub use nullability::Nullability;
pub use primitive::PrimitiveType;
pub use type_arg::TypeArg;
