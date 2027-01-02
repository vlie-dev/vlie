// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modules of a compilation's module path and the modules javac resolves
//! for its unnamed module (ADR-0535) or the named modules it compiles.
//!
//! `module_path_modules` reads the module-path archives once per distinct
//! module path, so every file of a compilation shares one map, and
//! [`crate::module_path::unnamed_module_resolved`] computes
//! the unnamed module's root set and its closure over `requires` from the
//! JDK's, the module path's and the workspace's descriptors.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::Db;

use super::visible_packages::VisibleExports;
use super::{JdkModule, ModuleGraph, ModuleNode, PackageDir, RequiresDir};

/// A module of the module path a file's javac options name (ADR-0535): an
/// archive holding a `module-info.class`, or an automatic module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathModule {
    /// The module name declared or inferred from the archive.
    pub name: SmolStr,
    /// Where the module path names it: the index of its entry, then, for a
    /// directory entry's child, the child's path. Of two modules of one
    /// name, javac's module finder takes the one first in this order.
    position: (usize, PathBuf),
    /// The modules its descriptor requires (with `transitive` preserved);
    /// none for an automatic module.
    pub(crate) requires: Vec<RequiresDir>,
    /// Its descriptor's exports; `None` for an automatic module, which
    /// exports every package.
    pub exports: Option<Vec<PackageDir>>,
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
pub struct ModulePath {
    by_archive: BTreeMap<u32, PathModule>,
    /// The archive indexes of `by_archive` in module-path order.
    order: Vec<u32>,
}

impl ModulePath {
    /// The module the classpath archive at `index` is, when the module path
    /// names it.
    pub fn of_archive(&self, index: u32) -> Option<&PathModule> {
        self.by_archive.get(&index)
    }

    /// The modules in the order the module path names them, which decides
    /// the module of a name two of them share.
    pub fn in_order(&self) -> impl Iterator<Item = &PathModule> {
        self.order
            .iter()
            .filter_map(|index| self.by_archive.get(index))
    }

