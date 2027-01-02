// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS module graphs, class ownership, readability, and exports shared
//! by type attribution and diagnostics.
//!
//! The graph reads workspace and binary module descriptors without semantic
//! analysis. Inference and module diagnostics share the graph's access facts.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `descriptor_nodes` and `source_modules` read only the edited descriptor again, and trivia changes neither. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::an_edited_descriptor_is_the_only_one_read_again` |
//! | `module_graph` follows a class's package and no other part of it. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::a_class_edit_rebuilds_the_graph_only_when_its_package_changes` |
//! | Written class access follows descriptor edits while its identity stays resolved. | incremental recomputation | REQ-5550 | `tests/crates/vlie-jpms-tests/tests/it/module_visibility.rs::written_class_access_follows_descriptor_edits` |
//! | Unnamed class access follows resolved modules, and unknown membership proves no restriction. | pure data structure or algorithm | REQ-5550 | `tests/crates/vlie-jpms-tests/tests/it/module_visibility.rs::unnamed_and_unknown_written_class_access` |
//! | Named modules span compilations, and known unnamed membership distinguishes different compilations. | pure data structure or algorithm | REQ-2856 | `tests/crates/vlie-jpms-tests/tests/it/module_membership.rs::same_module_for_declared_signatures` |
//! | `descriptor_modules` follows the descriptors' names and compilations and no package. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::the_descriptor_list_follows_names_and_compilations` |
//! | `jdk_modules_for_archive` runs once per JDK. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::the_jdks_modules_are_read_again_only_for_another_jdk` |
//! | `compilation_module_names` and `classpath_module_names` follow the compilation's class path and the pool. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::the_class_paths_module_names_follow_the_pool_and_the_compilation` |
//! | `file_graph_seeds` and `projected_graph` give files with the same start modules one projection. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::files_with_the_same_start_modules_share_one_projection` |
//! | `compilation_patches` follows the placements alone. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::a_compilations_patched_module_follows_the_placements_alone` |
//! | `resolved_modules` follows the descriptor and compilation assignment of a file and no body edit. | incremental recomputation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_query_reuse.rs::resolved_module_queries_follow_the_compilation` |
//! | Distinct compilations resolve their own modules on cold and warm snapshots after JDK and module-path edits. | concurrency or cancellation | REQ-9422 | `tests/crates/vlie-jpms-tests/tests/it/module_views_concurrent.rs::concurrent_resolution_follows_jdk_and_module_path_edits` |
//! | Readability is the closure of transitive `requires` past the first edge, over cycles too. | property over generated input | REQ-2805 | `tests/crates/vlie-jpms-tests/tests/it/generated_readability.rs::reads_is_the_closure_of_transitive_requires_past_the_first_edge` |
//! | A missing descriptor on the way leaves no module unread. | property over generated input | REQ-9784 | `tests/crates/vlie-jpms-tests/tests/it/generated_readability.rs::a_missing_descriptor_on_the_way_leaves_no_module_unread` |
//! | Resolution is the closure of every `requires`. | property over generated input | — | `tests/crates/vlie-jpms-tests/tests/it/generated_readability.rs::resolution_is_the_closure_of_every_requires` |
//! | A malformed descriptor keeps the directives it states. | error path no source file can reach | — | `tests/crates/vlie-jpms-tests/tests/it/graph_directives.rs::a_malformed_descriptor_keeps_the_directives_it_states` |
//! | Repeated descriptors of one module name merge into one module. | pure data structure or algorithm | REQ-2856 | `tests/crates/vlie-jpms-tests/tests/it/graph_directives.rs::descriptors_of_one_name_merge_into_one_module` |
//! | An empty workspace has an empty graph. | error path no source file can reach | — | `tests/crates/vlie-jpms-tests/tests/it/graph_directives.rs::an_empty_workspace_has_an_empty_graph` |
//! | A package belongs to the module of the closest root, once. | pure data structure or algorithm | — | `tests/crates/vlie-jpms-tests/tests/it/graph_packages.rs::a_package_belongs_to_the_module_of_the_closest_root` |
//! | A file moved to another compilation takes its package along. | configuration, project-model or command-line parsing | REQ-2856 | `tests/crates/vlie-jpms-tests/tests/it/graph_packages.rs::a_reassigned_file_moves_its_package` |
//! | The graph lists modules and packages in the workspace's file order. | pure data structure or algorithm | — | `tests/crates/vlie-jpms-tests/tests/it/graph_packages.rs::the_graph_follows_the_workspaces_file_order` |
//! | `--add-modules`, `--limit-modules` and the JDK decide the unnamed module's roots. | configuration, project-model or command-line parsing | REQ-5461 | `tests/crates/vlie-jpms-tests/tests/it/module_resolution.rs::the_module_options_decide_the_unnamed_modules_roots` |
//! | The first archive of a name on the module path is the module. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-jpms-tests/tests/it/module_resolution.rs::the_first_archive_of_a_name_on_the_module_path_is_the_module` |
//! | A compilation observes a workspace module along the build's edges. | configuration, project-model or command-line parsing | REQ-6964 | `tests/crates/vlie-jpms-tests/tests/it/module_observability.rs::a_workspace_module_is_observed_along_the_builds_edges` |
//! | A name several build modules declare is found along the edge to either. | configuration, project-model or command-line parsing | REQ-6964 | `tests/crates/vlie-jpms-tests/tests/it/module_observability.rs::a_name_two_build_modules_declare_is_found_along_either_edge` |
//! | An archive module is the first of its name the compilation reads. | configuration, project-model or command-line parsing | REQ-7913 | `tests/crates/vlie-jpms-tests/tests/it/module_observability.rs::an_archive_module_is_the_first_of_its_name_the_compilation_reads` |
//! | An exploded module is discovered from a virtual class directory. | port contract or isolated crate boundary using `vlie-test-mocks` | REQ-7913 | `tests/crates/vlie-jpms-tests/tests/it/module_observability.rs::an_exploded_class_directory_is_read_as_a_module` |
//! | A compilation of named modules resolves what they require within the limit. | configuration, project-model or command-line parsing | REQ-6924 | `tests/crates/vlie-jpms-tests/tests/it/module_resolution.rs::a_compilation_of_named_modules_resolves_what_they_require` |
//! | A file names the modules its compilation resolves. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-jpms-tests/tests/it/module_observability.rs::a_file_names_the_modules_its_compilation_resolves` |
//! | A found module counts where what is resolved is unknown. | error path no source file can reach | REQ-9784 | `tests/crates/vlie-jpms-tests/tests/it/module_observability.rs::a_found_module_counts_where_what_is_resolved_is_unknown` |
//! | A file's compilation decides its module before its path. | configuration, project-model or command-line parsing | REQ-2856 | `tests/crates/vlie-jpms-tests/tests/it/module_membership.rs::a_files_compilation_decides_its_module_before_its_path` |
//! | A module sees its own packages and those the modules it reads export to it. | pure data structure or algorithm | — | `tests/crates/vlie-jpms-tests/tests/it/package_ownership.rs::a_module_sees_what_the_modules_it_reads_export_to_it` |
//! | A patch archive's classes are the patched module's, for the compilation that gives it. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-jpms-tests/tests/it/package_ownership.rs::a_patch_archives_classes_are_the_patched_modules` |
//! | A directive with a name missing keeps its other operands. | pure data structure or algorithm | — | `tests/crates/vlie-jpms-tests/tests/it/directive_syntax.rs::a_missing_name_is_no_operand` |

