// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation and module visibility distances and ranking.

#[cfg(test)]
use std::cell::Cell;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::CompilationKey;

/// The compilation `file`'s reads go through: its own, else its module's
/// `main`. A workspace that records no compilations compiles each module's
/// files together, as `main`. A file a recorded workspace leaves out of every
/// compilation reads as its module's `main` when the module has one and else
/// as the pool, because a compilation the table doesn't hold sees nothing of
/// its module. A source path file reads as a compilation whose source path
/// holds it.
pub fn compilation_of_file(db: &dyn Db, file: FileId) -> Option<vlie_salsa::CompilationId> {
    let compilations = db.file_compilations();
    if let Some(own) = compilations.and_then(|files| files.compilation_of(db, file)) {
        return Some(own);
    }
    let main = vlie_salsa::CompilationId {
        module: db.module_assignments()?.module_of(db, file)?,
        name: SmolStr::new_static("main"),
    };
    if let Some(reading) = compilations
        .and_then(|files| crate::source_path::reading_compilation(db, files, &main, file))
    {
        return Some(reading);
    }
    match compilations {
        Some(files) if !files.compilations(db).contains_key(&main) => None,
        _ => Some(main),
    }
}

/// The modules each module sees: for every module whose edges the project
/// model states, its own module ranked 0, then its listed dependencies in
/// classpath order.
#[derive(PartialEq, Eq, salsa::SalsaValue)]
pub struct ModuleVisibility {
    ranks: FxHashMap<SmolStr, FxHashMap<SmolStr, u32>>,
}

/// Each module's visible modules, memoized per [`vlie_salsa::ModuleAssignments`]
/// revision so a lookup costs one probe per candidate.
#[salsa::tracked(returns(clone))]
pub fn module_visibility(
    db: &dyn Db,
    assignments: vlie_salsa::ModuleAssignments,
) -> Arc<ModuleVisibility> {
    // A module sees itself and the modules its edges list, in their order,
    // and no module further: the project model lists each compilation's
    // whole class path, which Maven's `build-classpath` and Gradle's
    // resolved configurations already close over what the build passes on,
    // so a dependency's own `implementation` edge stays out of reach as it
    // does for javac (ADR-0387).
    let edges = assignments.dependencies(db);
    let ranks = edges
        .iter()
        .map(|(module, deps)| {
            let mut seen: FxHashMap<SmolStr, u32> = FxHashMap::default();
            for next in std::iter::once(module).chain(deps.iter()) {
                let rank = seen.len() as u32;
                seen.entry(next.clone()).or_insert(rank);
            }
            (module.clone(), seen)
        })
        .collect();
    Arc::new(ModuleVisibility { ranks })
}

/// Filter and rank `candidates` by the workspace module visibility of `module`
/// (ADR-0387). A file of any module on the source path of `reader`, a
/// compilation of `module`, ranks as the module's own.
pub fn filter_module_visible<'db>(
    db: &'db dyn Db,
    module: &SmolStr,
    reader: Option<&vlie_salsa::CompilationId>,
    candidates: &[TypeId<'db>],
) -> SmallVec<[TypeId<'db>; 1]> {
    let unrestricted = || candidates.iter().copied().collect();
    let Some(assignments) = db.module_assignments() else {
        return unrestricted();
    };
    if assignments.dependencies(db).is_empty() {
        return unrestricted();
    }
    let visibility = module_visibility(db, assignments);
    let Some(visible) = visibility.ranks.get(module) else {
        return unrestricted();
    };
    let mut ranked: SmallVec<[(u32, TypeId<'db>); 1]> = candidates
        .iter()
        .filter_map(|&tid| {
            let rank = match tid.origin(db) {
                DeclOrigin::Source(file) => match assignments.module_of(db, file) {
                    Some(m) if visibility.ranks.contains_key(&m) => {
                        visible.get(&m).copied().or_else(|| {
                            crate::source_path::own_distance(db, reader?, file).map(|_| 0)
                        })?
                    }
                    _ => u32::MAX,
                },
                _ => u32::MAX,
            };
            Some((rank, tid))
        })
        .collect();
    // Stable, so candidates of one rank keep the index's order.
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, tid)| tid).collect()
}

/// Whether a declaration in `declaring` is visible through the compilation
/// graph from `from`, which sees as the compilation its class view reads
/// through: its own, else its module's `main`. A file with neither sees the
/// entire workspace.
pub fn compilation_sees(db: &dyn Db, from: FileId, declaring: FileId) -> bool {
    let Some(table) = db.file_compilations() else {
        return true;
    };
    let Some(id) = compilation_of_file(db, from) else {
        return true;
    };
    compilation_id_distance(db, table, &id, declaring).is_some()
}

