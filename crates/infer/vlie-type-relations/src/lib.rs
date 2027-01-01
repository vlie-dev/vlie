// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping, LUB/GLB, castability, type tests, and override return-type
//! substitutability.

#[cfg(test)]
use vlie_test_support as _;

/// Castability and pattern-matching type conversions.
pub mod castability;
/// Functional interface (SAM) classification.
pub mod functional;
/// Kotlin inline call-argument classification.
pub mod inline_argument;
/// Member parameter types, erasures, throws clauses, and override return checks.
pub mod member_parameters;
/// Override return-type substitutability and raw unchecked conversions.
pub mod override_return;
/// Subtype checker, LUB, GLB, function subtyping, integer literals, and primitives.
pub mod subtype_checker;
/// Type-test applicability checks (`instanceof` / `is` / patterns).
pub mod type_tests;

pub use castability::{
    boxed_primitive_of, is_unconditional_pattern_match, is_unconditionally_exact_primitive,
    pattern_subtype_applicable,
};
pub use override_return::ReturnSubstitution;
pub use subtype_checker::SubtypeChecker;
pub use type_tests::{tests_castable_type, tests_non_reifiable_type, tests_unconditional_pattern};
