// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-reference resolution, parameterized supertypes, declared
//! bounds, known_subtypes, and body class signatures.

/// Declared upper-bound queries for type parameters.
pub mod declared_bounds;
/// Value-based and identity-requiring type predicates.
pub mod identity;
/// Java local and anonymous class signature diagnostics.
pub mod java_body_class_signature;
/// Validated Java upper-bound expansion and nominal readability checks.
pub mod java_bounds;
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
pub use java_bounds::{expand_java_upper_bounds, nominal_type_is_readable};
pub use kotlin_nullability::{definitely_non_null, holds_null, non_null};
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
