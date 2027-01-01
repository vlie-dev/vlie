// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modules of a compilation's module path and the modules javac resolves
//! for its unnamed module (ADR-0535).
//!
//! [`module_path_modules`] reads the module-path archives once per distinct
//! module path, so every file of a compilation shares one map, and
//! [`unnamed_module_resolved`] computes the unnamed module's root set and
//! its closure over `requires` from the JDK's, the module path's and the
//! workspace's descriptors.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::Db;

use super::visible_packages::VisibleExports;
use super::{JdkModule, ModuleGraph, PackageDir, RequiresDir};

/// A module of the module path a file's javac options name (ADR-0535): an
/// archive holding a `module-info.class`, or an automatic module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathModule {
    pub(crate) name: SmolStr,
    /// Where the module path names it: the index of its entry, then, for a
    /// directory entry's child, the child's path. Of two modules of one
    /// name, javac's module finder takes the one first in this order.
    position: (usize, PathBuf),
    /// The modules its descriptor requires (with `transitive` preserved);
    /// none for an automatic module.
    pub(crate) requires: Vec<RequiresDir>,
    /// Its descriptor's exports; `None` for an automatic module, which
    /// exports every package.
    pub(crate) exports: Option<Vec<PackageDir>>,
    /// Every package the archive holds, dot-separated.
    pub(crate) packages: Vec<SmolStr>,
}

impl PathModule {
    /// Whether it is an automatic module, which exports every package.
    pub(crate) fn is_automatic(&self) -> bool {
        self.exports.is_none()
    }
}

/// The modules of one module path, by the classpath index of the archive
/// each one is, and in the order the module path names them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModulePath {
    by_archive: BTreeMap<u32, PathModule>,
    /// The archive indexes of `by_archive` in module-path order.
    order: Vec<u32>,
}

impl ModulePath {
    /// The module the classpath archive at `index` is, when the module path
    /// names it.
    pub(crate) fn of_archive(&self, index: u32) -> Option<&PathModule> {
        self.by_archive.get(&index)
    }

    /// The modules in the order the module path names them, which decides
    /// the module of a name two of them share.
    pub(crate) fn in_order(&self) -> impl Iterator<Item = &PathModule> {
        self.order
            .iter()
            .filter_map(|index| self.by_archive.get(index))
    }

    /// The first module of each name, in module-path order.
    pub(super) fn selected(&self) -> impl Iterator<Item = &PathModule> {
        let mut seen = FxHashSet::default();
        self.in_order()
            .filter(move |module| seen.insert(module.name.as_str()))
    }

    /// The module named `name` javac's module finder takes: the first of
    /// that name on the module path.
    pub(crate) fn named(&self, name: &str) -> Option<&PathModule> {
        self.in_order().find(|m| m.name == name)
    }

    /// Whether the module path holds no module.
    pub(crate) fn is_empty(&self) -> bool {
        self.by_archive.is_empty()
    }
}

/// A module path, interned so the modules of each distinct one are read
/// once.
#[salsa::interned]
struct ModulePathKey {
    #[returns(ref)]
    entries: Arc<[PathBuf]>,
}

/// The modules of `module_path`, shared by every file whose compilation
/// names it.
pub(crate) fn path_modules(db: &dyn Db, module_path: &[PathBuf]) -> Arc<ModulePath> {
    if module_path.is_empty() {
        return Arc::default();
    }
    module_path_modules(db, ModulePathKey::new(db, Arc::from(module_path)))
}

/// The module-path module of each classpath archive the module path names,
/// by the archive's index on the classpath. An entry names an archive itself,
/// or a directory whose children are modules.
#[salsa::tracked(returns(clone))]
fn module_path_modules<'db>(db: &'db dyn Db, key: ModulePathKey<'db>) -> Arc<ModulePath> {
    let Some(classpath) = db.classpath() else {
        return Arc::default();
    };
    let module_path = key.entries(db);
    let position_on_module_path = |path: &Path| {
        module_path
            .iter()
            .position(|entry| path == entry || path.parent() == Some(entry.as_path()))
            .map(|entry| (entry, path.to_path_buf()))
    };
    let mut by_archive = BTreeMap::new();
    for (index, entry) in classpath.jars(db).iter().enumerate() {
        let Some(position) = position_on_module_path(&entry.path) else {
            continue;
        };
        let Some(module) = vlie_library_index::jar_module(db, entry.jar_id(db)) else {
            continue;
        };
        let (requires, exports, mut packages) = match &module.descriptor {
            Some(descriptor) => (
                descriptor
                    .requires
                    .iter()
                    .map(|r| RequiresDir {
                        name: r.name.clone(),
                        transitive: r.transitive,
                    })
                    .collect(),
                Some(
                    descriptor
                        .exports
                        .iter()
                        .map(|e| PackageDir {
                            package: e.package.clone(),
                            targets: e.targets.clone(),
                        })
                        .collect::<Vec<_>>(),
                ),
                descriptor.packages.clone(),
            ),
            None => (Vec::new(), None, Vec::new()),
        };
        if packages.is_empty() {
            let class_index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
            let mut pkgs: FxHashSet<SmolStr> = class_index
                .iter()
                .filter_map(|(fqn, _)| fqn.rsplit_once('.').map(|(pkg, _)| SmolStr::new(pkg)))
                .collect();
            pkgs.extend(exports.iter().flatten().map(|e| e.package.clone()));
            packages = pkgs.into_iter().collect();
            packages.sort();
        }
        by_archive.insert(
            index as u32,
            PathModule {
                name: module.name.clone(),
                position,
                requires,
                exports,
                packages,
            },
        );
    }
    let mut order: Vec<u32> = by_archive.keys().copied().collect();
    order.sort_by(|a, b| by_archive[a].position.cmp(&by_archive[b].position));
    Arc::new(ModulePath { by_archive, order })
}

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
pub(crate) fn unnamed_module_resolved(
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
/// unnamed module reads twice, as `Modules.initVisiblePackages` finds them. `compiled` names the modules the compilation compiles, while
/// `platform` and `release` select the compilation's JDK descriptors and
/// `target`, the release it compiles for, its unnamed module's default
/// roots.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A `requires` closure the workspace's descriptors state is followed
    /// from an `--add-modules` root, so a workspace module that a root
    /// requires is resolved for the unnamed module, and one nothing requires
    /// isn't.
    #[test]
    fn the_unnamed_modules_closure_follows_workspace_descriptors() {
        let node = |name: &str, requires: &[&str]| super::super::ModuleNode {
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
}