/// The compilation distance from `from` to the declaring compilation of
/// `declaring`, or `None` when `from` doesn't see it.
pub fn compilation_distance(
    db: &dyn Db,
    from: &vlie_salsa::CompilationId,
    declaring: FileId,
) -> Option<u32> {
    compilation_id_distance(db, db.file_compilations()?, from, declaring)
}

/// The declarations of each physically shared file, indexed by declaring
/// view. A refining view declares through its source set's original view.
/// The index depends on file paths and compilation membership, not file text.
#[salsa::tracked(returns(ref))]
fn shared_source_compilations(
    db: &dyn Db,
    table: vlie_salsa::FileCompilations,
) -> FxHashMap<FileId, Arc<[FileId]>> {
    let mut by_path: FxHashMap<&str, SmallVec<[FileId; 1]>> = FxHashMap::default();
    for &file in table.by_file(db).keys() {
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        let path = source.path(db);
        if !path.is_empty() {
            by_path.entry(path).or_default().push(file);
        }
    }
    let mut shared = FxHashMap::default();
    for views in by_path.values().filter(|views| views.len() > 1) {
        let declarations: Vec<_> = views
            .iter()
            .copied()
            .filter(|file| vlie_salsa::declaring_file(db, *file) == *file)
            .collect();
        if declarations.len() < 2 {
            continue;
        }
        let files: Arc<[_]> = declarations.into();
        for &file in files.iter() {
            shared.insert(file, Arc::clone(&files));
        }
    }
    shared
}

/// Compilation distance from `from` to `declaring`'s compilation (ADR-0437):
/// `Some(0)` within the same compilation, `Some(depth)` along `depends_on`
/// edges in BFS order within the same module, `Some(u32::MAX)` across modules
/// (where [`filter_module_visible`] ranks), and `None` when `from` doesn't
/// see it. Across modules, see [`sees_other_module`]. A file on `from`'s own
/// source path that none of those reach ranks after every one of them, in the
/// order of the source path's entries, and a source path file is seen only
/// through a source path ([`crate::source_path`]). Any other file no
/// compilation owns ranks `Some(u32::MAX - 1)`: after every compilation of
/// the module that sees it and before another module's declaration, because
/// nothing says which compilation it is in.
pub fn compilation_id_distance(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
    file: FileId,
) -> Option<u32> {
    let distance = unshadowed_compilation_distance(db, compilations, from, file)?;
    if distance == 0 {
        return Some(distance);
    }
    if let Some(views) = shared_source_compilations(db, compilations).get(&file) {
        let rank = shared_view_rank(db, compilations, from, file, distance);
        if views.iter().copied().any(|other| {
            other != file
                && unshadowed_compilation_distance(db, compilations, from, other).is_some_and(
                    |distance| shared_view_rank(db, compilations, from, other, distance) < rank,
                )
        }) {
            return None;
        }
    }
    Some(distance)
}

/// The ordinary visibility distance, without comparing other views of a file.
fn unshadowed_compilation_distance(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
    file: FileId,
) -> Option<u32> {
    let Some(declaring) = compilations.compilation_of(db, file) else {
        return if vlie_salsa::is_source_path_file(db, file) {
            crate::source_path::distance(db, compilations, from, file)
        } else {
            Some(u32::MAX - 1)
        };
    };
    if *from == declaring {
        return Some(0);
    }
    let compiled = if from.module == declaring.module {
        own_module_closure_of(db, compilations, CompilationKey::new(db, from.clone()))
            .distances
            .get(&declaring)
            .copied()
    } else {
        sees_other_module(db, compilations, from, &declaring).then_some(u32::MAX)
    };
    compiled.or_else(|| crate::source_path::own_distance(db, from, file))
}

/// Compare views of the same physical file using the ordinary source/module
/// precedence, then the nearest classpath edge and its declaring module's
/// order. Unknown edges give no preference between external views.
fn shared_view_rank(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
    file: FileId,
    distance: u32,
) -> (u32, u32, u32) {
    if distance != u32::MAX {
        return (distance, 0, 0);
    }
    let Some(declaring) = compilations.compilation_of(db, file) else {
        return (distance, u32::MAX, u32::MAX);
    };
    let edge_distance =
        other_module_distance(db, compilations, from, &declaring).unwrap_or(u32::MAX);
    let module_rank = db
        .module_assignments()
        .and_then(|assignments| {
            module_visibility(db, assignments)
                .ranks
                .get(&from.module)?
                .get(&declaring.module)
                .copied()
        })
        .unwrap_or(u32::MAX);
    (distance, edge_distance, module_rank)
}

