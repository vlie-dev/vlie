// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Override tables, abstract inherited member closures, super-member
//! lookup, and Kotlin interface delegation.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | JLS 8.4.8 package-private methods are inherited within the same package across a foreign-package superclass. | pure data structure or algorithm | REQ-9739 | `tests/it/abstract_members/closure_core.rs::jls_8_4_8_package_private_methods_are_inherited_within_same_package_across_foreign_superclass` |
//! | Inherited method closure ordering and method metadata follow superclass-before-interfaces hierarchy invariants. | pure data structure or algorithm | REQ-9739 | `tests/it/abstract_members/closure_core.rs::closure_order_methods_and_method_metadata_follow_hierarchy_invariants` |
//! | Subclass `private` methods participate in override checks for weaker-access enforcement while `static` methods do not. | pure data structure or algorithm | REQ-9739 | `tests/it/abstract_members/overrides_and_impls.rs::private_own_methods_participate_in_override_checks_while_static_methods_do_not` |
//! | `first_unimplemented_abstract` follows `javac`'s search order and reverse declaration order. | pure data structure or algorithm | REQ-9739 | `tests/it/abstract_members/unimplemented_core.rs::first_unimplemented_abstract_follows_javac_search_and_reverse_declaration_order` |
//! | Own `private` and `static` methods suppress inherited interface conflict diagnostics, matching `javac`. | pure data structure or algorithm | REQ-9739 | `tests/it/abstract_members/interface_conflicts.rs::private_and_static_own_methods_suppress_inherited_interface_conflicts_matching_javac` |
//! | Own `private` and `static` methods suppress parameterized collision diagnostics, matching `javac`. | pure data structure or algorithm | REQ-9739 | `tests/it/abstract_members/collisions_and_integration.rs::private_and_static_own_methods_suppress_parameterized_collisions_matching_javac` |
//! | Delegate method resolution erases raw delegates and substitutes parameterized and wildcard arguments accurately. | pure data structure or algorithm | — | `tests/it/delegates_and_mapped_super/delegated_methods.rs::methods_of_erases_raw_delegate_and_substitutes_parameterized_and_wildcard_args` |
//! | Uncertain `by`-delegation conflicts propagate to the slot and its subclasses in `override_table`. | pure data structure or algorithm | — | `tests/it/override_table/declared_and_migrated.rs::uncertain_delegated_conflict_propagates_to_slot_and_subclass` |
//! | `Comparer::definite_nullness_differs` handles deep shared-DAG `Flexible` types iteratively without exponential blowup. | pure data structure or algorithm | REQ-9889 | `tests/it/override_table/definite_nullness.rs::definite_nullness_differs_on_deep_shared_flexible_dag_without_exponential_blowup` |
//! | Call-scope `kotlin_super_candidates` prefers an abstract method over a concrete property of the same name. | pure data structure or algorithm | — | `tests/it/super_members/candidates.rs::call_scope_prefers_abstract_method_over_concrete_property_of_same_name` |
//! | `kotlin_super_candidates` prunes extended ancestors across concrete, abstract, and diamond hierarchies. | pure data structure or algorithm | — | `tests/it/super_members/candidates.rs::subsupertype_prunes_extended_ancestor_across_concrete_abstract_and_diamond_hierarchies` |
//! | `super_member_implementation` resolves Kotlin `by`-delegated methods and properties. | pure data structure or algorithm | — | `tests/it/super_members/implementation.rs::super_member_implementation_handles_kotlin_by_delegation_for_methods_and_properties` |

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
    Comparer, DelegatedMember, MemberOverrides, MemberSlot, OverrideTable, TableMember,
    TableParameter, override_table,
};
pub use super_members::{SuperAccess, kotlin_super_candidates};
