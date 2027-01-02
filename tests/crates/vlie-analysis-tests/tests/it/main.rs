// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Java and Kotlin semantic and HIR analysis, module,
//! diagnostic, and analysis-driver contract tests.

use vlie_test_support as _;

mod analysis_driver;
mod analysis_hir_registry;
mod analysis_semantic_registry;
mod analysis_shared_workers;
mod annotation_processor_contract;
mod compilation_diagnostics;
mod compilation_finding_merge;
mod compiled_class_diagnostics;
mod completed_class_file_accumulator;
mod configuration_diagnostics;
mod constant_pool_string_limits;
mod diagnostic_availability_contract;
mod diagnostic_composition;
mod documentation_references;
mod driver_cost_priority;
mod driver_execution;
mod driver_jobs_resolution;
mod driver_longest_execution;
mod driver_longest_plan;
mod driver_pool_contract;
mod driver_test_support;
mod driver_unit_failures;
mod extensions;
mod external_diagnostics;
mod hash_fold_ranges;
mod hir_context_api;
mod java_bound_graph;
mod java_hir_registry;
mod java_nullability;
mod java_redeclaration;
mod javadoc_targets;
mod jdk_method_identity;
mod jobs_invariance;
mod kotlin_bound_graph;
mod kotlin_constructor_delegation_graph;
mod kotlin_import_member_boundaries;
mod kotlin_inherited_member_work;
mod kotlin_opt_in;
mod kotlin_outer_receiver_diagnostics;
mod kotlin_package_collisions;
mod kotlin_receiver_diagnostics;
mod kotlin_semantic_registry;
mod kotlin_super_call_work;
mod kotlin_typealias_recovery;
mod member_signatures;
mod module_descriptors;
mod module_dotted_names;
mod module_exported_type_syntax;
mod module_graph_build;
mod module_graph_incremental;
mod module_graph_readability;
mod module_path_requires_closure;
mod module_path_resolution;
mod module_placement;
mod module_projected_requires;
mod module_source_paths;
mod multifile_const_val;
mod old_kotlin_libraries;
mod optin_marker_resolution;
mod outer_receiver_work;
mod serial_superclass_chain;
mod source_class_notes;
mod source_path_diagnostics;
mod switch_selector_recovery;
