// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression and statement attribution for operators, assignments,
//! calls, delegates, parameters, and literals.

/// Selects the operator implementing a Kotlin compound assignment.
pub mod assign_operator;
/// Attributes the configured Kotlin assignment plugin's operator call.
pub mod assignment_plugin_attribution;
/// Checks applicability of callable member candidates to the given invocation.
pub mod callable_applicability;
/// Checks delegate-receiver constraints and conventional property operator contracts.
pub mod delegate_contract_attribution;
/// Attributes class, field, index and member-access expressions.
pub mod expression_lookup;
/// Selects the most specific applicable extension property.
pub mod extension_property_priority;
/// Records the inferred implicit parameter class at a lambda receiver.
pub mod implicit_parameter_class_recording;
/// Attributes invocations and reports rejected arguments and constructors.
pub mod invocation_attribution;
/// Resolves iterator and destructuring component operators and detects ambiguity.
pub mod iteration_and_component_conventions;
/// Attributes Java member invocations through their selected receiver.
pub mod java_member_attribution;
/// Schedules deferred lambda attribution and completes constructor signatures.
pub mod lambda_and_constructor_scheduling;
/// Selects the receiver type for operator calls on integer literals.
pub mod literal_receiver_dispatch;
/// Determines the available parameter names for a Kotlin named argument.
pub mod named_arguments;
/// Attributes conventional operators, indexed writes and comparison results.
pub mod operator_attribution;
/// Collects operator candidates and selects the applicable overload.
pub mod operator_overload_selection;
/// Reports Kotlin operator lookup failures.
pub mod operator_report;
/// Attributes a parameter default against its declared type.
pub mod parameter_default_attribution;
/// Applies annotation processor plugin facts during Java inference.
pub mod processor_facts;
/// Dispatches Java and Kotlin property values through their callable members.
pub mod property_call_dispatch;
/// Checks that an attributed value is compatible with the declaring property type.
pub mod property_value_checks;
/// Checks statements, declared locals and unsafe calls during the body walk.
pub mod statement_attribution;
