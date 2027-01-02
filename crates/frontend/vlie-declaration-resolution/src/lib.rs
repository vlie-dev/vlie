// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import maps, declaration hierarchies, written receiver and type resolution,
//! visibility, and inherited member lookup.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A recursive hierarchy lookup recovers and an edit replaces the provisional answer. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy.rs::qualified_supertype_cycle_recovers_and_revalidates` |
//! | Editing an import changes the superclass answer. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy.rs::editing_imports_revalidates_resolved_superclass` |
//! | Editing body-class imports, inherited members, completeness, and ambiguity revalidates the hierarchy and body lookups. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/body_hierarchy.rs::resolved_nested_types_and_completeness_revalidate_across_salsa_edits` |
//! | Files that import each other's static members keep the supertypes their headers name. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy.rs::files_importing_static_members_of_each_other_keep_their_superclasses` |
//! | The hierarchy reads the superclass and nested member types of binary declarations. | bytecode decoding | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_map_api.rs::hierarchy_queries_read_bytecode_superclass_and_member_types` |
//! | Kotlin compiler module names invalidate Java-view member names without a source edit. | incremental recomputation | REQ-3005 | `tests/crates/vlie-declarations-kotlin-tests/tests/it/internal_names.rs::internal_names_follow_the_owning_compilation` |
//! | Cyclic supertypes and companion hierarchies terminate safely. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs::cyclic_supertypes_and_companions_terminate_safely` |
//! | Out-of-bounds `first_implicit` on a mutated `FileImportMap` never panics in name or type lookup. | error path that no source file can reach | REQ-2536 | `tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs::malformed_first_implicit_beyond_on_demand_len_does_not_panic` |
//! | Same-package classpath types, binary nested star imports, and qualified binary paths resolve. | bytecode decoding | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs::bytecode_same_package_nested_type_and_qualified_path` |
//! | Overriding a bytecode method shadows only the matching erased signature and keeps sibling overloads. | bytecode decoding | REQ-2522 | `tests/crates/vlie-declaration-resolution-tests/tests/it/member_closure_erasure.rs::member_closure_shadows_bytecode_override_while_keeping_sibling_overload` |
//! | Declaration visibility respects file and package boundaries. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/access_between_files.rs::each_visibility_reaches_its_files_and_packages` |
//! | Kotlin callables are gated by the declared language version. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/callable_availability.rs::a_member_is_available_from_the_version_it_names` |
//! | Callable and variable lookups filter candidate kinds. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/candidate_filters.rs::a_call_keeps_methods_and_a_variable_lookup_the_rest` |
//! | Kotlin hierarchy lookup uses mapped Java class identities. | pure data structure or algorithm | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy_mapped_classes.rs::a_mapped_java_class_is_a_kotlin_class_to_kotlin_code` |
//! | Inherited nested types respect visibility. | pure data structure or algorithm | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy_nested_types.rs::a_class_inherits_only_the_member_types_it_can_access` |
//! | Java body edits preserve superclass queries. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy_reuse.rs::an_edit_outside_the_header_of_a_java_class_runs_no_supertypes_query` |
//! | Java header lookup searches enclosing classes before file scope. | pure data structure or algorithm | REQ-2518 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy_scopes.rs::a_java_header_searches_the_classes_around_it_then_the_file` |
//! | Implicit and explicit Java supertypes depend on the class kind. | pure data structure or algorithm | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy_source_supertypes.rs::a_java_declaration_has_its_clauses_and_the_root_of_its_kind` |
//! | Header and body imports bind the same class. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_agreement.rs::a_class_header_and_a_body_name_the_same_class` |
//! | An import diagnostic covers the relevant source range. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_diagnostics.rs::a_diagnostic_covers_the_import_it_is_about` |
//! | Java single imports bind canonical type names. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_java_named.rs::a_single_type_import_binds_a_type_of_any_kind_by_its_canonical_name` |
//! | Java on-demand imports accept packages and types. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_java_star.rs::a_star_import_names_a_package_or_a_type` |
//! | A Java static import preserves every matching static member. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_java_static.rs::a_static_import_binds_every_static_member_of_the_name` |
//! | Kotlin imports bind all matching top-level declarations. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_kotlin.rs::an_import_binds_every_top_level_declaration_of_the_name` |
//! | Kotlin type imports obey scope priority. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_kotlin_types.rs::a_named_import_comes_before_the_package_and_that_before_star_imports` |
//! | Single imports override package and star-import candidates. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_on_demand.rs::a_single_import_answers_before_the_package_and_star_imports` |
//! | Body edits preserve cached import maps and diagnostics. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_reuse.rs::an_edit_to_a_body_computes_no_import_map` |
//! | Same-package types take precedence over star imports. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-declaration-resolution-tests/tests/it/import_type_lookup.rs::a_class_of_the_package_hides_what_star_imports_bring_in` |
//! | Kotlin scope traversal continues past scopes with no suitable candidate. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-declaration-resolution-tests/tests/it/kotlin_scopes.rs::a_scope_that_offers_nothing_the_use_keeps_is_passed_over` |
//! | Methods inherited through unrelated supertypes remain candidates. | pure data structure or algorithm | REQ-2522 | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_java_closure.rs::abstract_methods_of_unrelated_supertypes_stay_beside_each_other_at_any_depth` |
//! | Member shapes expand alias parameters when matching overrides. | pure data structure or algorithm | REQ-2522 | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_kotlin_closure.rs::a_typealias_in_a_parameter_type_is_the_type_it_stands_for` |
//! | Body-only edits preserve member closures. | incremental recomputation | REQ-6216 | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_reuse.rs::an_edit_outside_the_declarations_leaves_a_closure_uncomputed` |
//! | An evicted member closure recomputes to the same declarations. | incremental recomputation | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_reuse.rs::an_evicted_closure_computes_to_an_equal_answer` |
//! | Cancellation leaves member closure queries retryable. | concurrency or cancellation | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_reuse.rs::a_cancelled_closure_is_computed_again` |
//! | Source and bytecode member signatures use the same erasure. | bytecode decoding | REQ-2522 | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_shapes.rs::a_source_method_hides_the_class_file_method_of_its_erasure` |
//! | Java qualified type lookup selects members of the first resolved classifier. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/receiver_class_scope.rs::the_first_name_of_a_java_type_decides_what_the_rest_selects_from` |
//! | DSL markers are inherited through the receiver hierarchy. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/receiver_dsl_markers.rs::a_class_carries_the_markers_on_it_and_on_its_supertypes` |
//! | Type-parameter receivers expose their bounds. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/receiver_static.rs::a_type_parameter_receiver_stands_for_its_bounds` |
//! | Type-variable member lookup selects the first applicable bound. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/receiver_type_variables.rs::a_class_type_variable_selects_a_static_member_type_of_its_first_bound_with_one` |
//! | The negation token of a containment operator calls no separate function. | pure data structure or algorithm | REQ-9966 | `tests/crates/vlie-declaration-resolution-tests/tests/it/resolution_conventions.rs::the_exclamation_mark_of_not_in_calls_no_function` |
//! | Operator convention names round-trip through their representation. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/resolution_conventions.rs::every_convention_name_reads_back_as_itself` |
//! | Import target debug formatting identifies the target kind. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-resolution-tests/tests/it/resolution_types.rs::an_import_target_prints_its_kind_without_the_database` |
//! | An explicit permits clause names the permitted subtypes. | pure data structure or algorithm | REQ-2518 | `tests/crates/vlie-declaration-resolution-tests/tests/it/sealed_types.rs::a_written_clause_permits_the_classes_it_names` |
//! | A deeper Kotlin override replaces a Java platform method. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-declaration-resolution-tests/tests/it/members_kotlin_closure.rs::a_kotlin_override_of_a_java_method_hides_it` |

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
