// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java and Kotlin type projections and platform type reads.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Kotlin function and reflective callable helpers classify function/reflection classes and synthesize `FunctionN`/`KFunctionN`/`KPropertyN` types. | pure data structure or algorithm | — | `tests/it/function_class.rs::function_and_reflected_class_helpers_cover_regular_suspend_and_properties` |
//! | Kotlin primitives project to JVM primitives at top level and boxed wrappers when nullable or in reference positions. | pure data structure or algorithm | — | `tests/it/java_view.rs::kotlin_primitives_map_to_jvm_primitives_at_top_and_wrappers_when_nullable_or_reference` |
//! | Kotlin function types project to JVM `FunctionN` and `suspend` `Continuation` signatures. | pure data structure or algorithm | — | `tests/it/java_view.rs::function_types_convert_to_jvm_function_n_and_suspend_continuation` |
//! | Deeply nested Kotlin-to-JVM type conversion completes without stack overflow. | pure data structure or algorithm | REQ-9889 | `tests/it/java_view.rs::deep_nested_conversion_is_stack_safe` |
//! | Kotlin reads Java primitives through modeled builtins when no standard library is on the classpath. | pure data structure or algorithm | — | `tests/it/kotlin_view.rs::kotlin_reads_java_primitives_with_modeled_builtins_without_stdlib` |
//! | Owner type-parameter substitution preserves occurrence nullability, warning projections, and capture self-placeholders. | pure data structure or algorithm | REQ-7460 | `tests/it/owner_subst.rs::substitute_preserves_occurrence_nullability_warnings_and_placeholders` |
//! | Declaration alpha-renaming preserves mixed occurrence nullability across function parameters and return arrays, leaving no old-owner occurrences. | pure data structure or algorithm | — | `tests/it/owner_subst.rs::declaration_renaming_preserves_occurrence_nullability` |
//! | View canonicalization projects Java types for Kotlin and preserves `WarningEnhancement`. | pure data structure or algorithm | REQ-7460 | `tests/it/platform_reading.rs::canonicalize_type_in_view_projects_java_types_and_preserves_warning_enhancement` |
//! | Identity canonicalization replaces expect declarations with reader-visible actuals stack-safely across deep nesting. | pure data structure or algorithm | REQ-9889 | `tests/it/platform_reading.rs::canonicalize_identities_in_view_survives_deep_nesting_without_projecting_primitives` |
//! | Structural type keys are deterministic across databases and O(V) on diamond DAGs. | pure data structure or algorithm | REQ-9889 | `tests/it/type_keys.rs::canonical_type_key_is_deterministic_and_linear_on_diamonds` |
//! | Type-variable owner collection walks every compound position and warning enhancement. | pure data structure or algorithm | — | `tests/it/type_keys.rs::collect_type_variable_owners_walks_every_compound_position_and_warning_enhancement` |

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
/// Deterministic structural type keys and type-variable owner collection.
pub mod type_keys;

pub use function_class::is_kotlin_function_type;
pub use kotlin_view::primitive_of;
pub use owner_subst::{rename_owner_type_params, substitute_owner_type_params};
pub use platform_reading::canonicalize_identities_in_view;
