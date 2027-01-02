// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS source diagnostics over the shared module graph.

mod descriptor_diagnostics;
mod diagnostics;
/// Exports leaks queries.
pub mod exports_leaks;
mod member_access;
/// Placement checks queries.
pub mod placement_checks;
mod services;
/// Sites queries.
pub mod sites;
mod visibility;
mod warnings;

pub use diagnostics::{module_diagnostics, set_memo_capacity};
// Keep the graph's public API available to existing analysis clients.
use syntax::nameref_ident;
pub use vlie_jpms::{
    ClassModuleAccess, Deprecation, Descriptor, JdkModule, ModuleGraph, ModuleNode, ModulePath,
    OptionModules, PackageDir, ProvidesDir, RequiresDir, archive_module_named, class_module_access,
    classpath_module_names, descriptor_modules, directive_operand_segments, file_module,
    file_package, graph_with_jdk, module_exists, module_graph, module_holds_class, module_path,
    module_resolved, option_modules, package_visible_to, projection,
};
use vlie_jpms::{availability, build, membership, ownership, placement, syntax, visible_packages};
use warnings::{visible_outside_package, warning_runs};
