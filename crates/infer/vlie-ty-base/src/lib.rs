// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Foundational type views, printers, inference table, counters, and
//! body-inference provider hooks for Vlie's type system.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(any(test, feature = "test-utils"))]
pub mod capture_fixtures;
/// Counters recording inference and type-system activity.
pub mod counters;
/// Kotlin function and reflective callable class helpers.
pub mod function_class;
/// Kotlin-to-JVM type projection for Java readers.
pub mod java_view;
/// Core Kotlin builtin and JVM-to-Kotlin type view helpers.
pub mod kotlin_view;
/// Owner type-parameter substitution and alpha-renaming.
pub mod owner_subst;
/// Platform-view type canonicalization.
pub mod platform_reading;
/// Link-time cold-path callbacks into body inference.
pub mod provider;
/// Inference-variable unification table.
pub mod table;
/// Deterministic structural type keys and type-variable owner collection.
pub mod type_keys;
/// Human-readable type formatting.
pub mod type_printer;

pub use function_class::is_kotlin_function_type;
pub use kotlin_view::primitive_of;
pub use owner_subst::{rename_owner_type_params, substitute_owner_type_params};
pub use platform_reading::canonicalize_identities_in_view;
pub use type_printer::{TypePart, TypePrinter};
