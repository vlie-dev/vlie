// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overload applicability, receiver compatibility, functional
//! signatures, candidate constraint assembly, and selection.

/// Call constraints.
pub mod call_constraints;
/// Builds callable reference signatures from source and binary member declarations.
pub mod callable_reference_signatures;
/// Candidate constraints.
pub mod candidate_constraints;
/// Delegate receiver solving.
pub mod delegate_receiver_solving;
/// Functional descriptors.
pub mod functional_descriptors;
/// Resolves member types through the receiver and its instantiated supertypes.
pub mod member_type_lookup;
/// Overload selection.
pub mod overload_selection;
/// Checks whether an invocation receiver satisfies a candidate's constraints.
pub mod receiver_applicability;
/// Receiver reachability.
pub mod receiver_reachability;
/// Source extension property.
pub mod source_extension_property;
