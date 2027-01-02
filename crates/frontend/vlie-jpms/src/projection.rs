// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The module graph as one file's module checks read it (REQ-9422).
//!
//! The checks read a module's directives only along the `requires` edges
//! from a few start modules: the file's own module, the modules the
//! descriptor it is compiled against requires, the modules its
//! `--add-reads`, `--add-modules` and `--limit-modules` name, the module
//! path's modules and what their descriptors require, and the modules a
//! `module-info.java` declares and requires. Every module a check reads the
//! `requires`, `exports`, `provides` or deprecation of is one those edges
//! reach: a named module's checks read the exports of the modules it reads,
//! the unnamed module's those of the modules it resolves, and a descriptor's
//! checks those of the modules it requires. A module no edge reaches is read
//! only for its name and its packages, which say where a type belongs.
//! [`crate::projection::file_graph`] keeps the directives
//! of the modules the edges reach and clears every other module's, so the
//! projection a file reads compares equal across a directive edit of a
//! module it never reaches, and its checks keep their memo.

use std::collections::BTreeSet;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_parse_queries::queries::full_cst;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::membership::patched_module;
use super::module_path::path_modules;
use super::{Descriptor, ModuleGraph, ModuleNode, directive_operands, module_graph, module_name};

/// The modules whose `requires` closure one file's checks read, and the JDK
/// archive its compilation reads the JDK's modules from.
#[salsa::interned]
struct GraphView<'db> {
    #[returns(ref)]
    seeds: Arc<[SmolStr]>,
    archive: Option<vlie_salsa::JarId<'db>>,
}

/// The module graph `file`'s module checks read: the workspace's modules
/// with the directives of every module the file's checks never reach
/// cleared, and the JDK's modules of the release and platform its
/// compilation reads.
pub fn file_graph(db: &dyn Db, file: SourceFile) -> Arc<ModuleGraph> {
    let archive = vlie_library_index::jdk_module_archive_for_file(db, file.file_id(db));
    let view = GraphView::new(db, file_graph_seeds(db, file), archive);
    projected_graph(db, view)
}

/// The start modules of `file`'s `requires` walks, sorted.
#[salsa::tracked(returns(clone))]
fn file_graph_seeds(db: &dyn Db, file: SourceFile) -> Arc<[SmolStr]> {
    let graph = module_graph(db);
    let file_id = file.file_id(db);
    let options = vlie_salsa::javac_options_of(db, file_id);
    let mut seeds: BTreeSet<SmolStr> = BTreeSet::new();
    // A test descriptor's own `requires` are no edge of its module's node, so
    // the walk starts from them too (REQ-2856).
    let patched = patched_module(db, file_id, &graph).map(|name| {
        let descriptor = graph.descriptor_in(db, file, &name);
        (name, descriptor)
    });
    let owning = graph
        .owning_descriptor(db, file)
        .map(|(module, descriptor)| (module.name.clone(), Some(descriptor)));
    for (module, descriptor) in patched.into_iter().chain(owning) {
        seeds.insert(module);
        seeds.extend(
            descriptor
                .into_iter()
                .flat_map(|d| &d.requires)
                .map(|r| r.name.clone()),
        );
    }
    for (module, targets) in &options.add_reads {
        seeds.insert(module.clone());
        seeds.extend(targets.iter().cloned());
    }
    // A target is read only once it is resolved, and every source module is
    // a root of that resolution, so its `requires` decide the edge. An edge
    // through the unnamed module reaches every source module's exports too.
    if !options.add_reads.is_empty() {
        seeds.extend(graph.modules.iter().map(|m| m.name.clone()));
    }
    seeds.extend(options.add_modules.iter().cloned());
    // `--limit-modules` bounds what the compilation observes by the closure
    // of the modules it names over their `requires`.
    seeds.extend(options.limit_modules.iter().flatten().cloned());
    for module in path_modules(db, &options.module_path).in_order() {
        seeds.insert(module.name.clone());
        seeds.extend(module.requires.iter().map(|r| r.name.clone()));
    }
    // A descriptor the graph doesn't hold, as one on a source path, still
    // has its own `requires` walked for cycles.
    let root = full_cst(db, file).cst();
    for module_decl in root
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
    {
        seeds.insert(module_name(&module_decl));
        for directive in module_decl
            .descendants()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        {
            if let (Some(keyword), operands) = directive_operands(&directive)
                && keyword == "requires"
            {
                seeds.extend(operands.into_iter().take(1));
            }
        }
    }
    seeds.into_iter().collect()
}

/// The graph a `GraphView` reads.
#[salsa::tracked(returns(clone))]
fn projected_graph<'db>(db: &'db dyn Db, view: GraphView<'db>) -> Arc<ModuleGraph> {
    let base = super::graph_with_jdk(db, *view.archive(db));
    let mut reached: FxHashSet<&str> = FxHashSet::default();
    let mut stack: Vec<&str> = view.seeds(db).iter().map(SmolStr::as_str).collect();
    while let Some(name) = stack.pop() {
        if !reached.insert(name) {
            continue;
        }
        if let Some(requires) = base.requires_of(name) {
            stack.extend(requires.iter().map(|r| r.name.as_str()));
        }
    }
    if base
        .modules
        .iter()
        .all(|m| reached.contains(m.name.as_str()))
    {
        return base;
    }
    let modules: Arc<[ModuleNode]> = base
        .modules
        .iter()
        .map(|m| {
            if reached.contains(m.name.as_str()) {
                return m.clone();
            }
            ModuleNode {
                name: m.name.clone(),
                file: m.file,
                requires: Vec::new(),
                exports: Vec::new(),
                provides: Vec::new(),
                descriptors: m
                    .descriptors
                    .iter()
                    .map(|d| Descriptor {
                        file: d.file,
                        root_dir: d.root_dir.clone(),
                        compilation: d.compilation.clone(),
                        test: d.test,
                        requires: Vec::new(),
                        exports: Vec::new(),
                    })
                    .collect(),
                packages: m.packages.clone(),
                deprecation: None,
            }
        })
        .collect();
    Arc::new(ModuleGraph {
        modules,
        has_named_module: base.has_named_module,
        jdk_modules: Arc::clone(&base.jdk_modules),
    })
}
