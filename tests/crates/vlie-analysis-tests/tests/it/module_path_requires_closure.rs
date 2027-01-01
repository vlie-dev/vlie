// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_modules::module_graph::{
    ModuleGraph, ModuleNode, ModulePath, RequiresDir, module_path::unnamed_module_resolved,
};

/// A `requires` closure the workspace's descriptors state is followed
/// from an `--add-modules` root, so a workspace module that a root
/// requires is resolved for the unnamed module, and one nothing requires
/// isn't.
#[test]
fn the_unnamed_modules_closure_follows_workspace_descriptors() {
    let node = |name: &str, requires: &[&str]| ModuleNode {
        name: SmolStr::new(name),
        file: vlie_salsa::FileId::new(0),
        requires: requires
            .iter()
            .map(|r| RequiresDir {
                name: SmolStr::new(r),
                transitive: false,
            })
            .collect(),
        exports: Vec::new(),
        provides: Vec::new(),
        descriptors: Vec::new(),
        packages: Vec::new(),
        deprecation: None,
    };
    let graph = ModuleGraph {
        modules: Arc::from([node("app", &["lib"]), node("lib", &[]), node("other", &[])]),
        has_named_module: true,
        jdk_modules: Arc::default(),
    };
    let options = vlie_salsa::JavacOptions {
        add_modules: vec![SmolStr::new("app")],
        ..Default::default()
    };
    let resolved = unnamed_module_resolved(
        &graph,
        &options,
        &ModulePath::default(),
        vlie_core::JavaVersion::LATEST,
    );
    assert!(resolved.contains("app") && resolved.contains("lib"));
    assert!(!resolved.contains("other"), "resolved: {resolved:?}");
}
