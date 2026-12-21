// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which module one Java file compiles into, and what its module checks
//! read beside the graph: its javac options, its compilation's module path
//! and the release it targets (JLS 7.7.5, REQ-2856).
//!
//! A file compiles into a named module, the unnamed module, or a module the
//! analysis doesn't know, which leaves every module rule over it to the
//! missing-fact rule (REQ-9784).

use std::collections::BTreeMap;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::JavaVersion;
use vlie_salsa::{Db, FileId, SourceFile};

use super::module_path::{ModulePath, path_modules, unnamed_module_resolved};
use super::{ModuleGraph, RequiresDir, placement};

/// The named module a file compiles into, with the `requires` of the
/// descriptor it is compiled against (REQ-2856).
pub(super) struct NamedOwner {
    pub(super) name: SmolStr,
    pub(super) requires: Vec<RequiresDir>,
}

/// Which module a file compiles into, as far as the analysis knows.
pub(super) enum Membership {
    /// A named module: the descriptor its compilation or its directory
    /// holds, or the module `--patch-module` compiles it into.
    Named(NamedOwner),
    /// The unnamed module: a file of a known compilation that compiles no
    /// module, or, in a workspace the project model gives no compilations,
    /// a file outside every module where no named module is declared or a
    /// module path is given.
    Unnamed,
    /// A file whose module is a missing fact: it has no logical path, is
    /// patched into a module whose descriptor isn't read, or lies outside
    /// every module of a workspace that declares one with nothing saying
    /// how the build compiles it.
    Unknown,
}

/// What the module checks of one file read beside the graph: its javac
/// options, its compilation's module path, the release it targets, and the
/// module it compiles into.
pub(super) struct FileModules<'g> {
    pub(super) graph: &'g ModuleGraph,
    pub(super) options: Arc<vlie_salsa::JavacOptions>,
    pub(super) path: Arc<ModulePath>,
    pub(super) target: JavaVersion,
    pub(super) membership: Membership,
}

impl<'g> FileModules<'g> {
    pub(super) fn new(db: &dyn Db, file: SourceFile, graph: &'g ModuleGraph) -> Self {
        let file_id = file.file_id(db);
        let options = vlie_salsa::javac_options_of(db, file_id);
        let path = path_modules(db, &options.module_path);
        let target = vlie_salsa::resolve_target_versions(db, file_id).java;
        let membership = membership(db, file, graph, &options, &path);
        Self {
            graph,
            options,
            path,
            target,
            membership,
        }
    }

    /// Whether the compilation has a module system: JPMS modules came with
    /// Java 9 (REQ-9714).
    pub(super) fn has_module_system(&self) -> bool {
        self.target >= JavaVersion(9)
    }

    /// Whether the named module `own` reads module `to` (JLS 7.7.1), with
    /// the file's `--add-reads` and its module path's descriptors.
    pub(super) fn reads(&self, own: &NamedOwner, to: &str) -> bool {
        self.graph.reads_through_with_path(
            &own.name,
            &own.requires,
            to,
            Some(&self.options),
            &self.path,
        )
    }

    /// The modules javac resolves for the file's unnamed module.
    pub(super) fn unnamed_resolved(&self) -> FxHashSet<SmolStr> {
        unnamed_module_resolved(self.graph, &self.options, &self.path, self.target)
    }

    /// Whether the unnamed module's view has any module to check against.
    pub(super) fn knows_modules(&self) -> bool {
        !self.graph.jdk_modules.is_empty() || !self.path.is_empty()
    }
}

