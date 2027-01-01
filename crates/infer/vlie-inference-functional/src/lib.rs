// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Functional target and callable-value applicability, receiver and
//! property type inference, Java poly expressions, and switch case
//! checks.

#[cfg(test)]
use vlie_test_support as _;

/// Module `bare_type`.
pub mod bare_type;
/// Binary assignment annotations.
pub mod binary_assignment_annotations;
/// Body scope type lookup.
pub mod body_scope_type_lookup;
/// Convention receiver types.
pub mod convention_receiver_types;
/// Extension receiver match.
pub mod extension_receiver_match;
/// Function value checks.
pub mod function_value_checks;
/// Functional applicability.
pub mod functional_applicability;
/// Implicit parameter context.
pub mod implicit_parameter_context;
/// Java getter mapping.
pub mod java_getter_mapping;
/// Java poly arguments.
pub mod java_poly_arguments;
/// Kotlin override signatures.
pub mod kotlin_override_signatures;
/// Module `new_overload_ops`.
pub mod new_overload_ops;
/// Numeric and condition attribution.
pub mod numeric_and_condition_attribution;
/// Operator argument shapes.
pub mod operator_argument_shapes;
/// Property type inference.
pub mod property_type_inference;
/// Receiver call constraints.
pub mod receiver_call_constraints;
/// Reference targets.
pub mod reference_targets;
/// Module `switch_check_case_label`.
pub mod switch_check_case_label;
