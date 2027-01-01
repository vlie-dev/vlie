// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin bare calls, extensions, invoke dispatch, and member resolution.

#[cfg(test)]
use vlie_test_support as _;

/// Module `assign_plugin`.
pub mod assign_plugin;
/// Module `bare_call`.
pub mod bare_call;
/// Module `call`.
pub mod call;
/// Module `contract_returns`.
pub mod contract_returns;
/// Module `equality`.
pub mod equality;
/// Module `extension`.
pub mod extension;
/// Module `extension_property`.
pub mod extension_property;
/// Kotlin flow refinements, assignment invalidation and alias tracking.
pub mod smart_cast_invalidation;
/// Module `flow_match`.
pub mod flow_match;
/// Module `func`.
pub mod func;
/// Module `invoke`.
pub mod invoke;
/// Module `java_property`.
pub mod java_property;
/// Module `kotlin_call`.
pub mod kotlin_call;
/// Module `kotlin_call_candidate`.
pub mod kotlin_call_candidate;
/// Module `loops`.
pub mod loops;
/// Module `operator_selection`.
pub mod operator_selection;
/// Module `property`.
pub mod property;
/// Module `receivers`.
pub mod receivers;
/// Module `refinements_conditions`.
pub mod refinements_conditions;
/// Module `refinements_facts`.
pub mod refinements_facts;
/// Kotlin smart-cast application to places and callees.
pub mod smart_cast_application;
/// Module `setter_access`.
pub mod setter_access;
/// Module `when_facts`.
pub mod when_facts;
