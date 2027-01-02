// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import map, declaration hierarchy, receiver, visibility, and inherited member contract tests.

use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_test_support as _;

mod access_between_files;
mod body_hierarchy;
mod callable_availability;
mod candidate_filters;
mod classpath_supertypes;
mod common;
mod declaration_erasure_and_scope;
mod hierarchy;
mod hierarchy_mapped_classes;
mod hierarchy_nested_types;
mod hierarchy_reuse;
mod hierarchy_scopes;
mod hierarchy_source_supertypes;
mod hypothetical_imports;
mod implicit_supertypes;
mod import_agreement;
mod import_diagnostics;
mod import_java_named;
mod import_java_star;
mod import_java_static;
mod import_kotlin;
mod import_kotlin_types;
mod import_map_api;
mod import_on_demand;
mod import_reuse;
mod import_support;
mod import_type_lookup;
mod java_import_classification;
mod kotlin_import_recovery;
mod kotlin_scopes;
mod member_closure_erasure;
mod member_support;
mod members_java_closure;
mod members_kotlin_closure;
mod members_reuse;
mod members_shapes;
mod patched_classes;
mod permitted_subtypes;
mod receiver_class_scope;
mod receiver_dsl_markers;
mod receiver_resolution;
mod receiver_static;
mod receiver_type_variables;
mod resolution_conventions;
mod resolution_types;
mod sealed_types;
mod supertypes;
