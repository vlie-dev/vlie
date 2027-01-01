// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin receiver tower, property and Java-property lookup, class refs, and implicit it.

#[cfg(test)]
use vlie_test_support as _;

/// Applicability of callable receivers and receiver arguments.
pub mod receiver_applicability;
/// Module `candidate`.
pub mod candidate;
/// Module `delegate`.
pub mod delegate;
/// Module `extension_property`.
pub mod extension_property;
/// Callable-reference arities, exact signatures and target matching.
pub mod callable_reference_signatures;
/// Module `functional`.
pub mod functional;
/// Module `overload`.
pub mod overload;
/// Module `receivers`.
pub mod receivers;
/// Member value-type lookup.
pub mod member_type_lookup;
/// Module `solve`.
pub mod solve;