    /// The first module of each name, in module-path order.
    pub fn selected(&self) -> impl Iterator<Item = &PathModule> {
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
pub fn path_modules(db: &dyn Db, module_path: &[PathBuf]) -> Arc<ModulePath> {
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
pub fn unnamed_module_resolved(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
    target: vlie_core::JavaVersion,
) -> FxHashSet<SmolStr> {
    let observable = limited_modules(graph, options, path);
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
    resolve_roots(graph, options, path, roots, observable)
}

/// The modules `--limit-modules` leaves the compilation beside those it
/// compiles: the closure of the modules it names over `requires`. `None`
/// when the option isn't given, which limits nothing.
fn limited_modules(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
) -> Option<FxHashSet<SmolStr>> {
    let limit = options.limit_modules.as_ref()?;
    Some(requires_closure(graph, path, limit.clone(), None))
}

/// Which modules `--limit-modules` hides from the compilation of one named
/// module, whose `requires` may name only a module javac resolves.
///
/// The option hides a module from `requires` alone: javac still finds it for
/// an `import module`, which it reports as not read, and for the target of a
/// qualified `exports` or `opens`, which it accepts.
pub struct ModuleLimit<'a> {
    graph: &'a ModuleGraph,
    reader: &'a str,
    /// The modules in the limit's closure and those `--add-modules` names.
    /// `None` without the option, and where a module in that closure has no
    /// descriptor to follow, a missing fact (REQ-9784).
    observable: Option<FxHashSet<SmolStr>>,
}

impl<'a> ModuleLimit<'a> {
    pub fn new(
        graph: &'a ModuleGraph,
        options: &vlie_salsa::JavacOptions,
        path: &ModulePath,
        reader: &'a str,
    ) -> Self {
        let observable = limited_modules(graph, options, path)
            .filter(|limited| {
                !graph.jdk_modules.is_empty()
                    && limited
                        .iter()
                        .all(|name| graph.contains(name) || path.named(name).is_some())
            })
            .map(|mut limited| {
                limited.extend(options.add_modules.iter().cloned());
                limited
            });
        Self {
            graph,
            reader,
            observable,
        }
    }

    /// Whether the option hides module `name`. It never hides a module the
    /// reader's own compilation compiles.
    pub fn hides(&self, name: &str) -> bool {
        self.observable
            .as_ref()
            .is_some_and(|observable| !observable.contains(name))
            && !self.compiles(name)
    }

    /// Whether the reader's compilation compiles module `name`.
    pub fn compiles(&self, name: &str) -> bool {
        self.graph
            .by_name(name)
            .is_some_and(|module| compiled_with(self.graph, self.reader, module))
    }
}

/// Whether one compilation compiles the workspace module `module` and the
/// module named `reader`, as far as the recorded compilations tell them
/// apart.
pub(crate) fn compiled_with(graph: &ModuleGraph, reader: &str, module: &ModuleNode) -> bool {
    let Some(reader) = graph.by_name(reader) else {
        return true;
    };
    reader.descriptors.iter().any(|own| {
        module.descriptors.iter().any(|other| {
            own.compilation.is_none()
                || other.compilation.is_none()
                || own.compilation == other.compilation
        })
    })
}

/// The modules javac resolves for a compilation of the named modules
/// `compiled`, whose descriptors require `requires`: the closure of both and
/// of the modules `--add-modules` names. `--limit-modules` bounds it and
/// never hides a compiled module.
pub(super) fn named_modules_resolved(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
    compiled: impl IntoIterator<Item = SmolStr>,
    requires: impl IntoIterator<Item = SmolStr>,
) -> FxHashSet<SmolStr> {
    let mut roots: Vec<SmolStr> = compiled.into_iter().collect();
    let observable = limited_modules(graph, options, path).map(|mut limited| {
        limited.extend(roots.iter().cloned());
        limited
    });
    roots.extend(requires);
    resolve_roots(graph, options, path, roots, observable)
}

/// The closure of `stack` over `requires` within the `observable` modules,
/// as `Modules.computeTransitiveClosure` walks it: every closure holds
/// `java.base`, and a module that isn't observable ends its branch.
/// Resolution follows all requires edges, including plain requires of
/// dependencies. Readability follows only transitive edges past the first.
fn requires_closure(
    graph: &ModuleGraph,
    path: &ModulePath,
    mut stack: Vec<SmolStr>,
    observable: Option<&FxHashSet<SmolStr>>,
) -> FxHashSet<SmolStr> {
    let mut seen = FxHashSet::from_iter([SmolStr::new_static("java.base")]);
    while let Some(name) = stack.pop() {
        if observable.is_some_and(|o| !o.contains(&name)) || !seen.insert(name.clone()) {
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
///
/// `observable` bounds them when `--limit-modules` is given: a module
/// `--add-modules` names joins it without what that module requires, and
/// `ALL-MODULE-PATH` and `ALL-SYSTEM` add observable modules alone.
fn resolve_roots(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
    mut roots: Vec<SmolStr>,
    mut observable: Option<FxHashSet<SmolStr>>,
) -> FxHashSet<SmolStr> {
    for added in &options.add_modules {
        match added.as_str() {
            "ALL-MODULE-PATH" => roots.extend(path.selected().map(|m| m.name.clone())),
            "ALL-SYSTEM" => roots.extend(graph.jdk_modules.iter().map(|m| m.name.clone())),
            name => {
                roots.push(SmolStr::new(name));
                if let Some(observable) = &mut observable {
                    observable.insert(SmolStr::new(name));
                }
            }
        }
    }
    let mut resolved = requires_closure(graph, path, roots, observable.as_ref());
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
    /// The modules javac finds: the system modules, the module path's, and
    /// the modules the compilation itself compiles. It finds a workspace
    /// module another compilation compiles only on this compilation's module
    /// path, which holds its output.
    pub(crate) found: FxHashSet<SmolStr>,
    /// The workspace's modules, for a compilation of a named module, whose
    /// module path may lack the output of one that isn't built yet.
    pub(crate) buildable: FxHashSet<SmolStr>,
    /// The modules javac resolves, its `allModules`. `None` where a compiled
    /// module, or a module it requires, has no descriptor to follow.
    pub(crate) resolved: Option<FxHashSet<SmolStr>>,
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
    /// Whether javac can find a module by this name, which
    /// `--limit-modules` and `--add-modules` need. Without the JDK's modules,
    /// any name may be one of them (REQ-9784).
    pub fn finds(&self, name: &str) -> bool {
        self.system.is_empty() || self.found.contains(name)
    }

    /// Whether the workspace declares a module by this name and the
    /// compilation compiles named modules, so that its module path may lack
    /// the module only because no build has written it yet (REQ-9784).
    pub fn may_build(&self, name: &str) -> bool {
        self.buildable.contains(name)
    }

    /// Whether javac resolves a module by this name for the compilation,
    /// which `--add-exports` and `--add-reads` need: a module it finds and
    /// nothing requires or adds is no module to them. Where what it resolves
    /// isn't known, each module it finds counts.
    pub fn resolves(&self, name: &str) -> bool {
        self.system.is_empty() || self.resolved.as_ref().unwrap_or(&self.found).contains(name)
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

/// The modules a compilation with `options` finds and resolves, as
/// `Modules.setupAllModules` does, and the packages its unnamed module reads
/// twice, as `Modules.initVisiblePackages` finds them. `compiled` names the
/// modules the compilation compiles, those the workspace knows of a
/// compilation of named modules and `None` for the unnamed one; `platform`
/// and `release` select the compilation's JDK descriptors and `target`, the
/// release it compiles for, its unnamed module's default roots.
pub fn option_modules(
    db: &dyn Db,
    options: &vlie_salsa::JavacOptions,
    compiled: Option<&FxHashSet<SmolStr>>,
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
    let mut found = system.clone();
    found.extend(path.in_order().map(|m| m.name.clone()));
    found.extend(compiled.into_iter().flatten().cloned());
    let (buildable, resolved) = match compiled {
        Some(compiled) => (
            graph.modules.iter().map(|m| m.name.clone()).collect(),
            option_modules_resolved(&graph, options, &path, compiled, &found),
        ),
        None => (
            FxHashSet::default(),
            Some(unnamed_module_resolved(&graph, options, &path, target)),
        ),
    };
    let visible = VisibleExports::unnamed(&graph, &path, options, target, release);
    let unnamed_clashes = visible.clashes();
    let automatic_clashes = visible.automatic_clashes();
    OptionModules {
        found,
        buildable,
        resolved,
        system,
        unnamed_clashes,
        automatic_clashes,
    }
}

/// The modules javac resolves for a compilation of the named modules
/// `compiled`, of the modules it has `found`. `None` where the workspace
/// holds no descriptor of a compiled module, or of a module one requires.
fn option_modules_resolved(
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
    compiled: &FxHashSet<SmolStr>,
    found: &FxHashSet<SmolStr>,
) -> Option<FxHashSet<SmolStr>> {
    let mut requires = FxHashSet::default();
    for name in compiled {
        // A test descriptor's own `requires` are none of its module's node.
        let descriptors = &graph.by_name(name)?.descriptors;
        requires.extend(
            descriptors
                .iter()
                .flat_map(|d| &d.requires)
                .map(|r| r.name.clone()),
        );
    }
    let read = |name: &SmolStr| found.contains(name) || graph.by_name(name).is_some();
    if compiled.is_empty() || !requires.iter().all(read) {
        return None;
    }
    let compiled = compiled.iter().cloned();
    let mut resolved = named_modules_resolved(graph, options, path, compiled, requires);
    // What an unbuilt workspace module requires is resolved with it, and it
    // isn't found.
    resolved.retain(|name| found.contains(name) || graph.by_name(name).is_none());
    Some(resolved)
}
