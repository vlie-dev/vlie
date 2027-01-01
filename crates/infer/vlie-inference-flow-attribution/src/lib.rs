// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Flow narrowing, contract effects, equality, assignment and loop invalidation, and smart-cast attribution in Java and Kotlin.

/// Kotlin `returns(...) implies` contract application at call sites.
pub mod contract_returns;
/// What Kotlin's `==` and `===` tell about the types of two equal operands.
pub mod equality;
/// Normal completion of loops in the forward inference walk.
pub mod loop_control_facts;
/// Transfers facts along the true and false outcomes of a condition.
pub mod refinements_conditions;
/// Derives flow facts from conditions, casts and non-null values.
pub mod refinements_facts;
/// Applies retained narrowing facts to local and member reads at an expression.
pub mod smart_cast_application;
/// Invalidates smart casts on assignment, loop entry and escaping writes.
pub mod smart_cast_invalidation;
/// Determines facts available at Kotlin when entries and after earlier entries fail.
pub mod when_facts;
