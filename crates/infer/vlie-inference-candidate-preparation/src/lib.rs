// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate preparation and diagnostics, receiver and property lookup, and argument binding across Java and Kotlin.

/// Finds the receiver of an unqualified call candidate.
pub mod bare_call_receiver_selection;
/// Diagnoses rejected candidate arguments, bounds and receiver selection failures.
pub mod candidate_diagnostics;
/// Prepares constructor, member and extension candidates and their type constraints.
pub mod candidate_preparation;
/// Probes an extension property's delegated receiver and result type.
pub mod delegate_extension_probe;
/// Constructs a candidate from the extension declaration reached by lookup.
pub mod extension_candidate;
/// Resolves implicit and explicit extension property members.
pub mod extension_property_lookup;
/// Constructs a candidate signature for a callable function value.
pub mod function_value_candidate;
/// Finds Java accessor members exposed as Kotlin properties.
pub mod java_property_lookup;
/// Obtains the value type of a Java property candidate.
pub mod java_property_value;
/// Maps Kotlin call arguments to parameters and expected types.
pub mod kotlin_call_mapping;
/// Collects receiver member candidates and converts their parameter signatures.
pub mod kotlin_receiver_members;
/// The members a mapped Kotlin type has from its Java class (SPC-0530).
pub mod mapped_member_projection;
/// Finds the receiver that exposes a property member at the use site.
pub mod member_property_receiver;
/// Local-delegate identity and dispatch receiver queries for property reads.
pub mod place_receivers;
/// Finds value and field members through receiver types and applies their visibility rules.
pub mod value_member_lookup;
