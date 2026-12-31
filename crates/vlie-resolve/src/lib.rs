// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Name resolution for the Vlie platform.
//!
//! Implements the two-layer resolution model described in
//! `project/specs/SPC-0600-name-resolution.md`:
//!
//! - **Layer 1 — `FileImportMap`** (`import_map` module): per-file import
//!   resolution built from `item_tree`. Invalidated only by import or package
//!   changes, never by body edits.
//!
//! - **Layer 2 — `BodyScopes`** (`scopes` module): per-function scope tree
//!   built during HIR lowering and returned inside `BodyWithSourceMap`.
//!   Invalidated whenever `function_body` is re-computed.
//!
//! - **Resolution entry points** (`resolve` module): `resolve_name_in_body`
//!   (the seven-step simple-name tower) and `resolve_path` (segment-by-segment
//!   qualified path resolution), plus `is_visible` visibility filtering.
//!   `resolve_name_in_body_any` is the same tower without the visibility
//!   filter, for callers that need to distinguish "not found" from "found,
//!   but inaccessible" (resolve-then-flag — see the Error Recovery section
//!   (now "Failure paths") in the specification above).
//!
//! ## Crate layout
//!
//! ```text
//! vlie-resolve/src/
//!   lib.rs        — this file; re-exports
//!   types.rs      — ResolvedName, Namespace, PathResolution, ImportTarget, StarImport
//!   import_map.rs — FileImportMap, file_import_map query
//!   scopes.rs     — BodyScopes, ScopeData, ScopeKind, ImplicitReceiver (types only)
//!   resolve/      — resolve_name_in_body, resolve_path, is_visible, member_closure, visible_names
//!   receivers.rs  — Kotlin implicit receiver computation + DSL marker check
//!   convention.rs — ConventionName, the method names constructs call by convention
//!   declaration_tokens.rs — the tokens of a file's declarations
//!   hierarchy.rs — tracked direct hierarchy and member-type resolution
//!   type_imports.rs — the class a written type names through its file's imports
//!   subtype_edges.rs — the stored per-file supertype names
//!   word_filter.rs — the stored per-file identifier Bloom filter
//!   unresolved_type.rs — the diagnostic for a signature type that names nothing
//! ```
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Stored subtype edges equal the live ones, and list every declared type. | incremental recomputation | REQ-8305 | `subtype_edges::tests::stored_edges_equal_the_live_ones` |
//! | A recursive hierarchy lookup recovers and an edit replaces the provisional answer. | incremental recomputation | REQ-6216 | `tests/it/hierarchy.rs::qualified_supertype_cycle_recovers_and_revalidates` |
//! | Editing an import changes the superclass answer. | incremental recomputation | REQ-6216 | `tests/it/hierarchy.rs::editing_imports_revalidates_resolved_superclass` |
//! | Changing a Kotlin nested class’s capture scope revalidates its superclass arguments. | incremental recomputation | REQ-6216, REQ-6953 | `tests/it/hierarchy.rs::kotlin_nested_headers_resolve_aliases_and_captured_type_arguments` |
//! | Editing body-class imports, inherited members, completeness, and ambiguity revalidates the hierarchy and body lookups. | incremental recomputation | REQ-6216 | `tests/it/body_hierarchy.rs::resolved_nested_types_and_completeness_revalidate_across_salsa_edits` |
//! | Files that import each other's static members keep the supertypes their headers name. | incremental recomputation | REQ-6216 | `tests/it/hierarchy.rs::files_importing_static_members_of_each_other_keep_their_superclasses` |
//! | The hierarchy reads the superclass and nested member types of binary declarations. | bytecode decoding | REQ-6216 | `import_map::tests::hierarchy_queries_read_bytecode_superclass_and_member_types` |
//! | Building a file's subtype edges runs no full parse. | incremental recomputation | REQ-1007 | `subtype_edges::tests::the_index_runs_no_full_parse` |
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
mod convention;
pub mod counters;
mod declaration_tokens;
mod hierarchy;
pub mod import_map;
pub(crate) mod receivers;
pub mod resolve;
pub mod scopes;
pub mod sealed;
pub mod source_path;
pub mod subtype_edges;
mod type_imports;
pub mod types;
mod unresolved_type;
pub mod word_filter;

pub use convention::{ConventionName, is_component_name, operator_functions, operator_tokens};
pub use declaration_tokens::{DeclarationPart, for_each_declaration_token, walk_declarations};
pub use hierarchy::{
    direct_supertypes_in, inherited_nested_types_in, inherited_nested_types_through, kotlin_side,
    mapped_kotlin_class, resolve_nested_type_in, resolved_interfaces, resolved_interfaces_in,
    resolved_nested_type, resolved_nested_types, resolved_superclass, resolved_superclass_in,
    resolved_supertypes_complete,
};
pub use import_map::{
    FileImportMap, declaring_file_name, file_import_map, import_map_with, resolution_diagnostics,
    set_memo_capacity, uncompletable_prefix,
};
pub use receivers::{
    MemberUse, bound_offers_member, class_inherits_member_type, class_on_path,
    compute_static_receivers, dsl_markers_of, enclosing_member_type_is_ambiguous,
    resolve_supertype_ref, resolve_supertype_ref_in, resolve_type_ref_in_class,
    resolve_type_ref_in_class_in, resolve_type_ref_to_id_in_class_scope, type_var_member_type,
    type_var_offers_member,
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
    visible_by_origin, visible_names_at, without_functions,
};
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, ScopeData, ScopeIdx, ScopeKind,
};
pub use sealed::{permitted_subtypes, permitted_subtypes_with_completeness};
pub use type_imports::{aliased_class, on_demand_types, resolve_type_ref_to_id};
pub use unresolved_type::{WrittenTypeName, unresolved_type_name};
// ScopeIdx is a type alias with a lifetime from vlie-hir — re-exported via scopes module.
pub use types::{
    CompletionCandidate, CompletionCandidateKind, ImportTarget, Namespace, PathResolution,
    ResolvedName, StarImport, StarImportSource,
};
