// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Override tables, abstract inherited member closures, super-member
//! lookup, and Kotlin interface delegation.

#[cfg(test)]
use vlie_test_support as _;

/// Inherited method closures, unimplemented abstracts, and parameterized collisions.
pub mod abstract_members;
/// Kotlin `by`-delegated method resolution.
pub mod delegates;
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
pub use override_table::{
    Comparer, DelegatedMember, MemberOverrides, MemberSlot, OverrideTable, SignatureMatch,
    TableMember, TableParameter, override_table,
};
pub use super_members::{SuperAccess, kotlin_super_candidates};
