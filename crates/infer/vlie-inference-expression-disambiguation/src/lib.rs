// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callable-reference matching, argument and pattern attribution, path and field resolution, and qualified invocation candidate disambiguation.

/// Binds accessor parameters using the expected property type.
pub mod accessor_parameter_binding;
/// Orders unqualified call candidates by receiver and declaration priority.
pub mod bare_call_priority;
/// Determines the expected targets of alternative branch values.
pub mod branches;
/// Collects candidate declarations for a callable reference.
pub mod callable_ref_candidates;
/// Checks the candidate selected after a callable reference changes.
pub mod callable_ref_changed;
/// Finds declarations that a callable reference can denote.
pub mod callable_ref_declarations;
/// Matches candidate signatures to a callable reference target.
pub mod callable_ref_matching;
/// Attributes callable references and records their resolved declarations.
pub mod callable_ref_mod;
/// Callable value and extension-function applicability.
pub mod callable_values;
/// Filters invocation candidates using callback shapes and known argument types.
pub mod callback_candidate_filtering;
/// Binds context parameters to the resolved body types.
pub mod context_parameter_binding;
/// Checks extension candidates for a language convention call.
pub mod extension_conventions;
/// Finds overload candidates from extension function declarations.
pub mod extension_overload_candidates;
/// Attributes an extension property read using its receiver and contracts.
pub mod extension_property_attribution;
/// Determines if a function value can accept the arguments attributed so far.
pub mod function_value_applicability;
/// Attributes integer literal types against the expected context.
pub mod integer_literal;
/// Collects extension members declared by a receiver class.
pub mod member_extension_candidates;
/// Determines the argument types supplied to a conventional operator call.
pub mod operator_argument_types;
/// Attributes paths and fields as values or types, including smart-cast reads.
pub mod path_and_field_attribution;
/// Attributes Java and Kotlin patterns against the scrutinee type.
pub mod patterns;
/// Collects and filters callable candidates for qualified expressions.
pub mod qualified_call_candidates;
