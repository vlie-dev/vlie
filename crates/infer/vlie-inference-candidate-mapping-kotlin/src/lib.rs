// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call candidate mapping, applicability, selection, diagnostics, and smart casts.

#[cfg(test)]
use vlie_test_support as _;

/// Bare call receiver selection.
pub mod bare_call_receiver_selection;
/// Module `callable_ref_target`.
pub mod callable_ref_target;
/// Candidate diagnostics.
pub mod candidate_diagnostics;
/// Candidate preparation.
pub mod candidate_preparation;
/// Module `captured_type`.
pub mod captured_type;
/// Module `contracts`.
pub mod contracts;
/// Compatibility of deferred lambda targets.
pub mod deferred_lambda_compatibility;
/// Delegate extension probe.
pub mod delegate_extension_probe;
/// Explicit property fields.
pub mod explicit_property_fields;
/// Extension candidate.
pub mod extension_candidate;
/// Extension operator cache key.
pub mod extension_operator_cache_key;
/// Extension property lookup.
pub mod extension_property_lookup;
/// Module `function_throws`.
pub mod function_throws;
/// Function value candidate.
pub mod function_value_candidate;
/// Implicit parameter entry.
pub mod implicit_parameter_entry;
/// Java argument mapping.
pub mod java_argument_mapping;
/// Java property lookup.
pub mod java_property_lookup;
/// Module `kotlin_call_mapping`.
pub mod kotlin_call_mapping;
/// Module `kotlin_call_priority`.
pub mod kotlin_call_priority;
/// Kotlin receiver members.
pub mod kotlin_receiver_members;
/// Module `mapped_members`.
pub mod mapped_members;
/// Member property receiver.
pub mod member_property_receiver;
/// Method reference attribution.
pub mod method_reference_attribution;
/// Module `narrow_places`.
pub mod narrow_places;
/// Value and field-member lookup through receivers.
pub mod value_member_lookup;
