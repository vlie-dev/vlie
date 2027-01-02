// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-reference resolution, parameterized supertypes, declared
//! bounds, known_subtypes, and body class signatures.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `bound_is_erroneous` detects type-variable-first intersections, local-class additional bounds, and every invalid kind combination. | pure data structure or algorithm | — | `tests/it/declared_bounds/validation.rs::bound_is_erroneous_covers_type_param_first_local_class_additional_and_all_kind_combinations` |
//! | `names_annotation` resolves qualified packages, imports, scope shadowing, and inner-class origins accurately. | pure data structure or algorithm | — | `tests/it/identity/annotations.rs::names_annotation_covers_qualified_packages_imports_scope_shadowing_and_inner_origin` |
//! | Java body class signature checks report member selection through type variables across scopes, chains, and diamonds. | pure data structure or algorithm | — | `tests/it/java_body_class_signature.rs::type_variable_member_selection_across_scopes_chains_and_diamonds` |
//! | `definitely_non_null` fast-paths non-null types and narrows concrete nullability under declared bounds. | pure data structure or algorithm | — | `tests/it/kotlin_nullability/non_null.rs::non_null_fast_path_and_concrete_nullability_narrowing` |
//! | A local class in a creator body shadows an inherited member type of an enclosing qualified anonymous class. | pure data structure or algorithm | — | `tests/qualified_anonymous.rs::local_class_in_creator_shadows_inherited_member_type_of_enclosing_qualified_anonymous` |
//! | Library class closed-type flags cover all bytecode kinds and keep non-final enums open. | pure data structure or algorithm | — | `tests/it/subtypes/closed_and_known.rs::library_class_closed_flags_cover_all_bytecode_kinds_and_non_final_enum_is_open` |
//! | A method body edit does not run `known_subtypes` again. | incremental recomputation | — | `tests/it/subtypes/closed_and_known.rs::editing_a_method_body_runs_the_query_no_more` |
//! | Parameterized supertype walks on generic local classes preserve nullable and platform occurrence nullability. | pure data structure or algorithm | — | `tests/it/supertypes/generics_and_locals.rs::local_supertypes_preserves_nullable_and_platform_occurrence_nullability` |
//! | Local supertype owner substitution rewrites nested type arguments beyond 64 levels iteratively without dropping inner substitutions. | pure data structure or algorithm | REQ-9889 | `tests/it/supertypes/local_substitution.rs::local_supertypes_substitutes_deeply_nested_type_args_past_64_levels` |
//! | Multi-compilation supertype walks isolate each compilation's platform release hierarchy over a shared multi-release archive path. | pure data structure or algorithm | — | `tests/it/supertypes/compilation_views.rs::list_hierarchy_respects_the_platform_release` |
//! | Editing a class supertype clause invalidates the memoized parameterized supertype closure. | incremental recomputation | — | `tests/it/supertypes/parameterized.rs::editing_a_supertype_invalidates_the_memo` |
//! | Function supertype arguments resolve under both Kotlin declared views and JVM views. | pure data structure or algorithm | — | `tests/it/supertypes_raw/function_and_primitive_args.rs::type_arg_from_supertype_arg_function_in_kotlin_declared_view_and_jvm_view` |
//! | Scoped type-reference resolution enforces type-parameter precedence and local-class lookup. | pure data structure or algorithm | — | `tests/it/type_resolve/scoped_params.rs::resolve_type_ref_with_optional_type_params_scoped_enforces_precedence_and_local_lookup` |

/// Declared upper-bound queries for type parameters.
pub mod declared_bounds;
/// Value-based and identity-requiring type predicates.
pub mod identity;
/// Java local and anonymous class signature diagnostics.
pub mod java_body_class_signature;
/// Kotlin type-parameter nullability helpers backed by declared bounds.
pub mod kotlin_nullability;
/// Qualified anonymous class name resolution.
pub mod qualified_anonymous;
/// Known subtype indices for closed and sealed types.
pub mod subtypes;
/// Direct and parameterized supertype closure queries.
pub mod supertypes;
/// Pure type-reference resolution and owner substitution.
pub mod type_resolve;

pub use declared_bounds::{
    bound_is_erroneous, declared_bounds_as_written, type_parameter_upper_bounds,
};
pub use qualified_anonymous::{
    resolve_callee_in_body, resolve_name_in_body, resolve_name_in_body_any,
};
pub use subtypes::{
    KnownSubtypes, KotlinSealedSubtypes, file_named_types, known_subtypes, kotlin_sealed_subtypes,
    warm_subtypes, workspace_subtypes,
};
pub use supertypes::{
    body_class_named, direct_supertypes, is_raw_class_type, lexically_enclosing_class,
    parameterized_supertypes, resolve_body_class_member_type, supertypes_resolved,
};
pub use type_resolve::resolve_type_ref_with_owner;
