// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS module graph and cross-module diagnostics (theme `EJ25`).
//!
//! `module_graph` is a workspace-wide salsa query that reads every compilation
//! unit's `module-info` (and each source file's package) into an owned graph,
//! which `build` assembles.
//! `module_diagnostics` re-walks a single file's CST and consults the graph,
//! as `projection` narrows it to what the file's checks read, to emit the
//! cross-module diagnostics. See `project/specs/SPC-0630-jpms-module-graph.md`.

use std::cmp::Reverse;
use std::ops::ControlFlow;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, SourceFile};

mod availability;
mod build;
mod descriptor_diagnostics;
mod diagnostics;
/// Exports leaks queries.
pub mod exports_leaks;
mod member_access;
mod membership;
/// Module path queries.
pub mod module_path;
mod ownership;
/// Placement checks queries.
pub mod placement_checks;
/// Projection queries.
pub mod projection;
mod services;
/// Sites queries.
pub mod sites;
mod syntax;
mod visibility;
mod visible_packages;
mod warnings;

pub use availability::archive_module_named;
pub use availability::classpath_module_names;
pub use availability::module_exists;
pub use build::graph_with_jdk;
pub use build::module_graph;
pub use diagnostics::module_diagnostics;
pub use diagnostics::set_memo_capacity;
pub use module_path::ModulePath;
pub use module_path::{OptionModules, option_modules};
use placement_checks::placement;
use syntax::{
    directive_has_modifier, directive_operands, module_name, nameref_ident, split_operands,
};
pub use syntax::{directive_operand_segments, file_package};
use warnings::{visible_outside_package, warning_runs};

/// A required module and its transitive-readability flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiresDir {
    /// The required module name.
    pub name: SmolStr,
    /// `requires transitive`: a module reading this one reads `name` too.
    pub transitive: bool,
}

/// A package exported to all modules or to named target modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDir {
    /// The dot-separated package name.
    pub package: SmolStr,
    /// Named target modules; an empty list denotes an unqualified export.
    pub targets: Vec<SmolStr>,
}

/// A service and the implementations a descriptor provides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvidesDir {
    /// The service type name.
    pub service: SmolStr,
    /// Provider type names in declaration order.
    pub impls: Vec<SmolStr>,
}

/// One named source module with its merged descriptors and packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleNode {
    pub name: SmolStr,
    /// The first `module-info.java` other modules read this module from.
    pub file: FileId,
    pub requires: Vec<RequiresDir>,
    pub exports: Vec<PackageDir>,
    pub provides: Vec<ProvidesDir>,
    /// Each `module-info.java` declaring this module, with its own
    /// directives and its root directory. Every source file whose logical
    /// path starts with a root directory is attributed to this module, and
    /// is checked against that descriptor's directives (REQ-2856).
    ///
    /// Usually one entry. A project whose test sources carry their own
    /// `module-info.java` repeating the main artifact's module name has
    /// several descriptors for one module — JLS §7.7 allows a module exactly
    /// one declaration, and a build that compiles both patches the second
    /// source root into the same module (`--patch-module`), so they describe
    /// one module and are merged into one node here. The node's own
    /// directives and deprecation are those of its main descriptors, which
    /// other modules read; a file of the module reads its own descriptor's.
    /// One file two compilations compile is a descriptor of each.
    pub descriptors: Vec<Descriptor>,
    /// Packages declared by the source files attributed to this module, in
    /// first-seen order and de-duplicated.
    pub packages: Vec<SmolStr>,
    /// Whether a declaration of the module is `@Deprecated`, and for removal.
    pub deprecation: Option<Deprecation>,
}

/// How a module declaration is deprecated (JLS 9.6.4.6).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Deprecation {
    /// `@Deprecated`.
    Deprecated,
    /// `@Deprecated(forRemoval = true)`.
    ForRemoval,
}

/// One `module-info.java` of a module: the directives it declares itself,
/// which the source files under its root are compiled against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptor {
    /// The `module-info.java` that declares it.
    pub file: FileId,
    /// The descriptor's logical path with the trailing `/module-info.java`
    /// stripped (e.g. `/p/moduleA`). Empty for a descriptor whose path holds
    /// no directory, which owns the files of its compilation and none by
    /// their path.
    pub root_dir: SmolStr,
    /// The compilation that holds it, whose every source is in its module
    /// (ADR-0577); `None` when the workspace records no compilation for it.
    pub compilation: Option<vlie_salsa::CompilationId>,
    /// Whether that compilation compiles tests, as the project model marks
    /// it, so no other module reads this descriptor's directives.
    pub test: bool,
    pub requires: Vec<RequiresDir>,
    pub exports: Vec<PackageDir>,
}

