// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin contract effects and stable places for flow narrowing.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Kotlin `callsInPlace` contract resolution extracts top-level, member, and getter effects, intersects overloaded candidates, and records in-place closures. | pure data structure or algorithm | REQ-6405 | `tests/it/contracts/effects_members_and_getters.rs::qualified_contract_call_works_without_import_while_shadowing_blocks_unqualified_contract` |
//! | Kotlin narrow-place resolution and stability classify locals, captures, aliases, receivers, property chains, sinks, and smart-cast failure diagnostics. | pure data structure or algorithm | REQ-6401, REQ-6405 | `tests/it/narrow_places/callee_targets.rs::called_on_found_in_scope_resolves_member_extension_and_rejects_non_members` |

/// Kotlin `callsInPlace` contract resolution for call-argument lambdas.
pub mod contracts;
/// Determines place identity and smart-cast stability for Kotlin flow facts.
pub mod narrow_places;
