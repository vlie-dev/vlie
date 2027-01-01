// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body lexical name lookup, capture scopes, flow-sensitive Java scope
//! completion, and query-aware constants.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Changing a Kotlin nested class’s capture scope revalidates its superclass arguments. | incremental recomputation | REQ-6216, REQ-6953 | `tests/it/hierarchy.rs::kotlin_nested_headers_resolve_aliases_and_captured_type_arguments` |
//! | Adding a same-package file invalidates a memoized failed lookup in both Java and Kotlin. | incremental recomputation | REQ-2508 | `tests/scope_lookup.rs::negative_dependency_invalidates_scope_answers_memo_when_new_file_is_added` |
//! | Deep local-class chains run linearly and cyclic parent links terminate safely. | pure data structure or algorithm | REQ-9889 | `tests/it/name_lookup.rs::class_layers_handles_deep_acyclic_chain_linearly_and_breaks_cycles` |
//! | Explicit-import completion candidates are ordered deterministically regardless of hash-map bucket order. | pure data structure or algorithm | REQ-2520 | `tests/it/name_lookup.rs::explicit_import_visible_names_are_sorted_deterministically` |

#[cfg(test)]
use vlie_test_support as _;

pub mod completion;
pub mod constant;
pub use vlie_declaration_resolution::convention;
pub use vlie_declaration_resolution::counters;
pub use vlie_declaration_resolution::hierarchy;
pub use vlie_declaration_resolution::import_map;
pub use vlie_declaration_resolution::receivers;
pub mod resolve;
pub mod scopes;
pub use vlie_declaration_resolution::sealed;
pub use vlie_declaration_resolution::type_imports;
pub use vlie_declaration_resolution::types;

pub use convention::{ConventionName, is_component_name, operator_functions, operator_tokens};
pub use hierarchy::{
    direct_supertypes_in, inherited_nested_types_in, kotlin_side, mapped_kotlin_class,
    resolve_nested_type_in, resolved_interfaces, resolved_interfaces_in, resolved_nested_type,
    resolved_nested_types, resolved_superclass, resolved_superclass_in,
    resolved_supertypes_complete,
};
pub use import_map::{
    FileImportMap, StaticImport, declaring_file_name, file_import_map, import_map_with,
    members_imported_from, resolution_diagnostics, static_imports,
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

/// Apply the memo budget to declaration and body resolution queries.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    vlie_declaration_resolution::set_memo_capacity(db, budget);
    resolve::set_memo_capacity(db, budget);
    constant::set_memo_capacity(db, budget);
}