#[cfg(test)]
thread_local! {
    static GRAPH_EDGE_VISITS: Cell<usize> = const { Cell::new(0) };
    static CLOSURE_EDGE_VISITS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(super) fn reset_edge_visit_counters() {
    GRAPH_EDGE_VISITS.with(|c| c.set(0));
    CLOSURE_EDGE_VISITS.with(|c| c.set(0));
}

#[cfg(test)]
pub(super) fn edge_visit_counters() -> (usize, usize) {
    (
        GRAPH_EDGE_VISITS.with(Cell::get),
        CLOSURE_EDGE_VISITS.with(Cell::get),
    )
}

/// Linear `O(V + E)` adjacency representation of the workspace compilation
/// graph, partitioned into same-module edges and direct cross-module edges
/// indexed by target module.
#[derive(PartialEq, Eq)]
struct CompilationGraph {
    same_module_deps:
        FxHashMap<vlie_salsa::CompilationId, SmallVec<[vlie_salsa::CompilationId; 4]>>,
    direct_other_module_edges: FxHashMap<
        vlie_salsa::CompilationId,
        FxHashMap<SmolStr, SmallVec<[vlie_salsa::CompilationId; 2]>>,
    >,
}

/// Build the workspace compilation adjacency graph in `O(V + E)`, memoized
/// per [`vlie_salsa::FileCompilations`] revision.
#[salsa::tracked(returns(ref))]
fn compilation_graph(db: &dyn Db, compilations: vlie_salsa::FileCompilations) -> CompilationGraph {
    let table = compilations.compilations(db);
    let mut same_module_deps = FxHashMap::with_capacity_and_hasher(table.len(), Default::default());
    let mut direct_other_module_edges = FxHashMap::default();
    for (id, compilation) in table {
        let mut same: SmallVec<[vlie_salsa::CompilationId; 4]> = SmallVec::new();
        for dep in compilation
            .depends_on
            .iter()
            .chain(&compilation.kmp_depends_on)
            .chain(&compilation.friend_compilations)
        {
            #[cfg(test)]
            GRAPH_EDGE_VISITS.with(|c| c.set(c.get() + 1));
            if dep.module == id.module {
                same.push(dep.clone());
            }
        }
        same_module_deps.insert(id.clone(), same);

        let mut by_target: FxHashMap<SmolStr, SmallVec<[vlie_salsa::CompilationId; 2]>> =
            FxHashMap::default();
        for edge in &compilation.depends_on {
            if edge.module != id.module {
                by_target
                    .entry(edge.module.clone())
                    .or_default()
                    .push(edge.clone());
            }
        }
        if !by_target.is_empty() {
            direct_other_module_edges.insert(id.clone(), by_target);
        }
    }
    CompilationGraph {
        same_module_deps,
        direct_other_module_edges,
    }
}

/// One compilation's same-module transitive closure, in BFS order.
#[derive(PartialEq, Eq)]
struct OwnModuleClosure {
    distances: FxHashMap<vlie_salsa::CompilationId, u32>,
    ordered: Box<[(vlie_salsa::CompilationId, u32)]>,
}

/// Lazy same-module transitive closure for a single compilation, walking
/// only `same_module_deps` in BFS order.
#[salsa::tracked(returns(ref))]
fn own_module_closure_of<'db>(
    db: &'db dyn Db,
    compilations: vlie_salsa::FileCompilations,
    key: CompilationKey<'db>,
) -> OwnModuleClosure {
    let from = key.id(db);
    let graph = compilation_graph(db, compilations);
    if !graph.same_module_deps.contains_key(from) {
        return OwnModuleClosure {
            distances: FxHashMap::default(),
            ordered: Box::default(),
        };
    }
    let mut distances: FxHashMap<vlie_salsa::CompilationId, u32> = FxHashMap::default();
    let mut ordered: Vec<(vlie_salsa::CompilationId, u32)> = Vec::new();
    let mut queue = std::collections::VecDeque::new();
    distances.insert(from.clone(), 0);
    queue.push_back((from, 0u32));
    while let Some((next, depth)) = queue.pop_front() {
        ordered.push((next.clone(), depth));
        if let Some(deps) = graph.same_module_deps.get(next) {
            for dep in deps {
                #[cfg(test)]
                CLOSURE_EDGE_VISITS.with(|c| c.set(c.get() + 1));
                if !distances.contains_key(dep) {
                    distances.insert(dep.clone(), depth + 1);
                    queue.push_back((dep, depth + 1));
                }
            }
        }
    }
    OwnModuleClosure {
        distances,
        ordered: ordered.into_boxed_slice(),
    }
}

