// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Mapping callable, extension, constructor and property-invoke candidates to arguments and receivers in Java and Kotlin.

/// Checks whether the assignment plugin applies to the actual property receiver.
pub mod assignment_plugin_receiver_fit;
/// Maps unqualified invocation candidates from functions, properties and receiver values.
pub mod bare_candidate_mapping;
/// Determines captured Kotlin expression types before approximation.
pub mod captured_type;
/// Identifies properties that expose a field declared explicitly in source.
pub mod explicit_property_fields;
/// Finds extension members and functions available through a receiver.
pub mod extension_member_lookup;
/// Computes the lookup key for cached extension operator candidates.
pub mod extension_operator_cache_key;
/// Maps extension overloads that accept the given receiver and its type arguments.
pub mod extension_overload_mapping;
/// Checks the actual receiver against an extension property's receiver type.
pub mod extension_property_receiver_fit;
/// Maps Java arguments to candidate parameters and completes unchecked nested invocations.
pub mod java_argument_mapping;
/// Represents a Kotlin call candidate and its typed constraints.
pub mod kotlin_call_candidate;
/// Orders Kotlin candidates by the receiver and declaration priority.
pub mod kotlin_call_priority;
/// Converts member candidates for Kotlin calls and checks override relationships.
pub mod kotlin_candidate_members;
/// Maps candidate parameter targets and argument positions for deferred lambda attribution.
pub mod lambda_candidate_mapping;
/// Checks applicability of candidates on Kotlin receivers whose members are mapped from Java.
pub mod mapped_members;
/// Collects extension functions implementing the required operator convention.
pub mod operator_extension_lookup;
/// Finds the type assigned through a field, setter or property.
pub mod property_assignment_types;
/// Collects callable property values competing at an invocation site.
pub mod property_invoke_candidates;
/// Collects call candidates through receiver and class members and explains lookup misses.
pub mod receiver_call_candidates;
/// Checks accessibility and writability of Kotlin property setters.
pub mod setter_access;
