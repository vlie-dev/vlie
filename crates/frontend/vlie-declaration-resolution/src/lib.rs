// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import maps, declaration hierarchies, written receiver and type resolution,
//! visibility, and inherited member lookup.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A recursive hierarchy lookup recovers and an edit replaces the provisional answer. | incremental recomputation | REQ-6216 | `tests/crates/vlie-name-resolution-tests/tests/it/hierarchy.rs::qualified_supertype_cycle_recovers_and_revalidates` |
//! | Editing an import changes the superclass answer. | incremental recomputation | REQ-6216 | `tests/crates/vlie-name-resolution-tests/tests/it/hierarchy.rs::editing_imports_revalidates_resolved_superclass` |
//! | Editing body-class imports, inherited members, completeness, and ambiguity revalidates the hierarchy and body lookups. | incremental recomputation | REQ-6216 | `tests/crates/vlie-name-resolution-tests/tests/it/body_hierarchy.rs::resolved_nested_types_and_completeness_revalidate_across_salsa_edits` |
//! | Files that import each other's static members keep the supertypes their headers name. | incremental recomputation | REQ-6216 | `tests/crates/vlie-name-resolution-tests/tests/it/hierarchy.rs::files_importing_static_members_of_each_other_keep_their_superclasses` |
//! | The hierarchy reads the superclass and nested member types of binary declarations. | bytecode decoding | REQ-6216 | `tests/crates/vlie-name-resolution-tests/tests/it/import_map_api.rs::hierarchy_queries_read_bytecode_superclass_and_member_types` |
//! | Kotlin compiler module names invalidate Java-view member names without a source edit. | incremental recomputation | REQ-3005 | `tests/crates/vlie-name-resolution-tests/tests/it/internal_names.rs::internal_names_follow_the_owning_compilation` |
//! | Cyclic supertypes and companion hierarchies terminate safely. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs::cyclic_supertypes_and_companions_terminate_safely` |
//! | Out-of-bounds `first_implicit` on a mutated `FileImportMap` never panics in name or type lookup. | error path that no source file can reach | REQ-2536 | `tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs::malformed_first_implicit_beyond_on_demand_len_does_not_panic` |
//! | Same-package classpath types, binary nested star imports, and qualified binary paths resolve. | bytecode decoding | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs::bytecode_same_package_nested_type_and_qualified_path` |
//! | Overriding a bytecode method shadows only the matching erased signature and keeps sibling overloads. | bytecode decoding | REQ-2522 | `tests/crates/vlie-name-resolution-tests/tests/it/member_closure_erasure.rs::member_closure_shadows_bytecode_override_while_keeping_sibling_overload` |

pub mod convention;
pub mod counters;
pub mod hierarchy;
pub mod import_map;
pub mod receivers;
pub mod resolve;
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
    enclosing_type_ids, is_inherited, is_inherited_by, is_kotlin_callable_available,
    is_kotlin_callable_available_at, is_kotlin_member_available, is_visible, java_file_scope,
    members_over_type_closure, members_over_type_closure_any, package_callable_class,
    package_class, resolve_callable_type_name, visible_by_origin, without_functions,
};
pub use sealed::{permitted_subtypes, permitted_subtypes_with_completeness};
pub use type_imports::{aliased_class, on_demand_types, resolve_type_ref_to_id};
pub use types::{
    ImportTarget, Namespace, PathResolution, ResolvedName, StarImport, StarImportSource,
};

