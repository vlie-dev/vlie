// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference problem solving, constraint assembly, refinements join/facts, and match flow.

#[cfg(test)]
use vlie_test_support as _;

/// Module `assign_plugin`.
pub mod assign_plugin;
/// Module `call`.
pub mod call;
/// Module `candidate`.
pub mod candidate;
/// Module `class_facts`.
pub mod class_facts;
/// Module `convention`.
pub mod convention;
/// Module `flow`.
pub mod flow;
/// Module `func`.
pub mod func;
/// Module `implicit_it`.
pub mod implicit_it;
/// Module `invoke`.
pub mod invoke;
/// Module `java_call`.
pub mod java_call;
/// Module `java_property`.
pub mod java_property;
/// Module `kotlin_call`.
pub mod kotlin_call;
/// Module `lambda_values`.
pub mod lambda_values;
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
/// Module `receivers`.
pub mod receivers;
/// Module `resolve`.
pub mod resolve;
