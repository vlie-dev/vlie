// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Java and Kotlin semantic and HIR analysis, module,
//! diagnostic, and analysis-driver contract tests.

use vlie_test_support as _;

mod analysis_driver;
mod analysis_hir_registry;
mod analysis_semantic_registry;
mod analysis_shared_workers;
mod analysis_views;
mod callable_receiver_key_budget;
mod check_registries;
mod composition_filters;
mod composition_support;
mod constant_pool_string_limits;
mod declaration_rendering;
mod diagnostic_availability_contract;
mod diagnostic_composition;
mod driver_batch_rules;
mod driver_cost_priority;
mod driver_cost_rules;
mod driver_execution;
mod driver_jobs_resolution;
mod driver_longest_execution;
mod driver_longest_plan;
mod driver_pool_contract;
mod driver_schedule_rules;
mod driver_shared_pool;
mod driver_unit_failures;
mod driver_unit_rules;
mod file_query_memos;
mod hash_fold_ranges;
mod java_anonymous_context;
mod java_bound_graph;
mod java_hir_registry;
mod java_nullability;
mod java_redeclaration;
mod javac_report_rules;
mod jdk_method_identity;
mod jobs_invariance;
mod kotlin_local_classes;
mod kotlin_semantic_registry;
mod kotlin_stdlib;
mod kotlin_typealias_recovery;
mod member_signatures;
mod multifile_const_val;
mod named_argument_lookup_work;
mod navigation_body_classes;
mod navigation_declarations;
mod navigation_lookup;
mod navigation_qualified;
mod old_kotlin_libraries;
mod reference_index;
mod reference_index_incremental;
mod reference_ordering;
mod reference_types;
mod serial_superclass_chain;
mod source_annotation_suppressions;
mod source_comment_suppressions;
mod source_path_diagnostics;
mod source_path_miss_rules;
mod switch_selector_recovery;
mod symbol_spelling;
mod xml_suppression;