use std::cmp::Reverse;
use std::ops::ControlFlow;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId, SourceFile};

/// Module availability and resolution.
pub mod availability;
/// Workspace and JDK descriptor graph construction.
pub mod build;
mod class_access;
/// Compilation module membership.
pub mod membership;
/// Module path queries.
pub mod module_path;
/// Module and package ownership.
pub mod ownership;
/// Projection queries.
pub mod projection;
/// Module directive syntax helpers.
pub mod syntax;
/// Packages exposed to a compilation.
pub mod visible_packages;

pub use availability::{
    archive_module_named, classpath_module_names, module_exists, module_resolved,
};
pub use build::{graph_with_jdk, module_graph};
pub use class_access::{
    ClassModuleAccess, class_module_access, named_module_access, unnamed_module_access,
};
use module_path::ModuleLimit;
pub use module_path::{ModulePath, OptionModules, option_modules};
use syntax::{directive_has_modifier, directive_operands, module_name, split_operands};
pub use syntax::{directive_operand_segments, file_package};

/// Where the project model places `file` in the module system.
pub fn placement(db: &dyn Db, file: SourceFile) -> Option<vlie_salsa::ModulePlacement> {
    db.module_placements()?.placement_of(db, file.file_id(db))
}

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
    /// The workspace module named `name`.
    pub fn by_name(&self, name: &str) -> Option<&ModuleNode> {
        self.modules.iter().find(|m| m.name == name)
    }
    /// Whether a descriptor for module `name` is known.
    pub fn contains(&self, name: &str) -> bool {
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
    pub fn owner(&self, db: &dyn Db, file: SourceFile) -> Option<(usize, usize)> {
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
    ///
    /// A module `--limit-modules` hides isn't read through one that carries
    /// it. A hidden module in `direct` is an error at the descriptor, and
    /// readability then answers "reads" as for a missing fact.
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
        // javac drops a `requires` of a module `--limit-modules` hides. In a
        // module it compiles that is an error at the descriptor and ends the
        // compilation, so what the module would have read is a missing fact;
        // a compiled module loses the edge in silence.
        let limit = options.map(|options| ModuleLimit::new(self, options, path, from));
        let hides = |name: &str| limit.as_ref().is_some_and(|limit| limit.hides(name));
        let compiles = |name: &str| limit.as_ref().is_some_and(|limit| limit.compiles(name));
        let mut missing_descriptor = false;
        let mut stack: Vec<&str> = Vec::with_capacity(direct.len());
        for required in direct {
            if hides(&required.name) {
                missing_descriptor = true;
            } else {
                stack.push(required.name.as_str());
            }
        }
        let mut through_unnamed = false;
        let mut resolved = None;
        if let Some(opts) = options {
            for (module, targets) in &opts.add_reads {
                if module.as_str() != from {
                    continue;
                }
                // Add-reads targets must have been resolved independently.
                let resolved = resolved.get_or_insert_with(|| {
                    let others = self.modules.iter().map(|m| m.name.clone());
                    let others = others.filter(|name| name.as_str() != from);
                    let requires = direct.iter().map(|r| r.name.clone());
                    module_path::named_modules_resolved(self, opts, path, others, requires)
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
        let mut expanded_automatic = false;
        while let Some(current) = stack.pop() {
            if current == from || !seen.insert(current) {
                continue;
            }
            if matches!(visit(current)?, ReadBranch::Skip) {
                continue;
            }
            if let Some(requires) = self.requires_of(current) {
                for carried in requires.iter().rev().filter(|r| r.transitive) {
                    if !hides(&carried.name) {
                        stack.push(carried.name.as_str());
                    } else if compiles(current) {
                        missing_descriptor = true;
                    }
                }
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
                        .filter(|r| r.transitive && !hides(&r.name))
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

/// Whether two source files name types in the same Java module. A named
/// module can span compilations; for unnamed sources, compilation membership
/// determines whether a source signature is read as a compiled declaration.
#[salsa::tracked(returns(copy))]
pub fn same_type_module(db: &dyn Db, reader: SourceFile, declaration: SourceFile) -> bool {
    if reader == declaration {
        return true;
    }
    let graph = module_graph(db);
    let reader_modules = membership::FileModules::new(db, reader, &graph);
    let declaration_modules = membership::FileModules::new(db, declaration, &graph);
    match (reader_modules.membership, declaration_modules.membership) {
        (membership::Membership::Named(reader), membership::Membership::Named(declaration)) => {
            reader.name == declaration.name
        }
        (membership::Membership::Unnamed, membership::Membership::Unnamed) => {
            vlie_item_tree::same_compilation(db, reader.file_id(db), declaration.file_id(db))
        }
        _ => false,
    }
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
