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
//!   resolve.rs    — resolve_name_in_body, resolve_path, is_visible
//!   receivers.rs  — Kotlin implicit receiver computation + DSL marker check
//!   convention.rs — ConventionName, the method names constructs call by convention
//!   unresolved_type.rs — the diagnostic for a signature type that names nothing
//! ```
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Deep Java string concatenation folds on a default test stack | property over generated input | REQ-1200, REQ-2202 | `constant::tests::folds_ten_thousand_left_nested_string_operands` |

pub mod completion;
pub mod constant;
mod convention;
pub mod counters;
pub mod import_map;
pub(crate) mod receivers;
pub mod resolve;
pub mod scopes;
pub mod sealed;
pub mod source_path;
pub mod types;
mod unresolved_type;

pub use convention::ConventionName;
pub use import_map::{
    FileImportMap, declaring_file_name, file_import_map, resolution_diagnostics, set_memo_capacity,
};
pub use receivers::{
    MemberUse, bound_offers_member, class_inherits_member_type, class_on_path,
    compute_static_receivers, dsl_markers_of, enclosing_member_type_is_ambiguous, on_demand_types,
    resolve_supertype_ref, resolve_supertype_ref_in, resolve_type_ref_in_class,
    resolve_type_ref_in_class_in, resolve_type_ref_to_id, resolve_type_ref_to_id_in_class_scope,
    type_var_member_type, type_var_offers_member,
};
pub use resolve::{
    InnerClassSupertypes, UseSite, WrittenSupertypes, capture_site, captures_local,
    enclosing_type_ids, inner_class_supertype_ids, is_inherited, is_inherited_by, is_visible,
    members_over_type_closure, package_class, resolve_callee_in_body, resolve_extension_in_body,
    resolve_extension_property_in_body, resolve_name_in_body, resolve_name_in_body_any,
    resolve_name_in_class, resolve_path, visible_by_origin, visible_names_at,
};
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, ScopeData, ScopeIdx, ScopeKind,
};
pub use sealed::permitted_subtypes;
pub use unresolved_type::{WrittenTypeName, unresolved_type_name};
// ScopeIdx is a type alias with a lifetime from vlie-hir — re-exported via scopes module.
pub use types::{
    CompletionCandidate, CompletionCandidateKind, ImportTarget, Namespace, PathResolution,
    ResolvedName, StarImport, StarImportSource,
};