impl Descriptor {
    /// How closely the root directory holds a file at `path`, the closest
    /// first: the longest directory, and of one directory two compilations
    /// share the descriptor that isn't a test compilation's. `None` when it
    /// doesn't hold the file.
    fn path_rank(&self, path: &str) -> Option<(Reverse<usize>, bool)> {
        (!self.root_dir.is_empty() && path_under(path, &self.root_dir))
            .then(|| (Reverse(self.root_dir.len()), self.test))
    }
}

/// A JDK module, from the `Module` attribute of its `module-info` class
/// (ADR-0410).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JdkModule {
    pub name: SmolStr,
    pub requires: Vec<RequiresDir>,
    pub exports: Vec<PackageDir>,
    /// Every package the module holds.
    pub packages: Vec<SmolStr>,
    /// Whether its `module-info` class is `@Deprecated`, and for removal.
    pub deprecation: Option<Deprecation>,
    /// Whether its `ModuleResolution` attribute keeps it out of the unnamed
    /// module's default roots, as an incubator module's does in the run-time
    /// image and not in `ct.sym`.
    pub not_resolved_by_default: bool,
}

/// An immutable workspace and platform module catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleGraph {
    pub modules: Arc<[ModuleNode]>,
    /// Whether the workspace declares at least one named module.
    pub has_named_module: bool,
    /// The JDK's modules at the release the compilation serves; empty when the
    /// JDK's descriptors can't be read, which leaves every rule over a JDK
    /// module to the missing-fact rule (REQ-9784).
    pub jdk_modules: Arc<[JdkModule]>,
}

/// Whether to follow a visited module's outgoing transitive edges.
enum ReadBranch {
    Follow,
    Skip,
}

impl ModuleGraph {
    fn by_name(&self, name: &str) -> Option<&ModuleNode> {
        self.modules.iter().find(|m| m.name == name)
    }
    fn contains(&self, name: &str) -> bool {
        self.modules.iter().any(|m| m.name == name) || self.jdk_module(name).is_some()
    }

    /// The JDK module named `name`.
    pub fn jdk_module(&self, name: &str) -> Option<&JdkModule> {
        self.jdk_modules.iter().find(|m| m.name == name)
    }

    /// The JDK module holding `package`.
    pub fn jdk_module_of_package(&self, package: &str) -> Option<&JdkModule> {
        self.jdk_modules
            .iter()
            .find(|m| m.packages.iter().any(|p| p == package))
    }

    /// The `requires` directives of the project or JDK module `name`, or
    /// `None` when the graph holds no descriptor for it.
    /// Direct requirements of the named module.
    pub fn requires_of(&self, name: &str) -> Option<&[RequiresDir]> {
        self.by_name(name)
            .map(|m| m.requires.as_slice())
            .or_else(|| self.jdk_module(name).map(|m| m.requires.as_slice()))
    }

    /// The named module owning `file` (see [`Self::owning_descriptor`]).
    /// `None` for a file in no module (the unnamed module).
    pub fn owning_module(&self, db: &dyn Db, file: SourceFile) -> Option<&ModuleNode> {
        self.owning_module_index(db, file).map(|i| &self.modules[i])
    }

    /// Index into [`Self::modules`] of the module owning `file` (see
    /// [`Self::owning_descriptor`]).
    pub fn owning_module_index(&self, db: &dyn Db, file: SourceFile) -> Option<usize> {
        self.owner(db, file).map(|(module, _)| module)
    }

    /// The named module owning `file` and the descriptor the file is
    /// compiled against: the descriptor its compilation holds, as javac
    /// compiles every source of a compilation into the module its
    /// `module-info.java` declares (ADR-0577), and for a file of no known
    /// compilation the descriptor whose root directory is the longest prefix
    /// of its path (REQ-2856).
    pub fn owning_descriptor(
        &self,
        db: &dyn Db,
        file: SourceFile,
    ) -> Option<(&ModuleNode, &Descriptor)> {
        self.owner(db, file).map(|(module, descriptor)| {
            let node = &self.modules[module];
            (node, &node.descriptors[descriptor])
        })
    }

    /// The descriptor of module `name` that `file`, which its placement puts
    /// into that module, is compiled against: the one its compilation holds,
    /// and for a file of no known compilation the one whose root directory
    /// holds it. `None` for a compilation that patches the module with no
    /// descriptor of its own, which reads the module as others do.
    fn descriptor_in(&self, db: &dyn Db, file: SourceFile, name: &str) -> Option<&Descriptor> {
        let descriptors = &self.by_name(name)?.descriptors;
        match compilation_of(db, file) {
            Some(compilation) => descriptors
                .iter()
                .find(|d| d.compilation.as_ref() == Some(&compilation)),
            None => descriptors
                .iter()
                .filter_map(|d| Some((d, d.path_rank(file.path(db))?)))
                .min_by_key(|&(_, rank)| rank)
                .map(|(d, _)| d),
        }
    }

