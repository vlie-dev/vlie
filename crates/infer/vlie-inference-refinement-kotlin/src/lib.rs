// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin bare calls, extensions, invoke dispatch, and member resolution.

#[cfg(test)]
use vlie_test_support as _;

/// Assignment plugin receiver fit.
pub mod assignment_plugin_receiver_fit;
/// Bare candidate mapping.
pub mod bare_candidate_mapping;
/// Module `contract_returns`.
pub mod contract_returns;
/// Module `equality`.
pub mod equality;
/// Extension member lookup.
pub mod extension_member_lookup;
/// Extension overload mapping.
pub mod extension_overload_mapping;
/// Extension property receiver fit.
pub mod extension_property_receiver_fit;
/// Module `flow_match`.
pub mod flow_match;
/// Java property value.
pub mod java_property_value;
/// Module `kotlin_call_candidate`.
pub mod kotlin_call_candidate;
/// Kotlin candidate members.
pub mod kotlin_candidate_members;
/// Lambda candidate mapping.
pub mod lambda_candidate_mapping;
/// Loop control facts.
pub mod loop_control_facts;
/// Operator extension lookup.
pub mod operator_extension_lookup;
/// Property assignment types.
pub mod property_assignment_types;
/// Property invoke candidates.
pub mod property_invoke_candidates;
/// Receiver call candidates.
pub mod receiver_call_candidates;
/// Module `refinements_conditions`.
pub mod refinements_conditions;
/// Module `refinements_facts`.
pub mod refinements_facts;
/// Module `setter_access`.
pub mod setter_access;
/// Kotlin smart-cast application to places and callees.
pub mod smart_cast_application;
/// Kotlin flow refinements, assignment invalidation and alias tracking.
pub mod smart_cast_invalidation;
/// Module `when_facts`.
pub mod when_facts;
