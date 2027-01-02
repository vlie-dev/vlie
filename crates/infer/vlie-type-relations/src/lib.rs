// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtype, cast, member, and SAM relations.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Array-to-class castability follows JLS 5.5 (`Object`, `Cloneable`, `Serializable`). | pure data structure or algorithm | — | `tests/it/castability/primitives.rs::array_class_castability_follows_jls_5_5` |
//! | Generic invariant and wildcard castability detects disjoint type arguments, raw casts, and outer enclosing types. | pure data structure or algorithm | — | `tests/it/castability/references.rs::generic_invariant_and_wildcard_disjointness` |
//! | `as_sub` solves forward, nested, rigid, raw, and inner enclosing downcasts for pattern applicability. | pure data structure or algorithm | — | `tests/it/castability/patterns.rs::as_sub_solves_forward_nested_unused_rigid_conflicting_raw_and_inner_enclosing` |
//! | Array castability erases type-parameter and captured element types cleanly. | pure data structure or algorithm | — | `tests/it/castability/generics.rs::erasure_depth_erases_type_param_and_captured_inside_array` |
//! | Java sealed interfaces are admitted for SAM conversion only under the legacy Kotlin SAM rule. | pure data structure or algorithm | — | `tests/it/functional/admission.rs::java_sealed_interface_admitted_only_under_legacy_kotlin_rule` |
//! | Cross-interface generic methods with the same erasure merge into one SAM only when their substituted signatures are override-equivalent. | pure data structure or algorithm | — | `tests/it/functional/overrides.rs::distinct_superinterfaces_with_same_erasure_and_incompatible_generics_do_not_merge` |
//! | Kotlin inline-argument classification maps named arguments, defaults, trailing lambdas, and varargs to declared parameter kinds. | pure data structure or algorithm | — | `tests/it/inline_argument/calls.rs::named_arguments_defaults_trailing_lambdas_and_varargs_map_to_declared_params` |
//! | Kotlin inline-argument classification reads `@kotlin.Metadata` bytecode inline functions and named array constructors. | pure data structure or algorithm | — | `tests/it/inline_argument/bytecode.rs::kotlin_metadata_bytecode_inline_functions_and_named_array_constructors` |
//! | Parameter erasure resolves leftmost declared bounds and cross-owner type parameters accurately. | pure data structure or algorithm | — | `tests/it/member_parameters/erasure.rs::parameter_erasure_leftmost_declared_bounds_and_cross_owner_type_params` |
//! | Kotlin function-type bounds erase consistently to `kotlin.jvm.functions.FunctionN` and unbounded Kotlin type parameters erase to `kotlin.Any` (`java.lang.Object`) without a JDK on the classpath. | pure data structure or algorithm | — | `tests/it/member_parameters/erasure.rs::parameter_erasure_kotlin_function_bounds_and_unbounded_without_jdk` |
//! | Parameterized supertype lookup distinguishes raw enclosing outer types from parameterized ones. | pure data structure or algorithm | — | `tests/it/override_return/raw_unchecked.rs::has_parameterized_supertype_of_raw_vs_parameterized_enclosing_outer` |
//! | Wildcard containment retries with stripped nullability when platform nullability occurs inside an intersection or captured bound. | pure data structure or algorithm | REQ-8473 | `tests/it/subtype_checker/core_rules.rs::bounded_argument_retries_nullability_inside_intersection_and_capture` |
//! | The least containing argument of a mutually bounded capture names whole captures. | pure data structure or algorithm | REQ-2446 | `tests/it/subtype_checker/generics_and_variance.rs::least_containing_argument_of_a_mutually_bounded_capture_names_whole_captures` |
//! | Star wildcard containment checks every component of an intersection supertype. | pure data structure or algorithm | — | `tests/it/subtype_checker/generics_and_variance.rs::star_within_upper_bound_checks_every_intersection_component` |
//! | Symmetric invariant generic comparisons over deep diamond DAGs stay linear via memoization even after a reused checker's memo cache saturates. | pure data structure or algorithm | REQ-9889 | `tests/it/subtype_checker/rigid_and_memo.rs::saturated_memo_stays_linear_on_fresh_deep_invariant_generics` |
//! | JLS LUB orders intersection parts deterministically in the compilation view. | pure data structure or algorithm | — | `tests/it/subtype_lub_glb/lub_basic.rs::jls_lub_orders_intersection_parts_in_the_compilation_view` |
//! | Function value signatures walk subclasses, intersections, and type-parameter bounds while respecting the Java view. | pure data structure or algorithm | — | `tests/it/subtype_functions_ilt_prims/functions.rs::function_value_signature_in_view_walks_subclasses_intersections_bounds_and_respects_java_view` |
//! | Java `instanceof` type tests check castability across plain, binding, and record patterns. | pure data structure or algorithm | — | `tests/it/type_tests/castable.rs::tests_castable_type_works_for_plain_pattern_and_record_pattern_instanceof` |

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
mod type_tests;

pub use castability::{
    boxed_primitive_of, is_unconditional_pattern_match, is_unconditionally_exact_primitive,
    pattern_subtype_applicable,
};
pub use override_return::ReturnSubstitution;
pub use subtype_checker::SubtypeChecker;
pub use type_tests::{tests_castable_type, tests_non_reifiable_type, tests_unconditional_pattern};