/// Which module `file` compiles into. A file of a recorded compilation
/// that no descriptor or patch places is in the unnamed module, because its
/// compilation compiles no module; without a recorded compilation, only a
/// workspace with no named module or a file given a module path is known
/// to compile one there.
fn membership(
    db: &dyn Db,
    file: SourceFile,
    graph: &ModuleGraph,
    options: &vlie_salsa::JavacOptions,
    path: &ModulePath,
) -> Membership {
    let file_id = file.file_id(db);
    if let Some(name) = patched_module(db, file_id, graph) {
        let requires = graph.requires_of(&name).or_else(|| {
            path.named(&name)
                .filter(|m| !m.is_automatic())
                .map(|m| m.requires.as_slice())
        });
        return match requires {
            Some(requires) => Membership::Named(NamedOwner {
                name,
                requires: requires.to_vec(),
            }),
            None => Membership::Unknown,
        };
    }
    if let Some((node, descriptor)) = graph.owning_descriptor(db, file) {
        return Membership::Named(NamedOwner {
            name: node.name.clone(),
            requires: descriptor.requires.clone(),
        });
    }
    if placement(db, file).is_some() || file.path(db).is_empty() {
        return Membership::Unknown;
    }
    let compiled = db
        .file_compilations()
        .is_some_and(|fc| fc.compilation_of(db, file_id).is_some());
    if compiled || !graph.has_named_module || !options.module_path.is_empty() {
        Membership::Unnamed
    } else {
        Membership::Unknown
    }
}

/// The files javac compiles in one run, as the project model groups them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum CompilationScope {
    /// A compilation the model records.
    Compilation(vlie_salsa::CompilationId),
    /// A build module the model gives no compilations.
    BuildModule(SmolStr),
    /// The workspace, which the model splits into neither.
    Workspace,
}

impl CompilationScope {
    fn of(db: &dyn Db, file: FileId) -> Self {
        if let Some(id) = db
            .file_compilations()
            .and_then(|fc| fc.compilation_of(db, file))
        {
            return Self::Compilation(id);
        }
        match db.module_assignments().and_then(|a| a.module_of(db, file)) {
            Some(module) => Self::BuildModule(module),
            None => Self::Workspace,
        }
    }
}

/// The module `--patch-module` compiles each compilation's sources into,
/// for the compilations whose patch placements name one module.
#[salsa::tracked(returns(clone))]
fn compilation_patches(db: &dyn Db) -> Arc<BTreeMap<CompilationScope, SmolStr>> {
    let Some(placements) = db.module_placements() else {
        return Arc::default();
    };
    let mut patches: BTreeMap<CompilationScope, Option<SmolStr>> = BTreeMap::new();
    for (&file, placement) in placements.by_file(db) {
        let vlie_salsa::ModulePlacement::Patch { name } = placement else {
            continue;
        };
        let scope = CompilationScope::of(db, file);
        let entry = patches.entry(scope).or_insert_with(|| Some(name.clone()));
        if entry.as_ref() != Some(name) {
            // Two modules patched in one compilation leave the module of
            // its other sources unknown.
            *entry = None;
        }
    }
    Arc::new(
        patches
            .into_iter()
            .filter_map(|(scope, name)| Some((scope, name?)))
            .collect(),
    )
}

/// The module javac compiles `file` into by `--patch-module`: its own
/// placement's, or, for a file no placement or descriptor places, the module
/// another source of its compilation is patched into. javac's single-module
/// mode compiles every source of one run into one module, so a file
/// compiled beside a file patched into `java.base` is in `java.base` too:
/// javac 25 rejects its use of `java.sql` as `java.base` not reading it.
pub(super) fn patched_module(db: &dyn Db, file: FileId, graph: &ModuleGraph) -> Option<SmolStr> {
    match db.module_placements()?.placement_of(db, file) {
        Some(vlie_salsa::ModulePlacement::Patch { name }) => Some(name),
        Some(vlie_salsa::ModulePlacement::SourcePath { .. }) => None,
        None => {
            let source = db.lookup_file(file)?;
            if graph.owner(db, source).is_some()
                || vlie_salsa::javac_options_of(db, file)
                    .module_source_path
                    .is_some()
            {
                return None;
            }
            compilation_patches(db)
                .get(&CompilationScope::of(db, file))
                .cloned()
        }
    }
}

/// Whether `file` and `other` compile in one javac run.
pub(super) fn same_compilation(db: &dyn Db, file: FileId, other: FileId) -> bool {
    CompilationScope::of(db, file) == CompilationScope::of(db, other)
}
