// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Context-sensitive type projections, functional targets, invocation,
//! operand, iteration, and property type attribution.

/// Classifies invocation argument failures and creates their diagnostics.
pub mod application_diagnostics;
/// Resolves binary types named by the Kotlin assignment plugin.
pub mod assignment_plugin_binary_types;
/// Determines the thrown types of an invocation candidate.
pub mod candidate_throws_types;
/// Records the initial smart casts available to members of a Kotlin local class.
pub mod class_facts;
/// Identifies callable and extension-function types and their parameter shapes.
pub mod function_value_shapes;
/// Constructs and instantiates expected functional argument and lambda result types.
pub mod functional_targets;
/// Informs implicit callback parameter types from the current target.
pub mod implicit_parameter_inference;
/// Records intrinsic operator signatures and operand targets.
pub mod intrinsic_operator_attribution;
/// Provides invocation receiver, argument and resolution types used by the body walk.
pub mod invocation_types;
/// Represents the attribution steps for an iteration convention call.
pub mod iteration_steps;
/// Checks the types of Java accessor candidates.
pub mod java_accessor_type_checks;
/// Tracks deferred Java invocation arguments and their nested constraint paths.
pub mod java_postponed_arguments;
/// Compares Kotlin parameter types for candidate signature matching.
pub mod kotlin_parameter_comparison;
/// Determines whether the value of a Kotlin lambda is used.
pub mod lambda_values;
/// Projects member types, captures and inherited fields through the actual receiver.
pub mod member_type_projection;
/// Checks operand conversions, comparisons, boxing and record pattern types.
pub mod operand_attribution;
/// Describes the selected operator members or the reason lookup failed.
pub mod operator_lookup_result;
/// Finds the body that supplies a property's declared or omitted type.
pub mod property_typing_body;
