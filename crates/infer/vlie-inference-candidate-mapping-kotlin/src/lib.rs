// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin call candidate mapping, applicability, selection, diagnostics, and smart casts.

#[cfg(test)]
use vlie_test_support as _;

/// Module `bare_call`.
pub mod bare_call;
/// Module `call`.
pub mod call;
/// Module `callable_ref_target`.
pub mod callable_ref_target;
/// Module `candidate`.
pub mod candidate;
/// Module `captured_type`.
pub mod captured_type;
/// Module `contracts`.
pub mod contracts;
/// Module `delegate`.
pub mod delegate;
/// Module `extension`.
pub mod extension;
/// Module `extension_property`.
pub mod extension_property;
/// Compatibility of deferred lambda targets.
pub mod deferred_lambda_compatibility;
/// Module `func`.
pub mod func;
/// Module `function_throws`.
pub mod function_throws;
/// Module `implicit_it`.
pub mod implicit_it;
/// Module `java_call`.
pub mod java_call;
/// Module `java_property`.
pub mod java_property;
/// Module `kotlin_call`.
pub mod kotlin_call;
/// Module `kotlin_call_mapping`.
pub mod kotlin_call_mapping;
/// Module `kotlin_call_priority`.
pub mod kotlin_call_priority;
/// Module `mapped_members`.
pub mod mapped_members;
/// Module `narrow_places`.
pub mod narrow_places;
/// Module `operator_selection`.
pub mod operator_selection;
/// Module `overload`.
pub mod overload;
/// Module `property`.
pub mod property;
/// Module `receivers`.
pub mod receivers;
/// Value and field-member lookup through receivers.
pub mod value_member_lookup;
