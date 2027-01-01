// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java overload selection, applicability diagnostics, diamond
//! inference, and processor facts.

#[cfg(test)]
use vlie_test_support as _;

/// Assignment and nullability checks.
pub mod assignment_and_nullability_checks;
/// Bare call receiver scope.
pub mod bare_call_receiver_scope;
/// Candidate receiver result.
pub mod candidate_receiver_result;
/// Module `class_ref`.
pub mod class_ref;
/// Delegate receiver constraints.
pub mod delegate_receiver_constraints;
/// Extension property visibility.
pub mod extension_property_visibility;
/// Function receiver calls.
pub mod function_receiver_calls;
/// Functional argument checks.
pub mod functional_argument_checks;
/// Implicit receiver queries.
pub mod implicit_receiver_queries;
/// Invocation checks.
pub mod invocation_checks;
/// Java accessor candidates.
pub mod java_accessor_candidates;
/// Java polymorphic argument checks.
pub mod java_polymorphic_argument_checks;
/// Member access and type resolution.
pub mod member_access_and_type_resolution;
/// Operator diagnostic range.
pub mod operator_diagnostic_range;
/// Property cycles.
pub mod property_cycles;
/// Receiver and constructor selection.
pub mod receiver_and_constructor_selection;