/// The compilations of `from`'s own module that `from` reads, itself included.
pub(crate) fn own_module_closure<'db>(
    db: &'db dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
) -> impl Iterator<Item = &'db vlie_salsa::CompilationId> + use<'db> {
    let key = CompilationKey::new(db, from.clone());
    own_module_closure_of(db, compilations, key)
        .ordered
        .iter()
        .map(|(id, _)| id)
}

/// Whether `from` sees `declaring`, a compilation of another module.
///
/// Where the project model states both modules' edges, `from` sees it only
/// through a classpath edge of its own or of a compilation of its module it
/// reads, so `main` never sees a module only `test` reads. An edge to one
/// of the other module's non-test compilations reads all of them, and an
/// edge to a test compilation, as a test jar is, every test compilation,
/// because the compilations of one kind share an output, as an extra
/// `compile` execution writes into `target/classes`. An edge to a
/// compilation the table doesn't hold reads the whole module.
///
/// A multiplatform module's source sets share no output, so an edge to one
/// reads that set and the sets it refines, and no other target's. An edge to
/// a shared source set is to the module's metadata, which holds each of its
/// shared sets, and reads the ones compiled for every target of the reading
/// source set ([`vlie_salsa::Refinement::covers`]).
///
/// A module whose edges are unknown, which a convention-detected or unsynced
/// module is, sees and is seen by every module, as [`filter_module_visible`]
/// ranks it. Only direct edges count, as that ranking reads only a module's
/// own dependencies.
pub(crate) fn sees_other_module(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
    declaring: &vlie_salsa::CompilationId,
) -> bool {
    visible_other_module_edges(db, compilations, from, declaring)
        .is_none_or(|mut edges| edges.next().is_some())
}

/// Distance through the nearest visible classpath edge from the reader's
/// module. Unknown module edges remain visible without a known distance.
fn other_module_distance(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
    declaring: &vlie_salsa::CompilationId,
) -> Option<u32> {
    let Some(edges) = visible_other_module_edges(db, compilations, from, declaring) else {
        return Some(u32::MAX);
    };
    let refinement = compilations.refinement(db);
    edges
        .map(|(edge, depth)| {
            let refinement_depth = if refinement.refines(edge, declaring) {
                own_module_closure_of(db, compilations, CompilationKey::new(db, edge.clone()))
                    .distances
                    .get(declaring)
                    .copied()
                    .unwrap_or(1)
            } else {
                u32::from(edge != declaring)
            };
            depth.saturating_add(1).saturating_add(refinement_depth)
        })
        .min()
}

