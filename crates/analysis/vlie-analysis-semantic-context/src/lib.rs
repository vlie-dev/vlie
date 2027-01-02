// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic check context, cached declaration facts, and traversal.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Anonymous sites share a single index and the correct creating expression. | property over generated input | — | `tests/it/java_anonymous_context.rs::anonymous_creations_are_indexed_once_per_context` |
//! | Body sites map statements to their owning function and enclosing HIR scope. | pure data structure or algorithm | — | `tests/it/java_anonymous_context.rs::body_sites_statements_maps_statements_to_function_loc_and_scope_idx` |
//! | Local type scope queries enforce JLS 6.3 declaration order within blocks. | pure data structure or algorithm | — | `tests/it/semantic_context_types.rs::local_type_scopes_and_block_ordering_follow_jls_6_3` |
//! | Lexical type lookup resolves enclosing members, header scopes, type-variable bounds, and Kotlin types. | pure data structure or algorithm | — | `tests/it/semantic_context_types.rs::resolve_type_ref_at_covers_java_lexical_inherited_header_bounds_and_kotlin` |
//! | `type_name_at` enforces header, local-type, member-type, and type-variable shadowing order. | pure data structure or algorithm | — | `tests/it/semantic_context_types.rs::type_name_at_and_names_type_variable_shadowing_matrix` |
//! | `declared_erasure` erases primitives, nested classes, arrays, varargs, and bounded or cyclic type variables. | pure data structure or algorithm | — | `tests/it/semantic_context_types.rs::declared_erasure_covers_primitives_classes_arrays_varargs_bounds_and_cycles` |
//! | Semantic check gating skips disabled configurable checks without constructing visitors. | configuration, project-model or command-line parsing | REQ-3915 | `tests/it/semantic_traversal_and_checks.rs::gate_open_and_run_semantic_checks_respect_diagnostics_config` |
//! | Universal semantic visitors run in CST pre-order ahead of kind-specific visitors. | pure data structure or algorithm | — | `tests/it/semantic_traversal_and_checks.rs::universal_dispatch_visits_every_cst_node_in_preorder_before_kind_specific` |
//! | Java `declared_class` distinguishes top-level, nested, namesake, and body-local classes and rejects non-types. | pure data structure or algorithm | — | `tests/it/semantic_common.rs::declared_class_java_top_level_nested_namesake_and_body_local` |
//! | Kotlin `declared_class` resolves top-level, nested, companion, and local classes and rejects non-types. | pure data structure or algorithm | — | `tests/it/semantic_common.rs::declared_class_kotlin_top_level_nested_companions_and_non_types` |
//! | Cross-file `resolve_in_owner` and `erasure_key` resolve type references in the declaring owner's imports. | pure data structure or algorithm | — | `tests/it/semantic_common.rs::resolve_in_owner_and_erasure_key_honor_owner_imports_and_type_shapes` |

pub mod semantic;
