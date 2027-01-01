// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin operators, assignments, delegates, loops, callable references, and postponed calls.

#[cfg(test)]
use vlie_test_support as _;

/// Module `bare_call`.
pub mod bare_call;
/// Module `branch_join`.
pub mod branch_join;
/// Module `call`.
pub mod call;
/// Module `convention`.
pub mod convention;
/// Module `delegate`.
pub mod delegate;
/// Module `extension`.
pub mod extension;
/// Module `flow`.
pub mod flow;
/// Module `func`.
pub mod func;
/// Module `implicit_it`.
pub mod implicit_it;
/// Module `invoke`.
pub mod invoke;
/// Module `java_call`.
pub mod java_call;
/// Module `java_nullability_checks`.
pub mod java_nullability_checks;
/// Module `java_nullability_sam`.
pub mod java_nullability_sam;
/// Module `kotlin_call`.
pub mod kotlin_call;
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
/// Module `unstable_smartcast`.
pub mod unstable_smartcast;
