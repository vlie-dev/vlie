// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call result and argument completion, postponed callback scheduling, receiver and function-value dispatch, and Java generic invocation attribution.

/// Checks whether an unqualified call or classifier candidate takes the known arguments.
pub mod bare_call_applicability;
/// Completes unresolved branches against their common inferred type.
pub mod branch_join;
/// Completes invocation results, nested Kotlin constraints and generic member return types.
pub mod call_result_completion;
/// Checks extension invocation applicability and attributes the selected call.
pub mod extension_applicability;
/// Dispatches calls through function values, scoped extensions or invoke members.
pub mod function_value_dispatch;
/// Collects call candidates supplied by implicit lambda parameters.
pub mod implicit_parameter_candidates;
/// Attributes invocation and lambda bodies using candidate targets and expected arguments.
pub mod invocation_and_lambda_attribution;
/// Completes Java generic invocations against deferred argument and target constraints.
pub mod java_invocation_completion;
/// Resolves the callee and its expected argument targets.
pub mod kotlin_call_callee;
/// Schedules and completes postponed Kotlin callback arguments.
pub mod kotlin_call_postponed;
/// Completes a Kotlin call selected through an explicit receiver.
pub mod kotlin_receiver_completion;
