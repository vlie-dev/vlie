// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics driver integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod analysis_driver;
mod analysis_hir_registry;
mod analysis_semantic_registry;
mod analysis_shared_workers;
mod compilation_diagnostics;
mod compiled_class_diagnostics;
mod configuration_diagnostics;
mod diagnostic_composition;
mod extensions;
mod external_diagnostics;
mod java_hir_registry;
mod java_nullability;
mod java_redeclaration;
mod jobs_invariance;
mod kotlin_opt_in;
mod kotlin_outer_receiver_diagnostics;
mod kotlin_receiver_diagnostics;
mod kotlin_semantic_registry;
mod kotlin_typealias_recovery;
mod member_signatures;
mod module_descriptors;
mod module_graph_build;
mod module_graph_incremental;
mod module_graph_readability;
mod module_placement;
mod multifile_const_val;
mod old_kotlin_libraries;
mod source_class_notes;
mod source_path_diagnostics;
