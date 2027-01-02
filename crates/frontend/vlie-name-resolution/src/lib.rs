// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body lexical name lookup, capture scopes, flow-sensitive Java scope
//! completion, and query-aware constants.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Changing a Kotlin nested class’s capture scope revalidates its superclass arguments. | incremental recomputation | REQ-6216, REQ-6953 | `tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy.rs::kotlin_nested_headers_resolve_aliases_and_captured_type_arguments` |
//! | Adding a same-package file invalidates a memoized failed lookup in both Java and Kotlin. | incremental recomputation | REQ-2508 | `tests/scope_lookup.rs::negative_dependency_invalidates_scope_answers_memo_when_new_file_is_added` |
//! | Deep local-class chains run linearly and cyclic parent links terminate safely. | pure data structure or algorithm | REQ-9889 | `tests/it/name_lookup.rs::class_layers_handles_deep_acyclic_chain_linearly_and_breaks_cycles` |
//! | Block completion follows the completion rules of its statements. | property over generated input | — | `tests/crates/vlie-name-resolution-tests/tests/it/completion_generated.rs::a_block_completes_by_the_rules_of_its_statements` |
//! | Generated Java integer expressions fold using two’s complement arithmetic. | property over generated input | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_generated.rs::a_java_integer_expression_has_the_value_of_twos_complement_arithmetic` |
//! | Only final initialized Java fields qualify as constants. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_java_fields.rs::a_field_is_constant_when_it_is_final_and_initialized` |
//! | A definitely matched pattern variable shadows a constant field. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/constant_java_scopes.rs::a_pattern_variable_in_force_hides_a_constant_field` |
//! | A local Kotlin variable shadows a file constant. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::a_local_variable_hides_a_constant` |
//! | Kotlin constant intrinsics obey the language version. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_language_versions.rs::string_and_char_functions_are_gated` |
//! | Library constants resolve through simple and qualified names. | bytecode decoding | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_libraries.rs::a_library_constant_is_read_by_its_simple_and_its_qualified_name` |
//! | A function-valued property declared through an alias competes with an intrinsic call in its scope. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_callable_rivals.rs::a_property_of_a_value_that_can_be_called_hides_an_intrinsic` |
//! | A constant cycle has no value from any entry point. | pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_resolution.rs::a_loop_of_constants_has_no_value_from_any_entry` |
//! | Edits preserving constant declarations reuse constant queries. | incremental recomputation | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_reuse.rs::an_edit_that_changes_no_constant_computes_none_again` |
//! | An evicted constant evaluation recomputes to the same values. | incremental recomputation | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_reuse.rs::an_evicted_body_answers_as_before` |
//! | A cancelled constant query can be rerun. | concurrency or cancellation | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_reuse.rs::a_cancelled_computation_runs_again_to_the_right_answer` |
//! | A local class captures the nearest visible local at its declaration. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_captures.rs::a_capture_takes_the_nearest_local_in_scope_at_the_class` |
//! | Extension call lookup examines scopes in priority order. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_extensions.rs::a_call_asks_each_scope_in_turn` |
//! | Java locals become visible at their declaration within the block. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_java.rs::a_local_is_in_scope_only_in_the_rest_of_its_block` |
//! | A non-inner Kotlin nested class cannot capture outer instance members. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_kotlin.rs::a_nested_class_passes_over_an_outer_instance_member` |
//! | Java qualified paths prefer variables, types, and packages in that order. | pure data structure or algorithm | REQ-2508 | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_paths.rs::a_java_path_starts_at_a_variable_then_a_type_then_a_package` |
//! | Unrelated body edits reuse scope answers and uses. | incremental recomputation | — | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_reuse.rs::an_edit_outside_a_body_leaves_its_answers_uncomputed` |
//! | Evicted scope answers and uses recompute identically. | incremental recomputation | — | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_reuse.rs::evicted_answers_and_uses_compute_to_equal_ones` |
//! | A cancelled scope query is retryable. | concurrency or cancellation | — | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_reuse.rs::a_cancelled_scope_is_computed_again` |
//! | Lexical Kotlin rivals map named arguments and optional parameters. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::a_nearer_function_takes_the_call_of_an_intrinsic` |
//! | Invoke rivals require context arguments in lexical scope. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::invoke_rival_requires_its_context_arguments` |
//! | Java invoke rivals require compatible arguments and access. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_callable_rivals.rs::java_invoke_rivals_take_only_compatible_arguments` |
//! | Outer nested classifiers shadow file aliases in name and call lookup. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-name-resolution-tests/tests/it/lookup_kotlin.rs::an_outer_classifier_precedes_a_file_alias` |
//! | Named varargs and positional varargs take different argument forms. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::named_varargs_take_arrays_and_positional_varargs_take_elements` |
//! | Local and captured invoke extensions retain operator modifiers. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::local_operator_invoke_rivals_take_the_call` |
//! | Context arguments retain nullability and generic parameters. | port contract or isolated crate boundary | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs::context_arguments_keep_nullability_and_generic_types` |
//! | Nullable invoke receivers follow type parameter bounds. | pure data structure or algorithm | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_callable_rivals.rs::nullable_invoke_receivers_follow_type_parameter_bounds` |
//! | Java class-file invoke rivals use their actual method signatures. | bytecode decoding | — | `tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_callable_rivals.rs::binary_java_invoke_rivals_take_only_compatible_arguments` |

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
    members_imported_from, resolution_diagnostics, static_imports, uncompletable_prefix,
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
    resolve_extension_property_in_body_for_use, resolve_extension_property_in_written_scopes,
    resolve_kotlin_call_in_body, resolve_kotlin_variable_in_body,
    resolve_kotlin_variable_in_body_any, resolve_kotlin_variable_in_body_any_for_use,
    resolve_kotlin_variable_in_body_for_use, resolve_matching_kotlin_variable_in_body,
    resolve_matching_value_in_body, resolve_name_in_body, resolve_name_in_body_any,
    resolve_name_in_class, resolve_path, resolve_reference_name_in_body, visible_by_origin,
    without_functions,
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