    /// The indexes of the module and of the descriptor owning `file`.
    fn owner(&self, db: &dyn Db, file: SourceFile) -> Option<(usize, usize)> {
        owner_in_modules(db, &self.modules, file)
    }

    /// Whether module `from` reads `to`, as JLS 7.7.1 defines it: a module
    /// reads itself, `java.base`, each module it requires, and each module
    /// that a module it reads requires transitively, and no other. The
    /// visited set ends a `requires` cycle (REQ-2805).
    ///
    /// A module the graph holds no descriptor for, `from`, `to` or one met
    /// on the way, is a missing fact, and readability involving it answers
    /// "reads" (REQ-9784), because nothing says what it requires.
    pub fn reads(&self, from: &str, to: &str) -> bool {
        match self.requires_of(from) {
            Some(direct) => self.reads_through(from, direct, to, None),
            None => true,
        }
    }

    /// Whether a file of module `from` compiled against a descriptor whose
    /// `requires` are `direct`, with the compiler options `options`, reads
    /// `to`, as [`Self::reads`] answers past the first edge (REQ-2856).
    ///
    /// Each `--add-reads from=target` in `options` reads as one more plain
    /// `requires target` of `from`, as javac appends it to the module's
    /// directives: `from` reads `target` and what `target` requires
    /// transitively. An `--add-reads` of a module met on the way is no
    /// `requires transitive`, so it gives `from` nothing.
    ///
    /// javac 25 follows an `ALL-UNNAMED` edge to every resolved module.
    /// Neither that edge nor a named `--add-reads` resolves a new module.
    pub fn reads_through(
        &self,
        from: &str,
        direct: &[RequiresDir],
        to: &str,
        options: Option<&vlie_salsa::JavacOptions>,
    ) -> bool {
        self.reads_through_with_path(from, direct, to, options, &ModulePath::default())
    }

    /// Like [`Self::reads_through`], additionally consulting the descriptors
    /// of `path`, the compilation's module path, so its modules participate
    /// in JLS 7.7.1 readability rather than falling back to the missing-fact
    /// rule.
    fn reads_through_with_path(
        &self,
        from: &str,
        direct: &[RequiresDir],
        to: &str,
        options: Option<&vlie_salsa::JavacOptions>,
        path: &ModulePath,
    ) -> bool {
        if from == to || to == "java.base" {
            return true;
        }
        let path_mod = |name: &str| path.named(name);
        let target_is_known = self.requires_of(to).is_some() || path_mod(to).is_some();
        if !target_is_known {
            return true;
        }
        match self.walk_readable_modules(from, direct, options, path, |name| {
            if name == to {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(ReadBranch::Follow)
            }
        }) {
            ControlFlow::Break(()) => true,
            ControlFlow::Continue(missing_descriptor) => missing_descriptor,
        }
    }

    /// Walk the concrete named reads in declaration order. Unknown
    /// descriptors end their branches; the return value records whether
    /// a missing descriptor prevented completing the walk. Visibility
    /// queries use that uncertainty, whereas positive package conflicts
    /// require an actually visited exporter.
    fn walk_readable_modules(
        &self,
        from: &str,
        direct: &[RequiresDir],
        options: Option<&vlie_salsa::JavacOptions>,
        path: &ModulePath,
        mut visit: impl FnMut(&str) -> ControlFlow<(), ReadBranch>,
    ) -> ControlFlow<(), bool> {
        let mut stack: Vec<&str> = direct.iter().map(|r| r.name.as_str()).collect();
        let mut through_unnamed = false;
        let mut resolved = None;
        if let Some(opts) = options {
            for (module, targets) in &opts.add_reads {
                if module.as_str() != from {
                    continue;
                }
                // Add-reads targets must have been resolved independently.
                let resolved = resolved.get_or_insert_with(|| {
                    let roots = self
                        .modules
                        .iter()
                        .filter(|m| m.name.as_str() != from)
                        .map(|m| m.name.clone())
                        .chain(direct.iter().map(|r| r.name.clone()))
                        .collect();
                    module_path::resolve_roots(self, opts, path, roots)
                });
                for target in targets {
                    if target == "ALL-UNNAMED" {
                        through_unnamed = true;
                    } else if resolved.contains(target) {
                        stack.push(target.as_str());
                    }
                }
            }
        }
        // javac prepends the mandated read of java.base when it isn't
        // explicitly required. An absent implicit platform descriptor
        // does not make otherwise known reads uncertain.
        if from != "java.base" && !direct.iter().any(|r| r.name == "java.base") {
            visit("java.base")?;
        }
        stack.reverse();
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        let mut missing_descriptor = false;
        let mut expanded_automatic = false;
        while let Some(current) = stack.pop() {
            if current == from || !seen.insert(current) {
                continue;
            }
            if matches!(visit(current)?, ReadBranch::Skip) {
                continue;
            }
            if let Some(requires) = self.requires_of(current) {
                stack.extend(
                    requires
                        .iter()
                        .rev()
                        .filter(|r| r.transitive)
                        .map(|r| r.name.as_str()),
                );
                continue;
            }
            if let Some(module) = path.named(current) {
                if module.is_automatic() {
                    // Automatic modules require one another transitively.
                    if !expanded_automatic {
                        expanded_automatic = true;
                        let automatic: Vec<_> = path
                            .selected()
                            .filter(|m| m.is_automatic() && self.requires_of(&m.name).is_none())
                            .map(|m| m.name.as_str())
                            .collect();
                        stack.extend(automatic.into_iter().rev());
                    }
                    continue;
                }
                stack.extend(
                    module
                        .requires
                        .iter()
                        .rev()
                        .filter(|r| r.transitive)
                        .map(|r| r.name.as_str()),
                );
                continue;
            }
            missing_descriptor = true;
        }
        if through_unnamed && let Some(resolved) = resolved {
            // The unnamed module reads all resolved modules. Order the
            // set before visiting; those roots are already closed.
            let mut names: Vec<_> = resolved.iter().collect();
            names.sort_unstable();
            for name in names {
                if name != from && !seen.contains(name.as_str()) {
                    visit(name)?;
                }
            }
        }
        ControlFlow::Continue(missing_descriptor)
    }
}

