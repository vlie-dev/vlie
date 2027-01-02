// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modules of a compilation's module path and the modules javac resolves
//! for its unnamed module (ADR-0535).
//!
//! `module_path_modules` reads the module-path archives once per distinct
//! module path, so every file of a compilation shares one map, and
//! [`crate::module_graph::module_path::unnamed_module_resolved`] computes
//! the unnamed module's root set and its closure over `requires` from the
//! JDK's, the module path's and the workspace's descriptors.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::Db;

use super::visible_packages::VisibleExports;
use super::{JdkModule, ModuleGraph};

pub use vlie_declaration_visibility::module_path::{ModulePath, path_modules};

/// The modules javac resolves for code in the unnamed module of a
/// compilation that targets `target`, as `Modules.setupAllModules` computes
/// them (ADR-0535): the JDK's default root modules, each module
/// `--add-modules` names, `ALL-MODULE-PATH` and `ALL-SYSTEM` expanded; then
/// the closure of those roots over `requires`, every automatic module
/// joining once one is resolved. A module's `requires` are its JDK
/// descriptor's, else its workspace descriptor's, else its module-path
/// descriptor's.
///
/// The default roots are the system modules within the closure of
/// `--limit-modules`, when given, whose `ModuleResolution` doesn't keep them
/// out, as an incubator's does. From Java 11 on, each of them that exports a
/// package to all modules is a root (`Target.allApiModulesAreRoots`). Below
/// it, an observable `java.se` is a root together with each module outside
/// `java.*` that exports a package to all modules, so a `java.*` module
/// `java.se` doesn't require, such as `java.xml.bind` at release 10, isn't
/// read (`PackageNotReadFromUnnamed_release_10`); without `java.se` every
/// observable system module is a root.
pub fn unnamed_module_resolved(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
    target: vlie_core::JavaVersion,
) -> FxHashSet<SmolStr> {
    let observable = options
        .limit_modules
        .as_ref()
        .map(|limit| requires_closure(graph, path, limit.clone()));
    let observable_ok = |name: &str| observable.as_ref().is_none_or(|o| o.contains(name));
    let exports_api = |m: &JdkModule| m.exports.iter().any(|e| e.targets.is_empty());
    let java_se_root = target < vlie_core::JavaVersion(11)
        && graph.jdk_module("java.se").is_some()
        && observable_ok("java.se");
    let default_root = |m: &JdkModule| {
        if target >= vlie_core::JavaVersion(11) {
            exports_api(m)
        } else if java_se_root {
            m.name == "java.se" || (!m.name.starts_with("java.") && exports_api(m))
        } else {
            true
        }
    };
    let roots = graph
        .jdk_modules
        .iter()
        .filter(|m| !m.not_resolved_by_default)
        .filter(|m| observable_ok(&m.name))
        .filter(|m| default_root(m))
        .map(|m| m.name.clone())
        .collect();
    resolve_roots(graph, options, path, roots)
}

/// Resolution follows all requires edges, including plain requires of
/// dependencies. Readability follows only transitive edges past the first.
fn requires_closure(
    graph: &ModuleGraph,
    path: &ModulePath,
    mut stack: Vec<SmolStr>,
) -> FxHashSet<SmolStr> {
    let mut seen = FxHashSet::default();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let requires = graph
            .requires_of(&name)
            .or_else(|| path.named(&name).map(|m| m.requires.as_slice()));
        if let Some(requires) = requires {
            stack.extend(requires.iter().map(|r| r.name.clone()));
        }
    }
    seen
}

