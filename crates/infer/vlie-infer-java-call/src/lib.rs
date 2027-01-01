// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java overload selection, applicability diagnostics, diamond inference, and processor facts.

#[cfg(test)]
use vlie_test_support as _;

/// Module `bare_call`.
pub mod bare_call;
/// Module `call`.
pub mod call;
/// Module `candidate`.
pub mod candidate;
/// Module `class_ref`.
pub mod class_ref;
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
/// Module `invoke`.
pub mod invoke;
/// Module `java_call`.
pub mod java_call;
/// Module `java_property`.
pub mod java_property;
/// Module `operator_call`.
pub mod operator_call;
/// Module `overload`.
pub mod overload;
/// Module `property`.
pub mod property;
/// Module `receivers`.
pub mod receivers;
/// Module `receivers_tower`.
pub mod receivers_tower;
/// Module `resolve`.
pub mod resolve;
