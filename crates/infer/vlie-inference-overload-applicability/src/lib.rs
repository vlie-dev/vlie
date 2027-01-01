// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overload applicability, receiver compatibility, functional
//! signatures, candidate constraint assembly, and selection.

#[cfg(test)]
use vlie_test_support as _;

/// Call constraints.
pub mod call_constraints;
/// Callable-reference arities, exact signatures and target matching.
pub mod callable_reference_signatures;
/// Candidate constraints.
pub mod candidate_constraints;
/// Delegate receiver solving.
pub mod delegate_receiver_solving;
/// Functional descriptors.
pub mod functional_descriptors;
/// Member value-type lookup.
pub mod member_type_lookup;
/// Overload selection.
pub mod overload_selection;
/// Applicability of callable receivers and receiver arguments.
pub mod receiver_applicability;
/// Receiver reachability.
pub mod receiver_reachability;
/// Source extension property.
pub mod source_extension_property;