/// Visible classpath edges and the depth of the compilation reading them.
/// Unknown module edges give no iterator: visibility is unrestricted.
fn visible_other_module_edges<'a, 'db>(
    db: &'db dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &vlie_salsa::CompilationId,
    declaring: &'a vlie_salsa::CompilationId,
) -> Option<impl Iterator<Item = (&'db vlie_salsa::CompilationId, u32)> + use<'a, 'db>> {
    let table = compilations.compilations(db);
    let stated = |module: &SmolStr| {
        db.module_assignments()
            .is_some_and(|assignments| assignments.dependencies(db).contains_key(module))
    };
    if !table.contains_key(from) || !stated(&from.module) || !stated(&declaring.module) {
        return None;
    }
    let tests = compilations.tests(db);
    let refinement = compilations.refinement(db);
    let graph = compilation_graph(db, compilations);
    let closure = own_module_closure_of(db, compilations, CompilationKey::new(db, from.clone()));
    Some(
        closure
            .ordered
            .iter()
            .flat_map(move |(reader, depth)| {
                graph
                    .direct_other_module_edges
                    .get(reader)
                    .and_then(|by_target| by_target.get(&declaring.module))
                    .into_iter()
                    .flat_map(move |edges| edges.iter().map(move |edge| (reader, edge, *depth)))
            })
            .filter_map(move |(reader, edge, depth)| {
                #[cfg(test)]
                CLOSURE_EDGE_VISITS.with(|c| c.set(c.get() + 1));
                let readable = if edge == declaring
                    || !table.contains_key(edge)
                    || refinement.refines(edge, declaring)
                {
                    true
                } else if tests.contains(edge) != tests.contains(declaring) {
                    false
                } else if !refinement.contains(edge) || !refinement.contains(declaring) {
                    true
                } else {
                    let platform = table.get(reader).map_or_default(|c| c.target_platform);
                    refinement.is_shared(edge)
                        && refinement.is_shared(declaring)
                        && refinement.covers((reader, platform), declaring)
                };
                readable.then_some((edge, depth))
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn compilation_visibility_closures_are_linear_and_lazy() {
        use std::collections::BTreeMap;

        let mut db = TestDb::new();
        let modules_count = 30usize;
        let comps_per_module = 8usize;
        let mut by_file = BTreeMap::new();
        let mut table = BTreeMap::new();
        let mut module_by_file = BTreeMap::new();
        let mut module_deps = BTreeMap::new();
        let mut files = Vec::new();
        let mut total_edges = 0usize;

        let comp_id = |m: usize, c: usize| vlie_salsa::CompilationId {
            module: smol_str::format_smolstr!("m{m}"),
            name: smol_str::format_smolstr!("c{c}"),
        };

        for m in 0..modules_count {
            let mod_name = smol_str::format_smolstr!("m{m}");
            let mut deps_for_module = Vec::new();
            // Each module depends on up to 6 later modules.
            for offset in 1..=6 {
                if m + offset < modules_count {
                    deps_for_module.push(smol_str::format_smolstr!("m{}", m + offset));
                }
            }
            module_deps.insert(mod_name.clone(), deps_for_module);

            for c in 0..comps_per_module {
                let (_, file_id) = db.add_java(&format!("package p{m}; class C_{m}_{c} {{}}"));
                let id = comp_id(m, c);
                by_file.insert(file_id, id.clone());
                module_by_file.insert(file_id, mod_name.clone());
                if c == 0 || c == comps_per_module - 1 {
                    files.push((m, c, file_id));
                }

                let mut depends_on = Vec::new();
                // Same-module chain: c -> c-1 -> ... -> 0.
                if c > 0 {
                    depends_on.push(comp_id(m, c - 1));
                }
                // Cross-module edges from every compilation to the module's cross-module targets.
                for offset in 1..=6 {
                    if m + offset < modules_count {
                        depends_on.push(comp_id(m + offset, 0));
                    }
                }
                total_edges += depends_on.len();
                table.insert(
                    id,
                    vlie_salsa::Compilation {
                        depends_on,
                        ..Default::default()
                    },
                );
            }
        }
        db.seal_workspace();

        let compilations = vlie_salsa::FileCompilations::new(db.db(), by_file, table);
        db.db_mut().set_file_compilations(compilations);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), module_by_file, module_deps);
        db.db_mut().set_module_assignments(assignments);

        let file_of = |m: usize, c: usize| {
            files
                .iter()
                .find(|&&(fm, fc, _)| fm == m && fc == c)
                .unwrap()
                .2
        };

        reset_edge_visit_counters();
        // Query a single cross-module visibility check from (m0, c7) to (m1, c0).
        assert!(compilation_sees(db.db(), file_of(0, 7), file_of(1, 0)));
        let (graph_visits, closure_visits) = edge_visit_counters();

        // Graph build is strictly linear O(V + E).
        assert_eq!(graph_visits, total_edges);
        // Lazy closure only walks m0's own 7 same-module edges plus at most 1 matching
        // cross-module edge to m1 (stops at the first visible edge).
        assert_eq!(
            closure_visits, 8,
            "expected only m0's 7 same-module edges + 1 matching cross-module edge, got {closure_visits}"
        );

        // Subsequent queries reuse memoized compilation_graph and m0's closure.
        reset_edge_visit_counters();
        assert!(compilation_sees(db.db(), file_of(0, 7), file_of(0, 0)));
        assert!(!compilation_sees(db.db(), file_of(0, 7), file_of(10, 0)));
        assert!(compilation_sees(db.db(), file_of(0, 7), file_of(6, 0)));
        let (graph_visits_2, closure_visits_2) = edge_visit_counters();
        assert_eq!(graph_visits_2, 0);
        // Only the single matching cross-module edge to m6 is visited (m10 has no edges from m0).
        assert_eq!(closure_visits_2, 1);

        // Unrelated module m20 still sees its own dependency m25 and not m0.
        assert!(compilation_sees(db.db(), file_of(20, 7), file_of(25, 0)));
        assert!(!compilation_sees(db.db(), file_of(20, 7), file_of(0, 0)));
    }
}
