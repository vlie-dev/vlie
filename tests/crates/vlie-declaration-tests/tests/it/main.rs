// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public declaration indexing, visibility, type projection, Kotlin
//! facade, and declaration provider tests.

use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_name_resolution as _;
use vlie_test_support as _;

mod view_queries;
mod warm_top_levels;
mod warm_types;

mod item_tree_api;
mod jvm_projection;
mod kotlin_contracts;
mod kotlin_expanded_type;
mod kotlin_type_aliases;
mod kotlin_type_projection;
mod mapped_types;

mod declaration_visibility;

mod workspace_type_index;

mod actual_views;
mod canonical_views;
mod declaration_queries;
mod kotlin_internal_annotations;
mod source_nullability;

mod declaration_provider;
mod kotlin_api_availability;
mod kotlin_builtins;
mod compilation_visibility_work;
mod module_import_invalidation;
mod kotlin_override_signature_visibility;
mod kotlin_metadata_alias_lowering;
mod jvm_companion_projection_work;
mod kotlin_declaration_body_ranges;
mod java_type_annotation_paths;
mod item_tree_adoption;
mod java_implicit_permits;
mod workspace_store_identity;
mod item_tree_index_lifecycle;
mod extension_model_name_scope;
mod extension_declaration_views;
mod serialization_synthesis;
mod java_extension_host_contract;
mod java_expect_class_detection;
mod kotlin_builtin_view_canonicalization;
mod kotlin_builtin_standins;
mod kotlin_supertype_projection;
mod kotlin_api_import_work;
mod bytecode_bound_variables;
mod kotlin_bytecode_view_members;
mod source_bound_variable_work;
mod source_nullability_candidates;
