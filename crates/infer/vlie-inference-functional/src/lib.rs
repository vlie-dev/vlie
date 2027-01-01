// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Functional-interface and callable-value applicability, method reference targets, and lambda argument constraints.

/// Checks callable values for nullability and missing invoke members.
pub mod function_value_checks;
/// Checks lambda and method-reference compatibility with functional overload candidates.
pub mod functional_applicability;
/// Matches Java getter methods to properties and compares their types.
pub mod java_getter_mapping;
/// Collects and completes Java poly-expression arguments and their nested inference constraints.
pub mod java_poly_arguments;
/// Compares Kotlin override signatures using erased arrays and parameter types.
pub mod kotlin_override_signatures;
/// Determines whether an added overload changes the declarations reached by existing calls.
pub mod new_overload_ops;
/// Resolves functional targets and method-reference parameter and return types.
pub mod reference_targets;
