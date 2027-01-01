// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call applicability, postponed argument completion, overload
//! selection, invoke and delegate dispatch, and Java generic invocation
//! interoperation.

#[cfg(test)]
use vlie_test_support as _;

/// Bare call applicability.
pub mod bare_call_applicability;
/// Module `branch_join`.
pub mod branch_join;
/// Least upper bound of inferred branch types.
pub mod branch_type_join;
/// Call result completion.
pub mod call_result_completion;
/// Delegate operator selection.
pub mod delegate_operator_selection;
/// Extension applicability.
pub mod extension_applicability;
/// Function value dispatch.
pub mod function_value_dispatch;
/// Implicit parameter candidates.
pub mod implicit_parameter_candidates;
/// Invocation and lambda attribution.
pub mod invocation_and_lambda_attribution;
/// Invoke modifier checks.
pub mod invoke_modifier_checks;
/// Java invocation completion.
pub mod java_invocation_completion;
/// Module `java_nullability_sam`.
pub mod java_nullability_sam;
/// Module `kotlin_call_applicability`.
pub mod kotlin_call_applicability;
/// Module `kotlin_call_callee`.
pub mod kotlin_call_callee;
/// Module `kotlin_call_diagnostics`.
pub mod kotlin_call_diagnostics;
/// Module `kotlin_call_postponed`.
pub mod kotlin_call_postponed;
/// Module `kotlin_call_selection`.
pub mod kotlin_call_selection;
/// Kotlin receiver completion.
pub mod kotlin_receiver_completion;
/// Module `unstable_smartcast`.
pub mod unstable_smartcast;