/// The indexes of the module and descriptor owning `file` within `modules`.
fn owner_in_modules(
    db: &dyn Db,
    modules: &[ModuleNode],
    file: SourceFile,
) -> Option<(usize, usize)> {
    if let Some(compilation) = compilation_of(db, file) {
        let held = modules.iter().enumerate().find_map(|(i, m)| {
            m.descriptors
                .iter()
                .position(|d| d.compilation.as_ref() == Some(&compilation))
                .map(|j| (i, j))
        });
        if held.is_some() {
            return held;
        }
    }
    let path = file.path(db);
    modules
        .iter()
        .enumerate()
        .flat_map(|(i, m)| {
            m.descriptors
                .iter()
                .enumerate()
                .filter_map(move |(j, d)| Some(((i, j), d.path_rank(path)?)))
        })
        .min_by_key(|&(_, rank)| rank)
        .map(|(owner, _)| owner)
}

/// The compilation that compiles `file`, when the project model records one.
fn compilation_of(db: &dyn Db, file: SourceFile) -> Option<vlie_salsa::CompilationId> {
    db.file_compilations()?.compilation_of(db, file.file_id(db))
}

/// Whether logical `path` lies under directory `dir` (a whole-segment prefix):
/// `path == dir` or `path` starts with `dir` + `/`.
fn path_under(path: &str, dir: &str) -> bool {
    path == dir
        || (path.len() > dir.len() && path.as_bytes()[dir.len()] == b'/' && path.starts_with(dir))
}

/// Each named module of the workspace, with its `module-info.java` and the
/// compilation that compiles it, `None` when the project model names none.
#[salsa::tracked(returns(clone))]
pub fn descriptor_modules(
    db: &dyn Db,
) -> Vec<(FileId, Option<vlie_salsa::CompilationId>, SmolStr)> {
    let modules = build::source_modules(db);
    modules
        .iter()
        .flat_map(|m| {
            m.descriptors
                .iter()
                .map(|d| (d.file, d.compilation.clone(), m.name.clone()))
        })
        .collect()
}

/// The named module `file` belongs to: the one `--patch-module` compiles it
/// into, its own or its compilation's, or the one whose descriptor owns it.
/// `None` for the unnamed module and for a file the graph can't place.
pub fn file_module(db: &dyn Db, file: SourceFile) -> Option<SmolStr> {
    let graph = module_graph(db);
    membership::patched_module(db, file.file_id(db), &graph)
        .or_else(|| graph.owning_module(db, file).map(|m| m.name.clone()))
}

/// Whether `package` is visible in the module `from`, as javac reads a name
/// written `from/name`: a package of that module, or one a module it reads
/// exports to it.
pub fn package_visible_to(db: &dyn Db, file: SourceFile, from: &str, package: &str) -> bool {
    let graph = module_graph(db);
    let modules = membership::FileModules::new(db, file, &graph);
    ownership::package_visible_to(db, file, &modules, from, package)
}

/// Whether the named module `module` holds class `class`, as `file` reads it.
pub fn module_holds_class(
    db: &dyn Db,
    file: SourceFile,
    module: &str,
    class: vlie_salsa::TypeId<'_>,
) -> bool {
    let graph = module_graph(db);
    let modules = membership::FileModules::new(db, file, &graph);
    matches!(
        ownership::class_module(db, file.file_id(db), class, &modules),
        ownership::ClassModule::Named(owner) if owner.name == module
    )
}
