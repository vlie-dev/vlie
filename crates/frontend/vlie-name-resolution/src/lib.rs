// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import maps, type hierarchy, implicit receivers, lexical name
//! resolution, and query-aware constants.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A recursive hierarchy lookup recovers and an edit replaces the provisional answer. | incremental recomputation | REQ-6216 | `tests/it/hierarchy.rs::qualified_supertype_cycle_recovers_and_revalidates` |
//! | Editing an import changes the superclass answer. | incremental recomputation | REQ-6216 | `tests/it/hierarchy.rs::editing_imports_revalidates_resolved_superclass` |
//! | Changing a Kotlin nested class’s capture scope revalidates its superclass arguments. | incremental recomputation | REQ-6216, REQ-6953 | `tests/it/hierarchy.rs::kotlin_nested_headers_resolve_aliases_and_captured_type_arguments` |
//! | Editing body-class imports, inherited members, completeness, and ambiguity revalidates the hierarchy and body lookups. | incremental recomputation | REQ-6216 | `tests/it/body_hierarchy.rs::resolved_nested_types_and_completeness_revalidate_across_salsa_edits` |
//! | Files that import each other's static members keep the supertypes their headers name. | incremental recomputation | REQ-6216 | `tests/it/hierarchy.rs::files_importing_static_members_of_each_other_keep_their_superclasses` |
//! | The hierarchy reads the superclass and nested member types of binary declarations. | bytecode decoding | REQ-6216 | `tests/crates/vlie-name-resolution-tests/tests/it/import_map_api.rs::hierarchy_queries_read_bytecode_superclass_and_member_types` |
//! | Kotlin compiler module names invalidate Java-view member names without a source edit. | incremental recomputation | REQ-3005 | `tests/it/internal_names.rs::internal_names_follow_the_owning_compilation` |
//! | Adding a same-package file invalidates a memoized failed lookup in both Java and Kotlin. | incremental recomputation | REQ-2508 | `tests/scope_lookup.rs::negative_dependency_invalidates_scope_answers_memo_when_new_file_is_added` |
//! | Cyclic supertypes and companion hierarchies terminate safely. | pure data structure or algorithm | REQ-9889 | `tests/it/name_lookup.rs::cyclic_supertypes_and_companions_terminate_safely` |
//! | Deep local-class chains run linearly and cyclic parent links terminate safely. | pure data structure or algorithm | REQ-9889 | `tests/it/name_lookup.rs::class_layers_handles_deep_acyclic_chain_linearly_and_breaks_cycles` |
//! | Explicit-import completion candidates are ordered deterministically regardless of hash-map bucket order. | pure data structure or algorithm | REQ-2520 | `tests/it/name_lookup.rs::explicit_import_visible_names_are_sorted_deterministically` |
//! | Out-of-bounds `first_implicit` on a mutated `FileImportMap` never panics in name or type lookup. | error path that no source file can reach | REQ-2536 | `tests/it/name_lookup.rs::malformed_first_implicit_beyond_on_demand_len_does_not_panic` |
//! | Same-package classpath types, binary nested star imports, and qualified binary paths resolve. | bytecode decoding | REQ-2508 | `tests/it/name_lookup.rs::bytecode_same_package_nested_type_and_qualified_path` |
//! | Overriding a bytecode method shadows only the matching erased signature and keeps sibling overloads. | bytecode decoding | REQ-2522 | `tests/it/member_closure_erasure.rs::member_closure_shadows_bytecode_override_while_keeping_sibling_overload` |

#[cfg(test)]
use vlie_test_support as _;

pub mod completion;
pub mod constant;
pub mod convention;
pub mod counters;
pub mod hierarchy;
pub mod import_map;
pub mod receivers;
pub mod resolve;
pub mod scopes;
pub mod sealed;
pub mod type_imports;
pub mod types;

pub use convention::{ConventionName, is_component_name, operator_functions, operator_tokens};
pub use hierarchy::{
    direct_supertypes_in, inherited_nested_types_in, kotlin_side, mapped_kotlin_class,
    resolve_nested_type_in, resolved_interfaces, resolved_interfaces_in, resolved_nested_type,
    resolved_nested_types, resolved_superclass, resolved_superclass_in,
    resolved_supertypes_complete,
};
pub use import_map::{
    FileImportMap, StaticImport, declaring_file_name, file_import_map, import_map_with,
    members_imported_from, resolution_diagnostics, set_memo_capacity, static_imports,
    uncompletable_prefix,
};
pub use receivers::{
    MemberUse, bound_offers_member, class_inherits_member_type, class_on_path, dsl_markers_of,
    enclosing_member_type_is_ambiguous, resolve_supertype_ref, resolve_supertype_ref_in,
    resolve_type_ref_in_class, resolve_type_ref_in_class_in, resolve_type_ref_to_id_in_class_scope,
    type_var_member_type, type_var_offers_member,
};
pub use resolve::{
    CaptureSite, CapturedLocal, ResolutionFacts, SwitchFacts, UseSite, WrittenFacts, capture_scope,
    capture_site, captured_local, class_layers, enclosing_type_ids,
    extension_properties_of_dispatch_for_use, has_api_hidden_unqualified_reference, is_inherited,
    is_inherited_by, is_kotlin_callable_available, is_kotlin_callable_available_at,
    is_kotlin_member_available, is_visible, java_file_scope, kotlin_supertype_argument_classifiers,
    members_over_type_closure, members_over_type_closure_any, package_callable_class,
    package_class, resolve_callable_type_name, resolve_callee_in_body, resolve_extension_in_body,
    resolve_extension_in_body_any, resolve_extension_in_written_scopes,
    resolve_extension_property_in_body, resolve_extension_property_in_body_for_use,
    resolve_extension_property_in_written_scopes, resolve_kotlin_call_in_body,
    resolve_kotlin_variable_in_body, resolve_kotlin_variable_in_body_any,
    resolve_kotlin_variable_in_body_any_for_use, resolve_kotlin_variable_in_body_for_use,
    resolve_matching_kotlin_variable_in_body, resolve_matching_value_in_body, resolve_name_in_body,
    resolve_name_in_body_any, resolve_name_in_class, resolve_path, resolve_reference_name_in_body,
    visible_by_origin, without_functions,
};
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, ScopeData, ScopeIdx, ScopeKind,
};
pub use sealed::{permitted_subtypes, permitted_subtypes_with_completeness};
pub use type_imports::{aliased_class, on_demand_types, resolve_type_ref_to_id};
pub use types::{
    ImportTarget, Namespace, PathResolution, ResolvedName, StarImport, StarImportSource,
};
