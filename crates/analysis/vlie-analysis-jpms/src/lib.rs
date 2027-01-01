// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS module graph, compilation/configuration diagnostics, completed
//! class-file diagnostics, annotation processing, documentation links,
//! per-file reference indexing, and shared semantic check context for Vlie.

#[cfg(test)]
use vlie_test_support as _;

pub mod class_files;
pub mod compilation;
pub mod configuration;
pub mod documentation;
pub mod external;
pub mod module_graph;
pub mod processing;
pub mod references;
pub mod semantic;

pub use class_files::{
    CompletedClassFiles, UnitReport, class_file_diagnostics, class_files_completed,
};
pub use compilation::{
    CompilationDiagnostic, add_finding, compilation_diagnostics, options_module, werror_diagnostic,
};
pub use configuration::configuration_diagnostics;
pub use module_graph::{ModuleGraph, module_diagnostics};
pub use references::use_site;
pub use semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use vlie_analysis_nav::{
    argument_labels, counters, file_availability, is_test_source, navigation, reference_types,
    spelling, symbol,
};
use vlie_salsa::Db;

/// Size this crate's LRU memo capacities to `cap`.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    references::set_memo_capacity(db, cap);
    documentation::java::set_memo_capacity(db, cap);
    class_files::set_memo_capacity(db, cap);
    module_graph::set_memo_capacity(db, cap);
}
