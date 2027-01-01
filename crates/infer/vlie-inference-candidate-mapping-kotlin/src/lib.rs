// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin callable and property candidate mapping, receiver and
//! argument binding, overload preparation, and candidate facts.

#[cfg(test)]
use vlie_test_support as _;

/// Assignment plugin receiver fit.
pub mod assignment_plugin_receiver_fit;
/// Bare call receiver selection.
pub mod bare_call_receiver_selection;
/// Bare candidate mapping.
pub mod bare_candidate_mapping;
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
/// Extension member lookup.
pub mod extension_member_lookup;
/// Extension operator cache key.
pub mod extension_operator_cache_key;
/// Extension overload mapping.
pub mod extension_overload_mapping;
/// Extension property lookup.
pub mod extension_property_lookup;
/// Extension property receiver fit.
pub mod extension_property_receiver_fit;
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
/// Java property value.
pub mod java_property_value;
/// Module `kotlin_call_candidate`.
pub mod kotlin_call_candidate;
/// Module `kotlin_call_mapping`.
pub mod kotlin_call_mapping;
/// Module `kotlin_call_priority`.
pub mod kotlin_call_priority;
/// Kotlin candidate members.
pub mod kotlin_candidate_members;
/// Kotlin receiver members.
pub mod kotlin_receiver_members;
/// Lambda candidate mapping.
pub mod lambda_candidate_mapping;
/// Module `mapped_members`.
pub mod mapped_members;
/// Member property receiver.
pub mod member_property_receiver;
/// Method reference attribution.
pub mod method_reference_attribution;
/// Module `narrow_places`.
pub mod narrow_places;
/// Operator extension lookup.
pub mod operator_extension_lookup;
/// Property assignment types.
pub mod property_assignment_types;
/// Property invoke candidates.
pub mod property_invoke_candidates;
/// Receiver call candidates.
pub mod receiver_call_candidates;
/// Module `setter_access`.
pub mod setter_access;
/// Value and field-member lookup through receivers.
pub mod value_member_lookup;
