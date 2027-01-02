// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class, field and member type resolution, implicit receivers, property cycles, and callable receiver attribution.

/// Finds the receiver scopes that precede an unqualified call candidate.
pub mod bare_call_receiver_scope;
/// Computes the receiver type retained in a selected candidate result.
pub mod candidate_receiver_result;
/// Attributes Kotlin class literals and Java class conversions.
pub mod class_ref;
/// Probes and records the constraints imposed on a delegate receiver.
pub mod delegate_receiver_constraints;
/// Checks extension property declaration and receiver visibility at the use site.
pub mod extension_property_visibility;
/// Finds callable receiver invocations and checks their receiver parameters.
pub mod function_receiver_calls;
/// Returns the ordered implicit receiver types available at an expression.
pub mod implicit_receiver_queries;
/// Finds Java getter and setter candidates corresponding to a property name.
pub mod java_accessor_candidates;
/// Resolves member and class types and checks their accessibility at a use site.
pub mod member_access_and_type_resolution;
/// Detects recursively inferred properties and resolves their body declarations.
pub mod property_cycles;
/// Record-pattern component instantiation and receiver wildcard/capture projections.
pub mod record_patterns_and_projections;
