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
mod compilation_diagnostics;
mod compiled_class_diagnostics;
mod configuration_diagnostics;
mod diagnostic_composition;
mod documentation_references;
mod extensions;
mod external_diagnostics;
mod java_hir_registry;
mod java_nullability;
mod java_redeclaration;
mod javadoc_targets;
mod jobs_invariance;
mod kotlin_opt_in;
mod kotlin_outer_receiver_diagnostics;
mod kotlin_receiver_diagnostics;
mod kotlin_semantic_registry;
mod kotlin_stdlib;
mod kotlin_typealias_recovery;
mod member_signatures;
mod module_descriptors;
mod module_graph_build;
mod module_graph_incremental;
mod module_graph_readability;
mod module_placement;
mod multifile_const_val;
mod navigation_body_classes;
mod navigation_declarations;
mod navigation_lookup;
mod navigation_qualified;
mod old_kotlin_libraries;
mod reference_index;
mod reference_index_incremental;
mod reference_types;
mod source_annotation_suppressions;
mod source_class_notes;
mod source_comment_suppressions;
mod source_path_diagnostics;
mod symbol_spelling;
mod xml_suppression;
