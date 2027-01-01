// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver and member scope lookup, candidate signatures, callable and
//! operand types, and lookup constraints.

#[cfg(test)]
use vlie_test_support as _;

/// Assignment plugin configuration.
pub mod assignment_plugin_configuration;
/// Bare call scope.
pub mod bare_call_scope;
/// Call site.
pub mod call_site;
/// Unwrapping callable value types.
pub mod callable_type;
/// Callback signatures.
pub mod callback_signatures;
/// Candidate signatures.
pub mod candidate_signatures;
/// Module `checked_callback_thrown`.
pub mod checked_callback_thrown;
/// Convention receiver context.
pub mod convention_receiver_context;
/// Delegate operator contracts.
pub mod delegate_operator_contracts;
/// Extension declarations.
pub mod extension_declarations;
/// Extension property level.
pub mod extension_property_level;
/// Implicit parameter types.
pub mod implicit_parameter_types;
/// Intrinsic operator shapes.
pub mod intrinsic_operator_shapes;
/// Java accessor shapes.
pub mod java_accessor_shapes;
/// Java invocation parts.
pub mod java_invocation_parts;
/// Kotlin member signatures.
pub mod kotlin_member_signatures;
/// Lexical receiver tower.
pub mod lexical_receiver_tower;
/// Module `lint_denotes_type`.
pub mod lint_denotes_type;
/// Module `nullable_inference`.
pub mod nullable_inference;
/// Operand types.
pub mod operand_types;
/// Operator candidate shapes.
pub mod operator_candidate_shapes;
/// Overload inputs.
pub mod overload_inputs;
/// Property declarations.
pub mod property_declarations;
/// Module `receiver_bounds`.
pub mod receiver_bounds;
/// Implicit and explicit receiver scope and class qualification.
pub mod receiver_scope;
/// Visibility and expansion of type closures.
pub mod visible_type_closure;
