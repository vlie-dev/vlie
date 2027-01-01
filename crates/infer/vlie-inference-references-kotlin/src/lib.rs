// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin callable-reference matching, name and member attribution,
//! invocation candidate selection, and pattern and argument
//! attribution.

#[cfg(test)]
use vlie_test_support as _;

/// Accessor parameter binding.
pub mod accessor_parameter_binding;
/// Bare call priority.
pub mod bare_call_priority;
/// Module `branches`.
pub mod branches;
/// Module `callable_ref_candidates`.
pub mod callable_ref_candidates;
/// Module `callable_ref_changed`.
pub mod callable_ref_changed;
/// Module `callable_ref_declarations`.
pub mod callable_ref_declarations;
/// Module `callable_ref_matching`.
pub mod callable_ref_matching;
/// Module `callable_ref_mod`.
pub mod callable_ref_mod;
/// Callable value and extension-function applicability.
pub mod callable_values;
/// Callback candidate filtering.
pub mod callback_candidate_filtering;
/// Context parameter binding.
pub mod context_parameter_binding;
/// Extension conventions.
pub mod extension_conventions;
/// Extension overload candidates.
pub mod extension_overload_candidates;
/// Extension property attribution.
pub mod extension_property_attribution;
/// Function value applicability.
pub mod function_value_applicability;
/// Module `integer_literal`.
pub mod integer_literal;
/// Member extension candidates.
pub mod member_extension_candidates;
/// Operator argument types.
pub mod operator_argument_types;
/// Path and field attribution.
pub mod path_and_field_attribution;
/// Java and Kotlin pattern attribution.
pub mod patterns;
/// Qualified call candidates.
pub mod qualified_call_candidates;
