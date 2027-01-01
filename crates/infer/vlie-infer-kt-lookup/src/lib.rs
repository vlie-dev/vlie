// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin receiver tower, property and Java-property lookup, class refs, and implicit it.

#[cfg(test)]
use vlie_test_support as _;

/// Module `call`.
pub mod call;
/// Module `candidate`.
pub mod candidate;
/// Module `delegate`.
pub mod delegate;
/// Module `extension_property`.
pub mod extension_property;
/// Module `func`.
pub mod func;
/// Module `functional`.
pub mod functional;
/// Module `overload`.
pub mod overload;
/// Module `receivers`.
pub mod receivers;
/// Module `resolve`.
pub mod resolve;
/// Module `solve`.
pub mod solve;
