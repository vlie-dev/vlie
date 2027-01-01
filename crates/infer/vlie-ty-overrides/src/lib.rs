// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Override tables, abstract member closures, super-member lookup, Kotlin
//! interface delegation, and Java nullability enhancement.

#[cfg(test)]
use vlie_test_support as _;

/// Inherited method closures, unimplemented abstracts, and parameterized collisions.
pub mod abstract_members;
/// Kotlin `by`-delegated method resolution.
pub mod delegates;
/// Java nullability enhancement from source annotations, bytecode, and overrides.
pub mod java_nullability;
/// Mapped Java super-member filtering for Kotlin override scopes.
pub mod mapped_super;
/// Per-class override tables and signature matching.
pub mod override_table;
/// Super-member lookup and Kotlin `super` candidate resolution.
pub mod super_members;

pub use abstract_members::{
    InheritedConflict, InheritedConflictReason, InheritedImplementation, InheritedMethod,
    InheritedMethodClosure, ParameterizedCollision, ParameterizedCollisionKind,
    UnimplementedAbstract, deprecation_checked_overrides, first_unimplemented_abstract,
    inherited_interface_conflicts, inherited_interface_implementations, inherited_method_closure,
    intersection_conflict, overridden_methods, parameterized_collisions,
};
pub use java_nullability::{NullabilityScope, java_null_marked};
pub use override_table::{
    Comparer, DelegatedMember, MemberOverrides, MemberSlot, OverrideTable, SignatureMatch,
    TableMember, TableParameter, override_table,
};
pub use super_members::{SuperAccess, kotlin_super_candidates};
