// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin flow attribution, condition and contract refinements, smart casts, and loop and assignment facts.

#[cfg(test)]
use vlie_test_support as _;

/// Module `contract_returns`.
pub mod contract_returns;
/// Module `equality`.
pub mod equality;
/// Module `flow_match`.
pub mod flow_match;
/// Loop control facts.
pub mod loop_control_facts;
/// Module `refinements_conditions`.
pub mod refinements_conditions;
/// Module `refinements_facts`.
pub mod refinements_facts;
/// Kotlin smart-cast application to places and callees.
pub mod smart_cast_application;
/// Kotlin flow refinements, assignment invalidation and alias tracking.
pub mod smart_cast_invalidation;
/// Module `when_facts`.
pub mod when_facts;
