// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated public contract tests for vlie-inference-functional.

#[cfg(test)]
mod fixtures;
#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod function_value_checks;

#[cfg(test)]
mod functional_applicability;

#[cfg(test)]
mod java_getter_mapping;

#[cfg(test)]
mod java_poly_arguments;

#[cfg(test)]
mod kotlin_override_signatures;

#[cfg(test)]
mod new_overload_ops;

#[cfg(test)]
mod reference_targets;