/// Expand javac's explicit roots and resolve their dependencies alongside
/// the compilation's roots. An add-reads target is never itself a root.
pub(super) fn resolve_roots(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
    mut roots: Vec<SmolStr>,
) -> FxHashSet<SmolStr> {
    for added in &options.add_modules {
        match added.as_str() {
            "ALL-MODULE-PATH" => roots.extend(path.selected().map(|m| m.name.clone())),
            "ALL-SYSTEM" => roots.extend(graph.jdk_modules.iter().map(|m| m.name.clone())),
            name => roots.push(SmolStr::new(name)),
        }
    }
    let mut resolved = requires_closure(graph, path, roots);
    let automatic: Vec<&SmolStr> = path
        .selected()
        .filter(|m| m.is_automatic() && graph.requires_of(&m.name).is_none())
        .map(|m| &m.name)
        .collect();
    if automatic.iter().any(|name| resolved.contains(*name)) {
        resolved.extend(automatic.into_iter().cloned());
    }
    resolved
}

/// What javac's `Modules` knows of one compilation's modules when it reads
/// the module options (ADR-0590).
pub struct OptionModules {
    /// The modules the compilation observes, javac's `allModules`: the
    /// system modules, the module path's, and the modules the compilation
    /// itself compiles. A workspace module another compilation compiles is
    /// observed only through this compilation's module path, as javac finds
    /// its output there (`Modules.setupAllModules`).
    pub(crate) known: FxHashSet<SmolStr>,
    /// The system modules, which `--release` keeps closed to `--add-exports`
    /// and `--add-reads`.
    pub(crate) system: FxHashSet<SmolStr>,
    /// Each package the unnamed module reads from two exporters, with the
    /// two modules, by package.
    pub(crate) unnamed_clashes: Vec<(SmolStr, SmolStr, SmolStr)>,
    /// Each conflict in a resolved automatic module's readable packages,
    /// with the package, two exporters and automatic module reader.
    pub(crate) automatic_clashes: Vec<(SmolStr, SmolStr, SmolStr, SmolStr)>,
}

impl OptionModules {
    /// Whether the system module catalog is available for this compilation.
    pub fn knows_system_modules(&self) -> bool {
        !self.system.is_empty()
    }

    /// Whether the compilation observes a module by this name.
    pub fn observes(&self, name: &str) -> bool {
        self.known.contains(name)
    }

    /// Whether this name belongs to a system module.
    pub fn is_system_module(&self, name: &str) -> bool {
        self.system.contains(name)
    }

    /// Conflicts in packages read by the unnamed module.
    pub fn unnamed_clashes(&self) -> &[(SmolStr, SmolStr, SmolStr)] {
        &self.unnamed_clashes
    }

    /// Conflicts in packages read by resolved automatic modules.
    pub fn automatic_clashes(&self) -> &[(SmolStr, SmolStr, SmolStr, SmolStr)] {
        &self.automatic_clashes
    }
}

/// The modules a compilation with `options` observes and the packages its
/// unnamed module reads twice, as `Modules.initVisiblePackages` finds them.
/// `compiled` names the modules the compilation compiles, while `platform`
/// and `release` select the compilation's JDK descriptors and `target`, the
/// release it compiles for, its unnamed module's default roots.
pub fn option_modules(
    db: &dyn Db,
    options: &vlie_salsa::JavacOptions,
    compiled: &FxHashSet<SmolStr>,
    platform: Option<&vlie_salsa::PlatformArchive>,
    release: Option<u16>,
    target: vlie_core::JavaVersion,
) -> OptionModules {
    let archive = match platform {
        Some(p) => vlie_library_index::jdk_module_archive_for_platform(db, p, release),
        None => vlie_library_index::jdk_module_archive_for_release(db, release),
    };
    let graph = super::build::descriptor_graph_with_jdk(db, archive);
    let path = path_modules(db, &options.module_path);
    let system: FxHashSet<SmolStr> = graph.jdk_modules.iter().map(|m| m.name.clone()).collect();
    let mut known = system.clone();
    known.extend(path.in_order().map(|m| m.name.clone()));
    known.extend(compiled.iter().cloned());
    let visible = VisibleExports::unnamed(&graph, &path, options, target, release);
    let unnamed_clashes = visible.clashes();
    let automatic_clashes = visible.automatic_clashes();
    OptionModules {
        known,
        system,
        unnamed_clashes,
        automatic_clashes,
    }
}
