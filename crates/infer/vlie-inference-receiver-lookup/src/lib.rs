// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core expression/member/type resolution, capture projection, and shared utilities.

#[cfg(test)]
use vlie_test_support as _;

/// Module `assign_plugin`.
pub mod assign_plugin;
/// Module `bare_call`.
pub mod bare_call;
/// Module `call`.
pub mod call;
/// Module `candidate`.
pub mod candidate;
/// Module `checked_callback_thrown`.
pub mod checked_callback_thrown;
/// Module `convention`.
pub mod convention;
/// Module `delegate`.
pub mod delegate;
/// Module `extension`.
pub mod extension;
/// Module `extension_property`.
pub mod extension_property;
/// Module `flow`.
pub mod flow;
/// Module `func`.
pub mod func;
/// Module `implicit_it`.
pub mod implicit_it;
/// Unwrapping callable value types.
pub mod callable_type;
/// Module `java_call`.
pub mod java_call;
/// Module `java_property`.
pub mod java_property;
/// Module `kotlin_call`.
pub mod kotlin_call;
/// Module `lint_denotes_type`.
pub mod lint_denotes_type;
/// Module `nullable_inference`.
pub mod nullable_inference;
/// Module `operator_call`.
pub mod operator_call;
/// Module `operator_selection`.
pub mod operator_selection;
/// Module `overload`.
pub mod overload;
/// Module `property`.
pub mod property;
/// Module `receiver_bounds`.
pub mod receiver_bounds;
/// Implicit and explicit receiver scope and class qualification.
pub mod receiver_scope;
/// Module `receivers_tower`.
pub mod receivers_tower;
/// Visibility and expansion of type closures.
pub mod visible_type_closure;
