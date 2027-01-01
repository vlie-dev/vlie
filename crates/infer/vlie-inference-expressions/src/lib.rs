// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression and statement attribution for operators, assignments,
//! calls, delegates, parameters, and literals.

#[cfg(test)]
use vlie_test_support as _;

/// Module `assign_operator`.
pub mod assign_operator;
/// Assignment plugin attribution.
pub mod assignment_plugin_attribution;
/// Callable applicability.
pub mod callable_applicability;
/// Delegate contract attribution.
pub mod delegate_contract_attribution;
/// Class, field, index and construction expression lookup.
pub mod expression_lookup;
/// Extension property priority.
pub mod extension_property_priority;
/// Implicit parameter class recording.
pub mod implicit_parameter_class_recording;
/// Invocation candidate attribution and finishing.
pub mod invocation_attribution;
/// Iteration and component conventions.
pub mod iteration_and_component_conventions;
/// Java member attribution.
pub mod java_member_attribution;
/// Lambda and constructor-signature scheduling.
pub mod lambda_and_constructor_scheduling;
/// Literal receiver dispatch.
pub mod literal_receiver_dispatch;
/// Module `named_arguments`.
pub mod named_arguments;
/// Operator attribution.
pub mod operator_attribution;
/// Operator overload selection.
pub mod operator_overload_selection;
/// Module `operator_report`.
pub mod operator_report;
/// Parameter default attribution.
pub mod parameter_default_attribution;
/// Module `processor_facts`.
pub mod processor_facts;
/// Property call dispatch.
pub mod property_call_dispatch;
/// Property value checks.
pub mod property_value_checks;
/// Statement and control-flow expression attribution.
pub mod statement_attribution;
