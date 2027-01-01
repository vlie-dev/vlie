// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin contract effects and stable places for flow narrowing.

/// Kotlin `callsInPlace` contract resolution for call-argument lambdas.
pub mod contracts;
/// Determines place identity and smart-cast stability for Kotlin flow facts.
pub mod narrow_places;
