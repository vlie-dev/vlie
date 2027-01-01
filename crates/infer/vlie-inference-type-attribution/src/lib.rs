// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Context-sensitive type projections, functional targets, invocation,
//! operand, iteration, and property type attribution.

#[cfg(test)]
use vlie_test_support as _;

/// Application diagnostics.
pub mod application_diagnostics;
/// Assignment plugin binary types.
pub mod assignment_plugin_binary_types;
/// Candidate throws types.
pub mod candidate_throws_types;
/// Module `class_facts`.
pub mod class_facts;
/// Extension function values and invocation parameter shapes.
pub mod function_value_shapes;
/// Functional target instantiation, argument expectations and signature adaptation.
pub mod functional_targets;
/// Implicit parameter inference.
pub mod implicit_parameter_inference;
/// Intrinsic operator attribution.
pub mod intrinsic_operator_attribution;
/// Invocation types.
pub mod invocation_types;
/// Iteration steps.
pub mod iteration_steps;
/// Java accessor type checks.
pub mod java_accessor_type_checks;
/// Java postponed arguments.
pub mod java_postponed_arguments;
/// Kotlin parameter comparison.
pub mod kotlin_parameter_comparison;
/// Module `lambda_values`.
pub mod lambda_values;
/// Member, classifier, and capture-projected type attribution.
pub mod member_type_projection;
/// Operand attribution.
pub mod operand_attribution;
/// Operator lookup result.
pub mod operator_lookup_result;
/// Property typing body.
pub mod property_typing_body;
