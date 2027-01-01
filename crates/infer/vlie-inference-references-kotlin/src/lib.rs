// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin contracts, DataFrame schema refinement, and Java nullability checks.

#[cfg(test)]
use vlie_test_support as _;

/// Module `bare_call`.
pub mod bare_call;
/// Module `branches`.
pub mod branches;
/// Module `call`.
pub mod call;
/// Module `callable_ref_candidates`.
pub mod callable_ref_candidates;
/// Module `callable_ref_changed`.
pub mod callable_ref_changed;
/// Module `callable_ref_declarations`.
pub mod callable_ref_declarations;
/// Module `callable_ref_matching`.
pub mod callable_ref_matching;
/// Module `callable_ref_mod`.
pub mod callable_ref_mod;
/// Module `convention`.
pub mod convention;
/// Module `entry_helpers`.
pub mod entry_helpers;
/// Module `extension`.
pub mod extension;
/// Module `extension_property`.
pub mod extension_property;
/// Module `flow`.
pub mod flow;
/// Module `func`.
pub mod func;
/// Module `integer_literal`.
pub mod integer_literal;
/// Module `invoke`.
pub mod invoke;
/// Module `operator_selection`.
pub mod operator_selection;
/// Module `property`.
pub mod property;
/// Module `receivers`.
pub mod receivers;
/// Module `resolve`.
pub mod resolve;
