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

mod archive_fixture;
mod diet_parity;
mod item_tree_api;
mod item_tree_model_api;
mod java_collector_api;
mod jvm_projection;
mod kotlin_collector_api;
mod kotlin_contracts;
mod kotlin_expanded_type;
mod kotlin_type_aliases;
mod kotlin_type_projection;
mod mapped_types;

mod declaration_types_api;
mod declaration_visibility;

mod type_index_api;
mod visibility_api;
mod workspace_type_index;

mod actual_views;
mod canonical_views;
mod declaration_queries;
mod declaration_query_api;
mod kotlin_internal_annotations;
mod source_nullability;

mod bytecode_bound_variables;
mod compilation_visibility_work;
mod declaration_provider;
mod declaration_provider_api;
mod extension_declaration_views;
mod extension_model_name_scope;
mod item_tree_adoption;
mod item_tree_index_lifecycle;
mod java_expect_class_detection;
mod java_extension_host_contract;
mod java_implicit_permits;
mod java_type_annotation_paths;
mod jvm_companion_projection_work;
mod kotlin_api_availability;
mod kotlin_api_import_work;
mod kotlin_builtin_standins;
mod kotlin_builtin_view_canonicalization;
mod kotlin_builtins;
mod kotlin_bytecode_view_members;
mod kotlin_declaration_body_ranges;
mod kotlin_metadata_alias_lowering;
mod kotlin_override_signature_visibility;
mod kotlin_supertype_projection;
mod module_import_invalidation;
mod query_reruns;
mod serialization_synthesis;
mod source_bound_variable_work;
mod source_nullability_candidates;
mod workspace_store_identity;
