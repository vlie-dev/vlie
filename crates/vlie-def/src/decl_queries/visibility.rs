// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace module and compilation visibility and ranking.

#[cfg(test)]
use std::cell::Cell;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use super::file_types::indexed_file_types;
use super::{ClassViewKey, class_item_for_fqn};
use crate::queries::item_tree;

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

/// The candidates for one qualified name that a file in `from` sees, best
/// first (ADR-0387): its own module's declaration, then its dependencies' in
/// the order they are listed, then a declaration in a module whose edges are
/// unknown, which every module sees. A file whose own module has unknown
/// edges sees every candidate in index order, because nothing says what it
/// is compiled against. A Kotlin file sees no Kotlin source facade class,
/// which only Java names.
///
/// Where the file's compilation sees an `expect` class and its `actual`, the
/// `actual` alone is a candidate, as both declare one class.
pub fn visible_types<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidates: &[TypeId<'db>],
) -> SmallVec<[TypeId<'db>; 1]> {
    let mut visible = visible_declarations(db, from, candidates);
    if visible.len() > 1 {
        let view = ClassViewKey::of_file(db, from);
        let all: FxHashSet<_> = visible.iter().copied().collect();
        visible.retain(|tid| {
            crate::actuals::actual_in_view(db, view, *tid)
                .is_none_or(|actual| !all.contains(&actual))
        });
    }
    visible
}

/// [`visible_types`] with an `expect` class beside its `actual`.
fn visible_declarations<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidates: &[TypeId<'db>],
) -> SmallVec<[TypeId<'db>; 1]> {
    // A Kotlin source file's facade class is a name only Java sees, as
    // kotlinc resolves no `BoxKt` from Kotlin (SPC-0600).
    let named_by_kotlin: SmallVec<[TypeId<'db>; 1]>;
    let candidates = if is_kotlin_file(db, from) {
        let named: SmallVec<[TypeId<'db>; 1]> = candidates
            .iter()
            .copied()
            .filter(|&tid| !is_kotlin_source_facade(db, tid))
            .collect();
        // An internal class of a module this one is no friend of counts only
        // where nothing else has the name: it then resolves, and what uses it
        // reports the access. The written visibility is an index-level fact:
        // augmentation itself resolves annotation names through this filter.
        let readable: SmallVec<[TypeId<'db>; 1]> = named
            .iter()
            .copied()
            .filter(|&tid| match tid.origin(db) {
                DeclOrigin::Source(owner) => {
                    vlie_salsa::can_read_internal(db, from, owner)
                        || db.lookup_file(owner).is_none_or(|source| {
                            class_item_for_fqn(item_tree(db, source), tid.fqn_ref(db))
                                .is_none_or(|class| class.visibility != crate::Visibility::Internal)
                        })
                }
                _ => true,
            })
            .collect();
        named_by_kotlin = if readable.is_empty() { named } else { readable };
        &named_by_kotlin[..]
    } else {
        candidates
    };
    // ADR-0437: within one module, a file sees only its own compilation's
    // declarations and those of the compilations it depends on, preferring
    // its own file and closer compilations over dependencies (e.g., MR-JAR
    // overlay classes in `compile-java11` over `main`). A file no
    // compilation owns sees as the compilation its class view reads
    // through, so a lookup and a view of one file agree.
    let in_compilation: SmallVec<[TypeId<'db>; 1]>;
    let candidates = match db.file_compilations().and_then(|compilations| {
        Some((
            compilations,
            crate::canonical::compilation_of_file(db, from)?,
        ))
    }) {
        Some((compilations, from_comp)) => {
            let mut ranked: SmallVec<[((u32, u32), TypeId<'db>); 1]> = candidates
                .iter()
                .copied()
                .filter_map(|tid| match tid.origin(db) {
                    DeclOrigin::Source(file) => {
                        let dist = compilation_id_distance(db, compilations, &from_comp, file)?;
                        let file_rank = u32::from(!vlie_salsa::same_declaring_file(db, file, from));
                        Some(((dist, file_rank), tid))
                    }
                    _ => Some(((u32::MAX, 1), tid)),
                })
                .collect();
            if ranked.len() > 1 {
                ranked.sort_by_key(|(rank, _)| *rank);
            }
            in_compilation = ranked.into_iter().map(|(_, tid)| tid).collect();
            &in_compilation[..]
        }
        None => candidates,
    };
    let Some(module) = db
        .module_assignments()
        .and_then(|assignments| assignments.module_of(db, from))
    else {
        return candidates.iter().copied().collect();
    };
    let reader = crate::canonical::compilation_of_file(db, from);
    filter_module_visible(db, &module, reader.as_ref(), candidates)
}

/// Filter and rank `candidates` by the workspace module visibility of `module`
/// (ADR-0387). A file of any module on the source path of `reader`, a
/// compilation of `module`, ranks as the module's own.
pub(super) fn filter_module_visible<'db>(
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

/// Whether `file` is Kotlin source, a script included.
fn is_kotlin_file(db: &dyn Db, file: FileId) -> bool {
    db.lookup_file(file).is_some_and(|sf| {
        matches!(
            sf.language(db),
            vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
        )
    })
}

/// Whether `tid` is the facade class of a Kotlin source file.
fn is_kotlin_source_facade(db: &dyn Db, tid: TypeId<'_>) -> bool {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return false;
    };
    let Some(source) = db.lookup_file(file) else {
        return false;
    };
    if source.language(db) != vlie_salsa::Language::Kotlin {
        return false;
    }
    let [name] = &*tid.fqn_ref(db).class_path else {
        return false;
    };
    // Use the same raw names as the workspace index. Resolving a full type
    // here would re-enter declaration augmentation during annotation lookup.
    let types = indexed_file_types(db, source);
    types.kotlin_facade.as_ref() == Some(name) && !types.classes.contains(name)
}

/// Whether a declaration in `declaring` is visible through the compilation
/// graph from `from`, which sees as the compilation its class view reads
/// through: its own, else its module's `main`. A file with neither sees the
/// entire workspace.
pub fn compilation_sees(db: &dyn Db, from: FileId, declaring: FileId) -> bool {
    let Some(table) = db.file_compilations() else {
        return true;
    };
    let Some(id) = crate::canonical::compilation_of_file(db, from) else {
        return true;
    };
    compilation_id_distance(db, table, &id, declaring).is_some()
}

/// The compilation distance from `from` to the declaring compilation of
/// `declaring`, or `None` when `from` doesn't see it.
pub(crate) fn compilation_distance(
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
pub(super) fn compilation_id_distance(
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
fn compilation_graph(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
) -> CompilationGraph {
    let table = compilations.compilations(db);
    let mut same_module_deps =
        FxHashMap::with_capacity_and_hasher(table.len(), Default::default());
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

/// Interned key identifying a single compilation for lazy closure queries.
#[salsa::interned(debug)]
struct CompilationKey {
    #[returns(ref)]
    id: vlie_salsa::CompilationId,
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
