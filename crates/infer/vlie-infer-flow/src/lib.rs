// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Control-flow statement/pattern/branch inference, refinements conditions, and class facts.

#[cfg(test)]
use vlie_test_support as _;

/// Module `assign_operator`.
pub mod assign_operator;
/// Module `assign_plugin`.
pub mod assign_plugin;
/// Module `bare_call`.
pub mod bare_call;
/// Module `call`.
pub mod call;
/// Module `convention`.
pub mod convention;
/// Module `delegate`.
pub mod delegate;
/// Module `entry_helpers`.
pub mod entry_helpers;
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
/// Module `invoke`.
pub mod invoke;
/// Module `java_call`.
pub mod java_call;
/// Module `named_arguments`.
pub mod named_arguments;
/// Module `operator_call`.
pub mod operator_call;
/// Module `operator_report`.
pub mod operator_report;
/// Module `operator_selection`.
pub mod operator_selection;
/// Module `processor_facts`.
pub mod processor_facts;
/// Module `property`.
pub mod property;
/// Module `resolve`.
pub mod resolve;
