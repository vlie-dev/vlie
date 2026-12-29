// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa tracked queries for the declaration layer.
//!
//! Implements `workspace_type_index` and `type_decl`, which together provide the
//! package → TypeId lookup backbone consumed by `vlie-resolve`'s `FileImportMap`.

mod file_types;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, JarId, TypeId};

use crate::decl_provider::{ItemLoc, TypeDecl};
use crate::item_tree::Item;
use crate::queries::item_tree;

pub use self::file_types::FileTypes;
use self::file_types::indexed_file_types;

// ── TypeIndex ──────────────────────────────────────────────────────────────────

/// Cross-file package/type lookup table built from all source files in the workspace.
///
/// Keyed by `(package_dot_joined, simple_name)` — both as `SmolStr` for cheap
/// comparison without `PackageName` allocation per lookup.
///
/// Also assigns each indexed `TypeId` a stable (within this revision) `u32`
/// ordinal, recorded in `ordinals`/`by_ordinal`.
///
/// `PartialEq` is the comparison Salsa backdates on: when a rebuild produces an
/// index equal to the previous revision's, dependents are not re-run. It must
/// therefore be a real structural comparison. An earlier version compared only
/// `by_package_name.len()` as a proxy, which was inert while a hand-written
/// `salsa::Update` impl unconditionally forced an update, and would have become
/// a silent correctness bug the moment that impl went away: any edit changing
/// the index's contents without changing its entry count — renaming a type, the
/// common case — would compare equal and skip every downstream query.
///
/// `SalsaValue` marks the index safe to retain across revisions: it owns all its
/// data, and `TypeId<'db>` is an interned handle rather than a reference into
/// storage a later revision could replace.
#[derive(PartialEq, Eq, salsa::SalsaValue)]
pub struct TypeIndex<'db> {
    // SAFETY: the derive's structural check cannot clear this field because
    // `SmolStr` is a foreign type Salsa does not implement `SalsaValue` for,
    // which the orphan rule keeps this crate from doing. The requirement
    // nonetheless holds: `SmolStr` is `'static` and owns its bytes inline or
    // behind its own refcount, so a key produced in an older revision stays
    // valid — including for `PartialEq::eq` — in a newer one. The only
    // database-lifetime data here is `TypeId<'db>`, an interned handle, which
    // the proof below makes the compiler check.
    #[salsa_value(unsafe(prove(SmallVec<[TypeId<'db>; 1]>: salsa::SalsaValue)))]
    by_package_name: FxHashMap<SmolStr, FxHashMap<SmolStr, SmallVec<[TypeId<'db>; 1]>>>,
    // SAFETY: the derive's structural check cannot clear this field because
    // its `SmolStr` keys and names are a foreign type Salsa does not implement
    // `SalsaValue` for, which the orphan rule keeps this crate from doing. A
    // `SmolStr` is `'static` and owns its bytes, and the proof below makes the
    // compiler check the `TypeId<'db>` beside each name.
    #[salsa_value(unsafe(prove(TypeId<'db>: salsa::SalsaValue)))]
    by_package: FxHashMap<SmolStr, Vec<(SmolStr, TypeId<'db>)>>,
    package_prefixes: FxHashSet<SmolStr>,
    pub(super) by_ordinal: Vec<TypeId<'db>>,
    ordinals: FxHashMap<TypeId<'db>, u32>,
}

impl<'db> TypeIndex<'db> {
    /// Returns all `TypeId`s whose package and simple name match the given strings.
    ///
    /// Returns an empty slice when no match is found. Never panics.
    pub fn lookup(&self, package: &str, name: &str) -> &[TypeId<'db>] {
        self.by_package_name
            .get(package)
            .and_then(|names| names.get(name))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// An empty index (returned when no workspace is set).
    pub fn empty() -> Self {
        Self {
            by_package_name: FxHashMap::default(),
            by_package: FxHashMap::default(),
            package_prefixes: FxHashSet::default(),
            by_ordinal: Vec::new(),
            ordinals: FxHashMap::default(),
        }
    }

    /// Returns the `TypeId` assigned to ordinal `index`, or `None` if out of range.
    pub fn type_id_at(&self, index: u32) -> Option<TypeId<'db>> {
        self.by_ordinal.get(index as usize).copied()
    }

    /// Returns the stable ordinal assigned to `type_id`, or `None` if `type_id`
    /// was not produced by this index (e.g. it is a bytecode or error origin).
    pub fn ordinal_of(&self, type_id: TypeId<'db>) -> Option<u32> {
        self.ordinals.get(&type_id).copied()
    }

    /// Returns all `(simple_name, TypeId)` pairs whose package matches `package`.
    pub fn types_in_package(&self, package: &str) -> &[(SmolStr, TypeId<'db>)] {
        self.by_package.get(package).map_or(&[], Vec::as_slice)
    }

    /// Whether any indexed source type lives in `package` or a subpackage.
    pub fn has_package_prefix(&self, package: &str) -> bool {
        self.package_prefixes.contains(package)
    }

    fn insert(&mut self, package: SmolStr, name: SmolStr, type_id: TypeId<'db>) {
        let pkg_entry = self.by_package.entry(package.clone()).or_default();
        if pkg_entry.is_empty() {
            if package.is_empty() {
                self.package_prefixes.insert(SmolStr::new_static(""));
            } else {
                self.package_prefixes.insert(package.clone());
                for (i, &b) in package.as_bytes().iter().enumerate() {
                    if b == b'.' && !self.package_prefixes.contains(&package[..i]) {
                        self.package_prefixes.insert(SmolStr::new(&package[..i]));
                    }
                }
            }
        }
        pkg_entry.push((name.clone(), type_id));
        self.by_package_name
            .entry(package)
            .or_default()
            .entry(name)
            .or_default()
            .push(type_id);
        if !self.ordinals.contains_key(&type_id) {
            let ordinal = self.by_ordinal.len() as u32;
            self.by_ordinal.push(type_id);
            self.ordinals.insert(type_id, ordinal);
        }
    }
}

// ── Queries ────────────────────────────────────────────────────────────────────

/// Build a cross-file type index from all source files registered in the workspace.
///
/// Reads per-file declarations from the archive or the item tree and indexes
/// top-level classes and Kotlin file facades by `(package, simple_name)`.
///
/// Returns an empty `TypeIndex` when no workspace input has been set.
#[salsa::tracked(returns(clone))]
pub fn workspace_type_index(db: &dyn Db) -> Arc<TypeIndex<'_>> {
    let Some(workspace) = db.workspace() else {
        return Arc::new(TypeIndex::empty());
    };

    let files = workspace.files(db).clone();
    let mut index = TypeIndex::empty();

    // A catch-all root can contain fixture copies of real classes. Workspace
    // order spans multiple scans, so index module declarations first, then
    // let the catch-all fill vacant slots. Module assignments from a disk
    // scan identify catch-all files. Gold fixtures can also assign modules,
    // but their assignments have no scanned workspace roots.
    let workspace_modules = db
        .module_assignments()
        .filter(|assignments| !assignments.workspace_roots(db).is_empty())
        .map(|assignments| assignments.by_file(db));
    let is_catch_all_only =
        |file_id: FileId| workspace_modules.is_some_and(|modules| !modules.contains_key(&file_id));

    for pass_catch_all_only in [false, true] {
        for &file_id in files.iter() {
            if is_catch_all_only(file_id) != pass_catch_all_only {
                continue;
            }
            // A refining view of a shared multiplatform file declares
            // nothing of its own.
            if vlie_salsa::declaring_file(db, file_id) != file_id {
                continue;
            }
            let Some(source_file) = db.lookup_file(file_id) else {
                continue;
            };
            let types = indexed_file_types(db, source_file);
            let package_str = &types.package;
            for name in &types.classes {
                if pass_catch_all_only && !index.lookup(package_str, name.as_str()).is_empty() {
                    // A module or an earlier catch-all file owns this slot.
                    continue;
                }
                let fqn = FqName::new(package_str.clone(), Box::new([name.clone()]));
                let origin = DeclOrigin::Source(file_id);
                let type_id = TypeId::new(db, origin, fqn);
                index.insert(package_str.clone(), name.clone(), type_id);
            }
        }
    }

    // A Kotlin file's top-level declarations are a class to Java, its file's
    // facade (SPC-0600), listed once per facade class under its first part.
    // A class of the same name keeps the slot wherever its file sits in the
    // workspace, as kotlinc refuses the clash, so every class is indexed
    // before any facade.
    let facades: Vec<(SmolStr, SmolStr, TypeId<'_>)> = source_facade_classes(db)
        .iter()
        .filter(|class| index.lookup(&class.package, &class.name).is_empty())
        .filter_map(|class| {
            let first = db.lookup_file(*class.files.first()?)?;
            Some((
                class.package.clone(),
                class.name.clone(),
                source_facade(db, first)?,
            ))
        })
        .collect();
    for (package, name, facade) in facades {
        index.insert(package, name, facade);
    }

    // Classpath (JDK / dependency-JAR) types are NOT registered here. A runtime
    // image holds ~30k classes; eagerly interning all of them into every
    // database's index is prohibitively expensive (the index is a per-database
    // Salsa query). They are resolved lazily instead — see `classpath_type_id`
    // and `resolve_type_id`, consulted by name resolution on an index miss.

    Arc::new(index)
}

/// The modules each module sees (ADR-0387): for every module whose edges the
/// project model states, its own module ranked 0, then the modules of its
/// dependency closure, ranked breadth-first in the order the edges are listed.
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
        let all = visible.clone();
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
fn filter_module_visible<'db>(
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
fn compilation_id_distance(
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
        own_module_closure(compilations.compilations(db), from)
            .into_iter()
            .find(|(id, _)| **id == declaring)
            .map(|(_, depth)| depth)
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

/// The compilations of `from`'s own module that `from` reads, itself at
/// depth 0 and each other at its BFS depth along `depends_on`, as javac
/// reads `main` from `test` directly and never through another module.
pub(crate) fn own_module_closure<'t>(
    table: &'t std::collections::BTreeMap<vlie_salsa::CompilationId, vlie_salsa::Compilation>,
    from: &'t vlie_salsa::CompilationId,
) -> Vec<(&'t vlie_salsa::CompilationId, u32)> {
    let mut seen: Vec<(&vlie_salsa::CompilationId, u32)> = Vec::new();
    let mut queue = std::collections::VecDeque::from([(from, 0)]);
    while let Some((next, depth)) = queue.pop_front() {
        if seen.iter().any(|(id, _)| *id == next) {
            continue;
        }
        seen.push((next, depth));
        if let Some(compilation) = table.get(next) {
            for dep in compilation
                .depends_on
                .iter()
                .chain(&compilation.kmp_depends_on)
                .chain(&compilation.friend_compilations)
                .filter(|d| d.module == from.module)
            {
                queue.push_back((dep, depth + 1));
            }
        }
    }
    seen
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
    let table = compilations.compilations(db);
    let refinement = compilations.refinement(db);
    edges
        .map(|(edge, depth)| {
            let refinement_depth = if refinement.refines(edge, declaring) {
                own_module_closure(table, edge)
                    .into_iter()
                    .find_map(|(id, depth)| (id == declaring).then_some(depth))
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
fn visible_other_module_edges<'db>(
    db: &'db dyn Db,
    compilations: vlie_salsa::FileCompilations,
    from: &'db vlie_salsa::CompilationId,
    declaring: &'db vlie_salsa::CompilationId,
) -> Option<impl Iterator<Item = (&'db vlie_salsa::CompilationId, u32)> + 'db> {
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
    let reads = move |reader: &vlie_salsa::CompilationId,
                      platform: vlie_common::TargetPlatform,
                      edge: &vlie_salsa::CompilationId| {
        if edge == declaring || !table.contains_key(edge) || refinement.refines(edge, declaring) {
            return true;
        }
        if tests.contains(edge) != tests.contains(declaring) {
            return false;
        }
        if !refinement.contains(edge) || !refinement.contains(declaring) {
            return true;
        }
        refinement.is_shared(edge)
            && refinement.is_shared(declaring)
            && refinement.covers((reader, platform), declaring)
    };
    Some(
        own_module_closure(table, from)
            .into_iter()
            .flat_map(move |(id, depth)| {
                table.get(id).into_iter().flat_map(move |compilation| {
                    compilation
                        .depends_on
                        .iter()
                        .filter(move |edge| {
                            edge.module == declaring.module
                                && reads(id, compilation.target_platform, edge)
                        })
                        .map(move |edge| (edge, depth))
                })
            }),
    )
}

/// Why javac can't read the class file of `tid` in the compilation of the
/// file `from`, so a use reports `cant.access`, at the file's source level
/// and with its compiling JDK's javac (see
/// [`vlie_stubs::ClassStub::rejected_at`]). `None` for a class it reads.
/// The class file is the copy `from`'s compilation reads (ADR-0571).
pub fn class_file_unreadable(db: &dyn Db, tid: TypeId<'_>, from: FileId) -> Option<SmolStr> {
    type_decl_from(db, from, tid).rejected_at(db, &vlie_salsa::resolve_target_versions(db, from))
}

/// Whether javac takes the class file type `tid`, used from the file `from`,
/// as internal proprietary API (`sun.proprietary`), as
/// `ClassFinder.getSupplementaryFlags` decides. A compilation without the
/// module system, at a source level below 9 with no `--release`, reads the
/// runtime image, and a class of it is proprietary when the compiler's
/// `ct.properties` marks its package so, as `sun.security.jca`; otherwise a
/// JDK class is when its package is one the `jdk.unsupported` module
/// exports, as `sun.misc`. The archive is the one holding the copy `from`'s
/// compilation reads (ADR-0571). A compilation with a `--system`, which
/// reads another JDK's runtime image, a build toolchain's included, marks no
/// class so, because javac's `JRTIndex` covers only its own image
/// (`ClassFinder.getSupplementaryFlags` asks `isInJRT`).
pub fn is_internal_proprietary(db: &dyn Db, tid: TypeId<'_>, from: FileId) -> bool {
    if vlie_salsa::javac_options_of(db, from).system.is_some() {
        return false;
    }
    let Some(copy) = class_copy_from(db, from, tid) else {
        return false;
    };
    let jar_index = copy.jar_index;
    let package = tid.fqn(db).package;
    let from_image = db
        .classpath()
        .and_then(|classpath| {
            classpath
                .jars(db)
                .get(jar_index as usize)
                .map(|entry| entry.path.file_name().is_some_and(|n| n == "modules"))
        })
        .unwrap_or(false);
    let without_modules =
        vlie_salsa::resolve_target_versions(db, from).java < vlie_common::JavaVersion(9);
    if from_image && without_modules {
        return vlie_stubs::jdk_proprietary_packages(db).contains(package.as_str());
    }
    vlie_stubs::jdk_module_descriptors_for_file(db, from)
        .iter()
        .find(|d| d.name == "jdk.unsupported")
        .is_some_and(|d| {
            d.exports
                .iter()
                .any(|e| e.targets.is_empty() && e.package.as_str() == package.as_str())
        })
}

/// The workspace type index as one file sees it (ADR-0387): every lookup
/// returns only the declarations the file's module can see, best first.
pub struct ScopedTypeIndex<'db> {
    db: &'db dyn Db,
    from: FileId,
    index: Arc<TypeIndex<'db>>,
}

impl<'db> ScopedTypeIndex<'db> {
    /// The index as seen from `from`.
    pub fn new(db: &'db dyn Db, from: FileId) -> Self {
        Self {
            db,
            from,
            index: workspace_type_index(db),
        }
    }

    /// The file this view serves.
    pub fn from(&self) -> FileId {
        self.from
    }

    /// The declarations of `package.name` the file sees, best first: the
    /// platform class alone where the file's compilation reads the best one
    /// from another compilation's output (see [`crate::canonical_in_view`]).
    pub fn lookup(&self, package: &str, name: &str) -> SmallVec<[TypeId<'db>; 1]> {
        let visible = visible_types(self.db, self.from, self.index.lookup(package, name));
        if let Some(&first) = visible.first() {
            let view = ClassViewKey::of_file(self.db, self.from);
            let canonical = crate::canonical_in_view(self.db, view, first);
            if canonical != first {
                return SmallVec::from_buf([canonical]);
            }
        }
        visible
    }

    /// Top-level types in the file's source and classpath view, with the
    /// same precedence and release selection as a single type lookup.
    pub fn types_in_package(&self, package: &str) -> Vec<(SmolStr, TypeId<'db>)> {
        let mut names: Vec<SmolStr> = self
            .index
            .types_in_package(package)
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        if let Some(cp) = self.db.classpath() {
            let index = vlie_stubs::classpath_class_index(self.db, cp);
            names.extend(
                index
                    .classes_in_package(package)
                    .into_iter()
                    .filter(|simple| {
                        !simple.contains('$') && !matches!(*simple, "package-info" | "module-info")
                    })
                    .map(SmolStr::new),
            );
        }
        names.sort_unstable();
        names.dedup();
        names
            .into_iter()
            .filter_map(|name| {
                let best = resolve_type_id_from(self.db, self.from, package, &name)?;
                Some((name, best))
            })
            .collect()
    }
}

/// Resolve `(package, simple_name)` as a file in `from` sees it: the workspace
/// source declaration its module can see (see [`visible_types`]), then the
/// classpath — except that a platform class takes precedence over a
/// declaration the file's compilation reads from another compilation's
/// output ([`crate::canonical_in_view`]).
pub fn resolve_type_id_from<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    ScopedTypeIndex::new(db, from)
        .lookup(package, name)
        .first()
        .copied()
        .or_else(|| classpath_type_id_from(db, from, package, name))
}

/// Resolve `(package, simple_name)` as seen through `view`: workspace source
/// declarations visible to `view`'s compilation and module first, then the
/// classpath copy `view` reads (BUG-1012). For [`ClassViewKey::POOL`] this
/// matches [`resolve_type_id`].
pub fn resolve_type_id_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    let Some(comp) = view.compilation(db) else {
        return resolve_type_id(db, package, name);
    };
    let index = workspace_type_index(db);
    let candidates = index.lookup(package, name);
    if !candidates.is_empty() {
        let in_compilation: SmallVec<[TypeId<'db>; 1]>;
        let filtered = match db.file_compilations() {
            Some(compilations) => {
                let mut ranked: SmallVec<[(u32, TypeId<'db>); 1]> = candidates
                    .iter()
                    .copied()
                    .filter_map(|tid| match tid.origin(db) {
                        DeclOrigin::Source(file) => {
                            let dist = compilation_id_distance(db, compilations, comp, file)?;
                            Some((dist, tid))
                        }
                        _ => Some((u32::MAX, tid)),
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
        if let Some(&tid) = filter_module_visible(db, &comp.module, Some(comp), filtered).first() {
            return Some(crate::canonical_in_view(db, view, tid));
        }
    }
    classpath_type_id_in(db, view, package, name)
}

/// [`classpath_type_id`] as `view` reads it: the class's one identity when
/// the view reads a copy of it (ADR-0571), and `None` when every archive
/// holding it is one the view hides. A compilation at `--release N` reads
/// its platform from `ct.sym` at `N`, so that archive alone decides which JDK
/// classes, members and supertypes the view has.
fn classpath_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    let tid = classpath_type_id(db, package, name)?;
    class_copy_in(db, view, tid)?;
    Some(tid)
}

/// Whether a Java import declaration in `from_package` can bring in `tid`, a
/// top-level type or a member type: an on-demand import brings in only the
/// accessible ones (JLS 7.5.2, 7.5.4). An import is no part of a class body,
/// so a protected or package-private type is accessible only from its own
/// package, and a private one never (JLS 6.6.1, 6.6.2).
pub fn is_importable_from(db: &dyn Db, tid: TypeId<'_>, from_package: &str) -> bool {
    is_importable_from_in(db, ClassViewKey::POOL, tid, from_package)
}

/// [`is_importable_from`] reading `tid`'s visibility from the copy `view`
/// selects (ADR-0571).
pub fn is_importable_from_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
    from_package: &str,
) -> bool {
    match type_decl_in(db, view, tid).visibility(db) {
        crate::Visibility::Public => true,
        crate::Visibility::Internal => match tid.origin(db) {
            DeclOrigin::Source(owner) => match (
                view.compilation(db),
                db.file_compilations()
                    .and_then(|t| t.compilation_of(db, owner)),
            ) {
                (Some(from), Some(to)) => vlie_salsa::can_read_internal_from(db, from, &to),
                _ => true,
            },
            DeclOrigin::Bytecode => is_friend_archive(db, view, tid),
            _ => true,
        },
        crate::Visibility::Protected | crate::Visibility::PackagePrivate => {
            tid.fqn(db).package.as_str() == from_package
        }
        crate::Visibility::Private => false,
    }
}

/// [`classpath_type_id`] as a file in `from` sees it: the class's one
/// identity when the file's compilation reads a copy of it (ADR-0571), and
/// `None` when it reads none, because every archive holding it is one the
/// compilation hides. A JDK class the file's own Java release doesn't have,
/// by `ct.sym` at that release, is absent too (ADR-0405).
pub fn classpath_type_id_from<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    let tid = classpath_type_id(db, package, name)?;
    let Some(classpath) = db.classpath() else {
        return Some(tid);
    };
    let copy = class_copy_from(db, from, tid)?;
    let Some(entry) = classpath.jars(db).get(copy.jar_index as usize) else {
        return Some(tid);
    };
    let versions = vlie_salsa::resolve_target_versions(db, from);
    if !versions.java_release {
        return Some(tid);
    }
    let release = u16::from(versions.java.0);
    let served = entry
        .release
        .unwrap_or(vlie_common::JavaVersion::LATEST.0 as u16);
    if release >= served {
        return Some(tid);
    }
    let fqn = if package.is_empty() {
        name.to_string()
    } else {
        format!("{package}.{name}")
    };
    match vlie_stubs::jdk_has_class_at(entry, classpath.jars(db), release, &fqn) {
        Some(false) => None,
        _ => Some(tid),
    }
}

/// One copy of a library class: the classpath position of the archive that
/// holds it and the class file's path there (ADR-0571).
pub type ClassCopy = vlie_stubs::ClassLocation;

/// The archive search order for a compilation or a shared supertype walk
/// (REQ-7912). A shared walk restricts only the archives in its selection.
///
/// javac's `ClassFinder` searches the platform classes, then the class
/// path in order, and takes the first copy. A compilation therefore reads
/// its own platform's copy first and never another compilation's platform,
/// then the archives its classpath lists, in that order, and no other
/// archive, as `main` reads no `test`-scoped jar (ADR-0437) and no archive
/// only another module's build brings (ADR-0702). A compilation whose project
/// model records no classpath has no list to follow, and reads every other
/// archive of the pool next, in the pool's order.
#[derive(Default, Debug, PartialEq, Eq, Hash)]
pub struct ClassView {
    /// One slot per pool archive. Explicit ranks precede unlisted archives,
    /// which keep pool order. Hidden archives never participate in a lookup.
    ranks: Box<[u32]>,
}

impl ClassView {
    /// The highest visible rank puts pool-order ties after every explicit
    /// choice. A lower value would leave fewer ranks for long classpaths.
    const UNRANKED: u32 = u32::MAX - 1;
    /// Reserve the last slot so exclusion cannot collide with a visible
    /// rank. This costs one rank and avoids a separate visibility bitmap.
    const HIDDEN: u32 = u32::MAX;

    /// The copy this view reads among `copies`, given in the pool's order,
    /// or `None` when it hides every one.
    pub fn pick<'a>(&self, copies: impl Iterator<Item = &'a ClassCopy>) -> Option<&'a ClassCopy> {
        copies
            .filter(|copy| !self.hides(copy.jar_index))
            .min_by_key(|copy| (self.search_rank(copy.jar_index), copy.jar_index))
    }

    /// Whether this view never reads the archive at `jar_index`.
    pub fn hides(&self, jar_index: u32) -> bool {
        self.search_rank(jar_index) == Self::HIDDEN
    }

    /// Where this view searches the archive at `jar_index`: its rank when
    /// it reads it before the unlisted ones, and after every ranked archive
    /// otherwise, the unlisted ones among themselves in the pool's order.
    fn search_rank(&self, jar_index: u32) -> u32 {
        self.ranks
            .get(jar_index as usize)
            .copied()
            .unwrap_or(Self::UNRANKED)
    }
}

/// The classpath positions of the archives `key` reads, in the order it
/// searches them, as [`ClassView::pick`] ranks copies: the archives its
/// `--patch-module` names, its platform, then
/// its classpath's order, then the rest of the pool in the pool's order,
/// leaving out the archives it hides. The pool's order for
/// [`ClassViewKey::POOL`].
pub fn archives_in(db: &dyn Db, key: ClassViewKey<'_>) -> Vec<u32> {
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let count = classpath.jars(db).len() as u32;
    let mut order: Vec<u32> = (0..count).collect();
    if let Some(view) = class_view(db, key) {
        order.retain(|index| !view.hides(*index));
        order.sort_by_key(|&index| (view.search_rank(index), index));
    }
    order
}

/// The copy of the class with binary name `binary_name`, `p.Outer$Inner`,
/// that `key` reads, or `None` when no archive it reads holds one.
pub fn class_copy_named(
    db: &dyn Db,
    key: ClassViewKey<'_>,
    binary_name: &str,
) -> Option<ClassCopy> {
    let classpath = db.classpath()?;
    let index = vlie_stubs::classpath_class_index(db, classpath);
    match class_view(db, key) {
        Some(view) => view.pick(index.copies(binary_name)).cloned(),
        None => index.location(binary_name).cloned(),
    }
}

/// Every compilation's [`ClassView`], memoized per revision of the two inputs
/// it reads.
#[derive(Default, PartialEq, Eq, salsa::SalsaValue)]
pub struct ClassViews {
    by_compilation: FxHashMap<vlie_salsa::CompilationId, Arc<ClassView>>,
    kotlin_by_compilation: FxHashMap<vlie_salsa::CompilationId, Arc<ClassView>>,
}

impl ClassViews {
    /// Every compilation's class view in this workspace.
    pub(crate) fn views(&self) -> impl Iterator<Item = &Arc<ClassView>> {
        self.by_compilation
            .values()
            .chain(self.kotlin_by_compilation.values())
    }
}

/// Every compilation's class view (ADR-0571).
#[salsa::tracked(returns(clone))]
pub fn class_views(
    db: &dyn Db,
    compilations: vlie_salsa::FileCompilations,
    classpath: vlie_salsa::ClasspathInput,
) -> Arc<ClassViews> {
    // ct.sym and multi-release dependencies can share a path across views,
    // and a composite metadata archive's source sets share one path.
    type PoolKey<'a> = (&'a std::path::Path, Option<u16>, Option<&'a str>);
    let index: FxHashMap<PoolKey<'_>, u32> = classpath
        .jars(db)
        .iter()
        .enumerate()
        .map(|(i, jar)| {
            (
                (jar.path.as_path(), jar.release, jar.source_set.as_deref()),
                i as u32,
            )
        })
        .collect();
    let platform_index = |platform: Option<&vlie_salsa::PlatformArchive>| {
        let platform = platform?;
        index
            .get(&(platform.path.as_path(), platform.release, None))
            .copied()
    };
    let table = compilations.compilations(db);
    let releases = compilations.jar_releases(db);
    let lookup = |path: &std::path::Path, release: Option<u16>| {
        index
            .get(&(path, release, None))
            .or_else(|| index.get(&(path, None, None)))
            .copied()
    };
    // A composite metadata archive contributes the source sets the
    // compilation sees, most specific first, so an `actual` it sees ranks
    // before its `expect`.
    let positions = |id: &vlie_salsa::CompilationId,
                     compilation: &vlie_salsa::Compilation,
                     archives: &[std::path::PathBuf]|
     -> Vec<u32> {
        let release = releases.get(id).copied();
        let mut positions = Vec::with_capacity(archives.len());
        for path in archives {
            match compilation.kmp_source_sets.get(path) {
                Some(source_sets) => positions.extend(source_sets.iter().filter_map(|set| {
                    index
                        .get(&(path.as_path(), None, Some(set.as_str())))
                        .copied()
                })),
                None => positions.extend(lookup(path, release)),
            }
        }
        positions
    };
    let pool_len = classpath.jars(db).len();
    // Every platform some compilation compiles against: a compilation reads
    // its own alone, as javac and kotlinc each read one JDK's classes (REQ-9985).
    let platforms: FxHashSet<u32> = table
        .values()
        .flat_map(|compilation| {
            [
                platform_index(compilation.platform.as_ref()),
                platform_index(compilation.kotlin_platform.as_ref()),
            ]
        })
        .flatten()
        .collect();
    // Every archive some compilation's `--patch-module` names, which javac
    // reads before the platform for that compilation alone (ADR-0645).
    let patch_positions = |id: &vlie_salsa::CompilationId,
                           compilation: &vlie_salsa::Compilation| {
        compilation
            .patches
            .iter()
            .filter_map(|patch| lookup(patch.path.as_path(), releases.get(id).copied()))
            .collect::<Vec<_>>()
    };
    let patches: FxHashSet<u32> = table
        .iter()
        .flat_map(|(id, compilation)| patch_positions(id, compilation))
        .collect();
    let mut shared: FxHashSet<Arc<ClassView>> = FxHashSet::default();
    let mut build_view = |id: &vlie_salsa::CompilationId,
                          compilation: &vlie_salsa::Compilation,
                          platform: Option<u32>| {
        let mut ranks = vec![ClassView::UNRANKED; pool_len].into_boxed_slice();
        let mut next = 0;
        let own_patches = patch_positions(id, compilation);
        for &patch in &own_patches {
            ranks[patch as usize] = next;
            next += 1;
        }
        for &patch in &patches {
            if ranks[patch as usize] == ClassView::UNRANKED {
                ranks[patch as usize] = ClassView::HIDDEN;
            }
        }
        if let Some(own) = platform {
            for &index in &platforms {
                let slot = &mut ranks[index as usize];
                if index != own {
                    *slot = ClassView::HIDDEN;
                } else if *slot == ClassView::UNRANKED {
                    *slot = next;
                    next += 1;
                }
            }
        }
        if let Some(archives) = compilation.archives.as_deref() {
            for archive in positions(id, compilation, archives) {
                let slot = &mut ranks[archive as usize];
                if *slot == ClassView::UNRANKED {
                    *slot = next;
                    next += 1;
                }
            }
            // A recorded classpath hides unlisted libraries. A build
            // without an explicit platform still reads the default JDK.
            for (i, slot) in ranks.iter_mut().enumerate() {
                if *slot == ClassView::UNRANKED && !platforms.contains(&(i as u32)) {
                    *slot = ClassView::HIDDEN;
                }
            }
        }
        if !compilation.target_platform.uses_jvm() {
            for (rank, jar) in ranks.iter_mut().zip(classpath.jars(db).iter()) {
                if jar.jdk_platform {
                    *rank = ClassView::HIDDEN;
                }
            }
        }
        let view = ClassView { ranks };
        shared.get(&view).cloned().unwrap_or_else(|| {
            let view = Arc::new(view);
            shared.insert(Arc::clone(&view));
            view
        })
    };
    let mut by_compilation = FxHashMap::default();
    let mut kotlin_by_compilation = FxHashMap::default();
    for (id, compilation) in table {
        let java_platform = platform_index(compilation.platform.as_ref());
        by_compilation.insert(id.clone(), build_view(id, compilation, java_platform));
        if compilation.kotlin_platform.is_some()
            && compilation.kotlin_platform != compilation.platform
        {
            let kotlin_platform = platform_index(compilation.kotlin_platform.as_ref());
            kotlin_by_compilation.insert(id.clone(), build_view(id, compilation, kotlin_platform));
        }
    }
    Arc::new(ClassViews {
        by_compilation,
        kotlin_by_compilation,
    })
}

/// A compilation, interned so its view can be a query of its own.
#[salsa::interned(debug)]
struct CompilationKey {
    #[returns(ref)]
    id: vlie_salsa::CompilationId,
}

/// One compilation's class view, a query of its own so that a change to
/// another compilation's classpath backdates here and re-runs no analysis
/// of this compilation's files.
#[salsa::tracked(returns(clone))]
fn compilation_class_view<'db>(
    db: &'db dyn Db,
    compilations: vlie_salsa::FileCompilations,
    classpath: vlie_salsa::ClasspathInput,
    key: CompilationKey<'db>,
    kotlin: bool,
) -> Option<Arc<ClassView>> {
    let views = class_views(db, compilations, classpath);
    let id = key.id(db);
    if kotlin {
        views
            .kotlin_by_compilation
            .get(id)
            .or_else(|| views.by_compilation.get(id))
            .cloned()
    } else {
        views.by_compilation.get(id).cloned()
    }
}

/// Which declaration view a source reader takes (ADR-0679).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum SourceView {
    /// Each source file as its own language declares it, as Kotlin reads
    /// Kotlin.
    Declared,
    /// Kotlin source through its JVM projection (ADR-0417), and library
    /// bytecode without Kotlin-only members, as Java reads it.
    Jvm,
}

/// The library copies a read can distinguish. A shared walk carries no
/// compilation, so unrelated entries on a reader's classpath cannot affect it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
enum LibraryView<'db> {
    Pool,
    Copies(ArchiveSelection<'db>),
    Compilation(CompilationKey<'db>),
    KotlinCompilation(CompilationKey<'db>),
}

/// Which compilation and JDK platform a declaration's view reads.
///
/// Declarations carry this value instead of a bare `CompilationId` so a
/// declaration read by a Kotlin file keeps the compilation's Kotlin platform
/// when it resolves supertypes, bounds, or nested classes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CompilationView {
    /// The compilation whose classpath and visibility apply.
    pub id: vlie_salsa::CompilationId,
    /// Whether this view reads the compilation's Kotlin platform.
    pub kotlin: bool,
}

/// The library copies and Kotlin source declarations a read takes.
///
/// An analysis carries the key of the file it analyzes into every read of a
/// class's shape, its kind, type parameters, supertypes and members, and a
/// memoized query that reads one takes the key as an argument, so it
/// depends on that reader's view alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct ClassViewKey<'db> {
    library: LibraryView<'db>,
    source: SourceView,
    /// The reader is Kotlin, which resolves a member class by its class file
    /// alone. Every other reader also sees one that the enclosing class file
    /// declares and no class file supplies, as javac does. A file's declared
    /// view equals the view of its compilation for its language, which the
    /// override walk compares.
    kotlin: bool,
}

impl<'db> ClassViewKey<'db> {
    /// The pool's first copy of every class, with each source file as its
    /// language declares it.
    pub const POOL: Self = ClassViewKey {
        library: LibraryView::Pool,
        source: SourceView::Declared,
        kotlin: false,
    };

    /// Prefer the named archive's copy, with the rest of the pool available
    /// for declarations that archive does not hold.
    pub fn of_archive(db: &'db dyn Db, archive: u32) -> Option<Self> {
        db.classpath()?.jars(db).get(archive as usize)?;
        let scope = ArchiveSet::new(db, &[archive][..]);
        Some(Self {
            library: LibraryView::Copies(ArchiveSelection::new(db, scope, &[archive][..])),
            source: SourceView::Declared,
            kotlin: false,
        })
    }

    /// The key of the compilation `id`, with each source file as its
    /// language declares it.
    pub fn of_compilation(db: &'db dyn Db, id: vlie_salsa::CompilationId) -> Self {
        ClassViewKey {
            library: LibraryView::Compilation(CompilationKey::new(db, id)),
            source: SourceView::Declared,
            kotlin: false,
        }
    }

    /// The key of the compilation `id` reading its Kotlin platform, with each
    /// source file as its language declares it.
    pub fn of_kotlin_compilation(db: &'db dyn Db, id: vlie_salsa::CompilationId) -> Self {
        ClassViewKey {
            library: LibraryView::KotlinCompilation(CompilationKey::new(db, id)),
            source: SourceView::Declared,
            kotlin: true,
        }
    }

    /// Rebuilds a [`ClassViewKey`] from a stored [`CompilationView`].
    pub fn of_compilation_view(db: &'db dyn Db, view: CompilationView) -> Self {
        let key = CompilationKey::new(db, view.id);
        let library = if view.kotlin {
            LibraryView::KotlinCompilation(key)
        } else {
            LibraryView::Compilation(key)
        };
        ClassViewKey {
            library,
            source: SourceView::Declared,
            kotlin: view.kotlin,
        }
    }

    /// The key a read from `from` takes: its compilation's, else its
    /// module's `main` where that stands for it, else the pool's (see
    /// `compilation_of_file`, which [`visible_types`] shares), and the JVM
    /// view of Kotlin source when `from` is a Java file.
    pub fn of_file(db: &'db dyn Db, from: FileId) -> Self {
        let compilation =
            crate::canonical::compilation_of_file(db, from).map(|id| CompilationKey::new(db, id));
        let language = db.lookup_file(from).map(|file| file.language(db));
        let source = match language {
            Some(vlie_salsa::Language::Java) => SourceView::Jvm,
            _ => SourceView::Declared,
        };
        let kotlin = matches!(
            language,
            Some(vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript)
        );
        let library = match compilation {
            Some(key) if kotlin => LibraryView::KotlinCompilation(key),
            Some(key) => LibraryView::Compilation(key),
            None => LibraryView::Pool,
        };
        // In a workspace with compilations, a file in none of them reads the
        // pool as every other such file does.
        let kotlin = kotlin && (compilation.is_some() || db.file_compilations().is_none());
        ClassViewKey {
            library,
            source,
            kotlin,
        }
    }

    /// The reader's compilation, or `None` for pooled and copy-only walks.
    pub fn compilation(self, db: &'db dyn Db) -> Option<&'db vlie_salsa::CompilationId> {
        match self.library {
            LibraryView::Compilation(key) | LibraryView::KotlinCompilation(key) => Some(key.id(db)),
            LibraryView::Pool | LibraryView::Copies(_) => None,
        }
    }

    /// The reader's compilation and platform selection, or `None` for pooled
    /// and copy-only walks.
    pub fn compilation_view(self, db: &'db dyn Db) -> Option<CompilationView> {
        match self.library {
            LibraryView::Compilation(key) => Some(CompilationView {
                id: key.id(db).clone(),
                kotlin: false,
            }),
            LibraryView::KotlinCompilation(key) => Some(CompilationView {
                id: key.id(db).clone(),
                kotlin: true,
            }),
            LibraryView::Pool | LibraryView::Copies(_) => None,
        }
    }

    /// Whether this key reads the compilation's Kotlin platform.
    pub fn is_kotlin_platform(self) -> bool {
        matches!(self.library, LibraryView::KotlinCompilation(_))
    }

    /// The build target whose platform types and mappings this view uses.
    pub fn target_platform(self, db: &'db dyn Db) -> vlie_common::TargetPlatform {
        db.file_compilations()
            .and_then(|table| {
                table
                    .compilations(db)
                    .get(self.compilation(db)?)
                    .map(|c| c.target_platform)
            })
            .unwrap_or_default()
    }

    /// The source reader's declaration view.
    pub fn source_view(self) -> SourceView {
        self.source
    }

    /// Read the pool's first library copies and keep the Kotlin source view.
    pub fn pooled(self) -> Self {
        Self {
            library: LibraryView::Pool,
            ..self
        }
    }

    /// Keep only the library choices the walk observes, preserving the
    /// caller's Kotlin source view.
    pub fn for_walk(self, db: &'db dyn Db, dependence: ViewDependence<'db>) -> Self {
        // A projected archive key has no compilation for resolving source
        // supertypes through a platform that shadows their declarations.
        if self.compilation(db).is_some() && crate::has_reader_dependent_sources(db) {
            return self;
        }
        match (dependence, self.library) {
            (ViewDependence::None, _) => self.pooled(),
            (ViewDependence::Copies(scope), LibraryView::Compilation(key)) => Self {
                library: archive_selection(db, key, false, scope)
                    .map_or(LibraryView::Pool, LibraryView::Copies),
                ..self
            },
            (ViewDependence::Copies(scope), LibraryView::KotlinCompilation(key)) => Self {
                library: archive_selection(db, key, true, scope)
                    .map_or(LibraryView::Pool, LibraryView::Copies),
                ..self
            },
            (ViewDependence::Copies(_) | ViewDependence::Compilation, _) => self,
        }
    }

    /// The same library copies viewed through the JVM projection of Kotlin source.
    pub fn jvm(self) -> Self {
        Self {
            source: SourceView::Jvm,
            ..self
        }
    }

    /// This key with each source file as its language declares it, and the
    /// same library copies: the view a member [`declared_member`] maps is
    /// read in.
    pub fn declared(self) -> Self {
        Self {
            source: SourceView::Declared,
            ..self
        }
    }
}

/// The item tree holding `file`'s declarations in the view `key` reads
/// (ADR-0417, ADR-0679): the file's own tree in the declared view, and a
/// Kotlin file's JVM projection in the JVM view. Every reader of a source
/// origin's declarations reads them through it.
pub fn declarations_in<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    file: vlie_salsa::SourceFile,
) -> &'db Arc<crate::ItemTree> {
    match key.source {
        SourceView::Jvm if is_kotlin_source(db, file) => {
            &crate::jvm_projection::jvm_projection(db, file).tree
        }
        _ => crate::extensions::source_declarations(db, file),
    }
}

/// Where the declaration at `member_index` of the class at `loc` sits in
/// `file`'s own item tree, when `key` read it there: a projected member's
/// Kotlin declaration in the JVM view, as a function body is lowered from
/// it, and the same place in any other (ADR-0679). A top-level Kotlin
/// function is `(its item, 0)`, as [`source_method_type_param_owner`] names
/// one.
pub fn declared_member_loc(
    db: &dyn Db,
    key: ClassViewKey<'_>,
    file: vlie_salsa::SourceFile,
    loc: &ItemLoc,
    member_index: u32,
) -> (ItemLoc, u32) {
    if key.source != SourceView::Jvm || !is_kotlin_source(db, file) {
        return (loc.clone(), member_index);
    }
    let kotlin = crate::jvm_projection::jvm_projection(db, file).kotlin_decl(loc, member_index);
    (kotlin.loc, kotlin.member_index.unwrap_or(0))
}

/// The declaration a member one view reads stands for, in the declared
/// view (ADR-0679).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DeclaredMember<'db> {
    /// The member at `index` of `owner`, as `owner`'s language declares it.
    /// A Kotlin file facade's member index is its top-level item's.
    Member {
        /// The class declaring it, or the file facade of a top-level
        /// function or property.
        owner: TypeId<'db>,
        /// Its index among the declared view's members of `owner`.
        index: u32,
    },
    /// The class a field kotlinc adds holds: an object's `INSTANCE` field
    /// stands for the object, and a companion's field on its outer class
    /// for the companion.
    Type(TypeId<'db>),
}

/// The declaration in the declared view that the member at `member_index`
/// of `owner`, as `key` reads it, comes from (ADR-0679). It is the member
/// itself unless `key` reads a Kotlin class through its JVM projection:
/// there a getter stands for its property, a setter, a static copy or an
/// overload for the Kotlin member kotlinc made it from, a facade member for
/// its top-level item, and an `INSTANCE` or companion field for its class.
///
/// A member index belongs to the view that produced it, so every reader
/// that compares or shows members across views, as the editor features do
/// with what a Java file resolved, maps them through this one function.
pub fn declared_member<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> DeclaredMember<'db> {
    let same = DeclaredMember::Member {
        owner,
        index: member_index,
    };
    if key.source != SourceView::Jvm {
        return same;
    }
    let Some(file) = kotlin_source_file(db, owner) else {
        return same;
    };
    let projection = crate::jvm_projection::jvm_projection(db, file);
    let Some(loc) = locate_class_path(&projection.tree, &owner.fqn(db).class_path) else {
        return same;
    };
    let kotlin = projection.kotlin_decl(&loc, member_index);
    let tree = crate::extensions::source_declarations(db, file);
    let file_id = file.file_id(db);
    let class_at = |at: &ItemLoc| {
        if *at == loc {
            owner
        } else {
            TypeId::new(
                db,
                DeclOrigin::Source(file_id),
                crate::compute_fqn(file_id, tree, at),
            )
        }
    };
    let Some(index) = kotlin.member_index else {
        // A facade's member comes from a top-level function or property,
        // which the declared view counts as the facade's member at its
        // item's index; an `INSTANCE` field from its object.
        return match tree.items.get(kotlin.loc.top_level as usize) {
            Some(Item::Function(_) | Item::Property(_)) if kotlin.loc.nesting.is_empty() => {
                DeclaredMember::Member {
                    owner,
                    index: kotlin.loc.top_level,
                }
            }
            _ => DeclaredMember::Type(class_at(&kotlin.loc)),
        };
    };
    let member =
        crate::navigate_class_item(tree, &kotlin.loc).and_then(|c| c.members.get(index as usize));
    match member {
        // The field a companion object puts on its outer class.
        Some(crate::MemberItem::Nested(_)) => {
            DeclaredMember::Type(class_at(&kotlin.loc.clone().nested(index)))
        }
        _ => DeclaredMember::Member {
            owner: class_at(&kotlin.loc),
            index,
        },
    }
}

fn is_kotlin_source(db: &dyn Db, file: vlie_salsa::SourceFile) -> bool {
    matches!(
        file.language(db),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
    )
}

/// The Kotlin source file declaring `tid`, when one does.
fn kotlin_source_file(db: &dyn Db, tid: TypeId<'_>) -> Option<vlie_salsa::SourceFile> {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    db.lookup_file(file).filter(|sf| is_kotlin_source(db, *sf))
}

/// The declaration of `tid`, a class Kotlin source declares, as Java reads
/// it: a class of its file's JVM projection (ADR-0417).
#[salsa::tracked(returns(clone))]
fn jvm_type_decl<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<TypeDecl> {
    let Some(source_file) = kotlin_source_file(db, tid) else {
        return type_decl(db, tid);
    };
    let tree = &crate::jvm_projection::jvm_projection(db, source_file).tree;
    match locate_class_path(tree, &tid.fqn(db).class_path) {
        Some(loc) => Arc::new(TypeDecl::projected(
            crate::queries::file_header(db, source_file),
            tree,
            loc,
        )),
        None => Arc::new(TypeDecl::error(0)),
    }
}

/// The class view `key` reads through, or `None` for the pool's first copy
/// of every class.
pub fn class_view(db: &dyn Db, key: ClassViewKey<'_>) -> Option<Arc<ClassView>> {
    match key.library {
        LibraryView::Pool => None,
        LibraryView::Copies(selection) => Some(selection_class_view(db, selection)),
        LibraryView::Compilation(key) => {
            compilation_class_view(db, db.file_compilations()?, db.classpath()?, key, false)
        }
        LibraryView::KotlinCompilation(key) => {
            compilation_class_view(db, db.file_compilations()?, db.classpath()?, key, true)
        }
    }
}

/// Whether a read of `tid`'s own declaration can differ between class
/// views: it is a library class two or more archives hold, or a bytecode
/// class whose supertypes/bounds/permitted subclasses name a type that also
/// has a workspace source declaration (so modules that see that source
/// resolve it to `DeclOrigin::Source` while unrelated modules resolve it to
/// `DeclOrigin::Bytecode`), or a source declaration whose hierarchy or
/// bounds can name a platform class ([`crate::canonical_in_view`]). A memoized
/// read of it takes [`ClassViewKey::POOL`] and is shared by every
/// compilation.
pub fn copies_differ(db: &dyn Db, tid: TypeId<'_>) -> bool {
    class_copies(db, tid).len() > 1
        || bytecode_refs_shadowed_by_workspace(db, tid)
        || (crate::has_reader_dependent_sources(db) && crate::source_refs_depend_on_reader(db, tid))
}

/// Whether `tid` is a bytecode class in a multi-compilation workspace whose
/// supertypes, bounds, or permitted subclasses reference a type name that also
/// exists in `workspace_type_index(db)`.
#[salsa::tracked(returns(copy))]
fn bytecode_refs_shadowed_by_workspace<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if tid.origin(db) != DeclOrigin::Bytecode || db.file_compilations().is_none() {
        return false;
    }
    let index = workspace_type_index(db);
    type_decl(db, tid).references_workspace_type(&index)
        || class_copies(db, tid)
            .iter()
            .skip(1)
            .any(|copy| class_copy_decl_of(db, tid, copy).references_workspace_type(&index))
}

/// A set of classpath positions, in ascending order, interned so a memoized
/// read can take it as an argument.
#[salsa::interned(debug)]
pub struct ArchiveSet {
    #[returns(ref)]
    archives: Box<[u32]>,
}

/// Which parts of the class view determine whether two readers can share
/// a supertype walk (REQ-7912).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum ViewDependence<'db> {
    /// Nothing: every view walks the same supertypes, so one walk under
    /// [`ClassViewKey::pooled`] serves them all.
    None,
    /// The copy a view reads of each library class whose archives hold
    /// copies with different supertypes, from among the archives of the
    /// set: two views that search those archives in the same order and hide
    /// the same ones of them walk the same supertypes.
    Copies(ArchiveSet<'db>),
    /// The compilation itself: a class-file supertype names a type a
    /// workspace source declares too, which each compilation resolves by the
    /// modules it reads.
    Compilation,
}

impl<'db> ViewDependence<'db> {
    /// What a walk that reads both what `self` and what `other` depend on
    /// depends on.
    pub fn join(self, db: &'db dyn Db, other: Self) -> Self {
        match (self, other) {
            (Self::Compilation, _) | (_, Self::Compilation) => Self::Compilation,
            (Self::None, dependence) | (dependence, Self::None) => dependence,
            (Self::Copies(a), Self::Copies(b)) if a == b => self,
            (Self::Copies(a), Self::Copies(b)) => {
                let mut union: Vec<u32> = a
                    .archives(db)
                    .iter()
                    .chain(b.archives(db))
                    .copied()
                    .collect();
                union.sort_unstable();
                union.dedup();
                Self::Copies(ArchiveSet::new(db, union.into_boxed_slice()))
            }
        }
    }
}

/// Whether class-file selection or workspace visibility can change this
/// declaration's hierarchy. Member-only differences do not affect a walk.
#[salsa::tracked(returns(copy))]
pub fn hierarchy_copies_differ<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    if bytecode_refs_shadowed_by_workspace(db, tid) {
        return true;
    }
    let copies = class_copies(db, tid);
    if copies.len() < 2 {
        return false;
    }
    let first = type_decl(db, tid);
    copies
        .iter()
        .skip(1)
        .any(|copy| !first.same_supertype_walk(db, &class_copy_decl_of(db, tid, copy)))
}

/// The part of a view needed for this declaration, before visiting ancestors.
pub fn own_view_dependence<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> ViewDependence<'db> {
    if !hierarchy_copies_differ(db, tid) {
        return ViewDependence::None;
    }
    if bytecode_refs_shadowed_by_workspace(db, tid) {
        return ViewDependence::Compilation;
    }
    let copies = class_copies(db, tid);
    let mut archives: Vec<u32> = copies.iter().map(|copy| copy.jar_index).collect();
    archives.sort_unstable();
    archives.dedup();
    ViewDependence::Copies(ArchiveSet::new(db, archives.into_boxed_slice()))
}

/// The supertypes the copies of the library class `tid` after the pool's
/// first name, which a view reading one of them walks on to; empty for a
/// class one archive holds.
pub fn later_copy_supertypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    let copies = class_copies(db, tid);
    let mut supertypes: Vec<TypeId<'db>> = Vec::new();
    for copy in copies.iter().skip(1) {
        let decl = class_copy_decl_of(db, tid, copy);
        for sup in decl.binary_supertypes(db).iter().flat_map(|s| s.iter()) {
            if !supertypes.contains(&sup) {
                supertypes.push(sup);
            }
        }
    }
    supertypes
}

/// Only archives in `scope` can change this walk. Keeping the scope in
/// the key distinguishes a hidden archive from one outside the selection.
#[salsa::interned(debug)]
struct ArchiveSelection<'db> {
    #[returns(copy)]
    scope: ArchiveSet<'db>,
    #[returns(ref)]
    ordered_visible: Box<[u32]>,
}

/// Project one compilation's classpath onto the archives the walk reads.
/// Unrelated classpath edits can backdate at this boundary.
#[salsa::tracked(returns(copy))]
fn archive_selection<'db>(
    db: &'db dyn Db,
    key: CompilationKey<'db>,
    kotlin: bool,
    scope: ArchiveSet<'db>,
) -> Option<ArchiveSelection<'db>> {
    let view = compilation_class_view(db, db.file_compilations()?, db.classpath()?, key, kotlin)?;
    let mut order: Vec<_> = scope
        .archives(db)
        .iter()
        .copied()
        .filter(|&index| !view.hides(index))
        .collect();
    order.sort_by_key(|&index| (view.search_rank(index), index));
    Some(ArchiveSelection::new(db, scope, order.into_boxed_slice()))
}

/// Share one rank table per selection. Unrelated archives stay readable
/// in pool order, including those past the last slot in the sorted scope.
#[salsa::tracked(returns(clone))]
fn selection_class_view<'db>(db: &'db dyn Db, selection: ArchiveSelection<'db>) -> Arc<ClassView> {
    let scope = selection.scope(db).archives(db);
    let len = scope.last().map_or(0, |&last| last as usize + 1);
    let mut ranks = vec![ClassView::UNRANKED; len].into_boxed_slice();
    for &index in scope {
        ranks[index as usize] = ClassView::HIDDEN;
    }
    for (rank, &index) in (0u32..).zip(selection.ordered_visible(db)) {
        ranks[index as usize] = rank;
    }
    Arc::new(ClassView { ranks })
}

/// The binary name of the library class `tid`, `p.Outer$Inner`.
pub(super) fn binary_name(fqn: &FqName) -> String {
    let path = fqn.class_path.join("$");
    if fqn.package.is_empty() {
        path
    } else {
        format!("{}.{path}", fqn.package)
    }
}

/// Every copy of the library class `tid` the pool holds, in the pool's
/// order; empty for any other type or a class no archive holds.
#[salsa::tracked(returns(clone))]
pub fn class_copies<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Arc<[ClassCopy]> {
    let (DeclOrigin::Bytecode, Some(classpath)) = (tid.origin(db), db.classpath()) else {
        return Arc::from([]);
    };
    let index = vlie_stubs::classpath_class_index(db, classpath);
    index.copies(&binary_name(&tid.fqn(db))).cloned().collect()
}

/// Whether the selected copy of this library class is a Kotlin friend output.
pub fn is_friend_archive<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, tid: TypeId<'db>) -> bool {
    let Some(options) = view
        .compilation(db)
        .and_then(|id| db.file_compilations()?.compilations(db).get(id))
        .and_then(|compilation| compilation.kotlinc.as_ref())
        .filter(|options| !options.friend_paths.is_empty())
    else {
        return false;
    };
    class_copy_in(db, view, tid)
        .and_then(|copy| db.classpath()?.jars(db).get(copy.jar_index as usize))
        .is_some_and(|entry| options.friend_paths.contains(&entry.path))
}

/// The copy of the library class `tid` that `from`'s compilation reads
/// (ADR-0571): the pool's first for a file of no compilation, and `None`
/// when the compilation hides every copy or `tid` is no library class.
pub fn class_copy_from(db: &dyn Db, from: FileId, tid: TypeId<'_>) -> Option<ClassCopy> {
    class_copy_in(db, ClassViewKey::of_file(db, from), tid)
}

/// The copy of the library class `tid` the view `key` reads, as
/// [`class_copy_from`] gives a file's.
pub fn class_copy_in(db: &dyn Db, key: ClassViewKey<'_>, tid: TypeId<'_>) -> Option<ClassCopy> {
    let copies = class_copies(db, tid);
    let first = copies.first()?;
    match class_view(db, key) {
        Some(view) if copies.len() > 1 || view.hides(first.jar_index) => {
            view.pick(copies.iter()).cloned()
        }
        _ => Some(first.clone()),
    }
}

/// The declaration of `tid` as the analysis of file `from` reads it: for a
/// library class, from the copy `from`'s compilation reads (ADR-0571), and
/// for any other type its one declaration. A class whose every copy the
/// compilation hides is read from the pool's first, as a class-file
/// reference to it is resolved by name.
pub fn type_decl_from<'db>(db: &'db dyn Db, from: FileId, tid: TypeId<'db>) -> Arc<TypeDecl> {
    if !copies_differ(db, tid)
        && kotlin_source_file(db, tid).is_none()
        && (!matches!(tid.origin(db), DeclOrigin::Bytecode)
            || vlie_salsa::target_platform_of(db, from).uses_jvm())
    {
        let decl = type_decl(db, tid);
        return if matches!(tid.origin(db), DeclOrigin::Bytecode)
            && db
                .lookup_file(from)
                .is_some_and(|file| file.language(db) == vlie_salsa::Language::Java)
        {
            decl.with_jvm_view()
        } else {
            decl
        };
    }
    type_decl_in(db, ClassViewKey::of_file(db, from), tid)
}

/// The declaration of `tid` as the view `key` reads it (ADR-0620), as
/// [`type_decl_from`] gives a file's.
pub fn type_decl_in<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Arc<TypeDecl> {
    let copies = class_copies(db, tid);
    let base = if key.source == SourceView::Jvm && kotlin_source_file(db, tid).is_some() {
        jvm_type_decl(db, tid)
    } else if copies.len() < 2 {
        type_decl(db, tid)
    } else {
        match class_view(db, key).and_then(|view| view.pick(copies.iter()).cloned()) {
            Some(copy) if copy != copies[0] => class_copy_decl_of(db, tid, &copy),
            _ => type_decl(db, tid),
        }
    };
    let base = match key.source {
        SourceView::Jvm => base.with_jvm_view(),
        SourceView::Declared => base,
    };
    match key.compilation_view(db) {
        Some(_)
            if matches!(
                tid.origin(db),
                DeclOrigin::Source(_) | DeclOrigin::MethodTypeParams { .. }
            ) && !crate::has_reader_dependent_sources(db) =>
        {
            base
        }
        Some(comp) => TypeDecl::with_compilation(&base, comp),
        None => base,
    }
}

/// The language `tid` is written in, read through the compilation `key`
/// names: its source file's for a class, local or anonymous class declared in
/// source, and for a library class Kotlin when the class file carries
/// `@kotlin.Metadata` and Java when it doesn't. `None` for a declaration of
/// neither, such as an error type, a builtin stand-in or a class file no copy
/// of which can be read, so a caller never mistakes an unknown origin for a
/// known one.
pub fn declaring_language<'db>(
    db: &'db dyn Db,
    key: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<vlie_salsa::Language> {
    match tid.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => db.lookup_file(file).map(|sf| sf.language(db)),
        DeclOrigin::Bytecode => {
            let decl = type_decl_in(db, key, tid);
            match decl.kind(db) {
                crate::DeclKind::Error => None,
                _ if decl.is_kotlin_class(db) => Some(vlie_salsa::Language::Kotlin),
                _ => Some(vlie_salsa::Language::Java),
            }
        }
        DeclOrigin::MethodTypeParams { .. }
        | DeclOrigin::BytecodeMethodTypeParams { .. }
        | DeclOrigin::InnerMethodTypeParams { .. }
        | DeclOrigin::Error => None,
    }
}

/// The declaration one copy of the library class `tid` gives.
pub fn class_copy_decl_of<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    copy: &ClassCopy,
) -> Arc<TypeDecl> {
    let Some(jar) = db
        .classpath()
        .and_then(|classpath| jar_id_at(db, classpath, copy.jar_index))
    else {
        return Arc::new(TypeDecl::error(0));
    };
    let path = vlie_salsa::InternedPath::new(db, copy.class_path.clone());
    class_copy_decl(db, tid, jar, path)
}

/// The declaration of the copy of `tid` in archive `jar` at `path`, memoized
/// per copy, so compilations that read the same copy share it.
#[salsa::tracked(returns(clone))]
fn class_copy_decl<'db>(
    db: &'db dyn Db,
    tid: TypeId<'db>,
    jar: JarId<'db>,
    path: vlie_salsa::InternedPath<'db>,
) -> Arc<TypeDecl> {
    let Some(classpath) = db.classpath() else {
        return Arc::new(TypeDecl::error(0));
    };
    let Some(jar_index) = classpath
        .jars(db)
        .iter()
        .position(|entry| entry.jar_id(db) == jar)
    else {
        return Arc::new(TypeDecl::error(0));
    };
    match vlie_stubs::lookup_class_stub(db, jar, path).filter(|stub| !stub.parse_failed()) {
        Some(stub) => Arc::new(TypeDecl::bytecode(
            stub,
            tid.origin(db),
            ClassCopy {
                jar_index: jar_index as u32,
                class_path: path.path(db),
            },
        )),
        None => Arc::new(TypeDecl::error(0)),
    }
}

/// Resolve `(package, simple_name)` to a `TypeId`, consulting workspace **source**
/// types first (via [`workspace_type_index`]) and then the **classpath** (JDK /
/// dependency JARs) lazily.
///
/// This is the single resolution entry point that keeps `workspace_type_index`
/// cheap (source-only) while still resolving stdlib and dependency types on
/// demand: only the handful of classpath types a given file actually names are
/// ever interned.
pub fn resolve_type_id<'db>(db: &'db dyn Db, package: &str, name: &str) -> Option<TypeId<'db>> {
    if let Some(tid) = workspace_type_index(db).lookup(package, name).first() {
        return Some(*tid);
    }
    classpath_type_id(db, package, name)
}

/// Whether a type is declared directly in `package`, in workspace source or on
/// the classpath, never counting a subpackage's. This is the package javac
/// finds to exist when it attributes a qualified type name before loading any
/// subpackage of it, as in a module declaration's directives: javac marks a
/// package as existing once it includes a class file or source of the
/// package, and only then its enclosing packages (`ClassFinder.includeClassFile`).
pub fn package_declares_types(db: &dyn Db, package: &str) -> bool {
    if !workspace_type_index(db)
        .types_in_package(package)
        .is_empty()
    {
        return true;
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    !vlie_stubs::classpath_class_index(db, classpath)
        .classes_in_package(package)
        .is_empty()
}

/// Whether `package` physically exists — some type is declared in it or in a
/// subpackage, in workspace **source** or on the **classpath** (JDK / dependency
/// JARs). The default (empty) package always exists. This is the fact
/// `import p.*` (J03002) and static-import-target classification (J03006) need to
/// distinguish a real but empty-on-demand package from a misspelled one.
pub fn package_exists(db: &dyn Db, package: &str) -> bool {
    if package.is_empty() {
        return true;
    }
    if workspace_type_index(db).has_package_prefix(package) {
        return true;
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    // One hash lookup in the merged classpath map. The per-archive form scanned
    // every FQN of every archive — `JarClassIndex::has_package` is a linear walk
    // of its key set — once per archive, for every package ever asked about.
    vlie_stubs::classpath_class_index(db, classpath).has_package(package)
}

/// Mint (or re-intern) the `TypeId` for a classpath class named `package.name`,
/// scanning the registered JAR/jimage indexes. Returns `None` when no classpath
/// is set or the class is absent. `TypeId::new` is interned, so repeated calls
/// for the same class return the same id, whichever archives hold it
/// (ADR-0571).
pub fn classpath_type_id<'db>(db: &'db dyn Db, package: &str, name: &str) -> Option<TypeId<'db>> {
    let classpath = db.classpath()?;
    let fqn_str = if package.is_empty() {
        name.to_string()
    } else {
        format!("{package}.{name}")
    };
    let index = vlie_stubs::classpath_class_index(db, classpath);
    index.location(&fqn_str)?;
    let fqn = FqName::new(SmolStr::new(package), Box::new([SmolStr::new(name)]));
    Some(TypeId::new(db, DeclOrigin::Bytecode, fqn))
}

/// First public static declaration of `name` on a Kotlin facade or package part.
pub fn classpath_package_member<'db>(
    db: &'db dyn Db,
    package: &str,
    name: &str,
) -> Option<(TypeId<'db>, u32)> {
    classpath_package_members(db, ClassViewKey::POOL, package, name).next()
}

/// All public facade overloads, in classpath order, for receiver-sensitive
/// Kotlin lookup, including those the reader's Kotlin API version hides:
/// import existence is independent of that version, and a use of the name
/// filters by
/// [`DeclProvider::member_kotlin_api_availability`](crate::DeclProvider::member_kotlin_api_availability).
pub fn classpath_package_members<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    name: &str,
) -> impl Iterator<Item = (TypeId<'db>, u32)> + use<'db> {
    // Avoid interning arbitrary receiver text and creating a facade memo for
    // a name that no archive can declare as a Kotlin package.
    let members: &[(Box<str>, TypeId<'db>, u32)] = if db.classpath().is_some_and(|classpath| {
        vlie_stubs::classpath_class_index(db, classpath).may_have_kotlin_facades(package)
    }) {
        classpath_facade_members(db, vlie_salsa::Name::new(db, SmolStr::new(package)), view)
    } else {
        &[]
    };
    let start = members.partition_point(|(member, ..)| &**member < name);
    let rest = &members[start..];
    let count = rest.partition_point(|(member, ..)| &**member == name);
    rest[..count].iter().map(|(_, tid, index)| (*tid, *index))
}

/// Package membership can backdate independently of a change to an unrelated archive.
#[salsa::tracked(returns(ref))]
fn classpath_kotlin_facades<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
) -> Box<[SmolStr]> {
    let Some(classpath) = db.classpath() else {
        return Box::default();
    };
    let index = vlie_stubs::classpath_class_index(db, classpath);
    index
        .kotlin_facade_candidates(&package.text(db))
        .into_iter()
        .map(SmolStr::new)
        .collect()
}

/// The Kotlin file facades and multi-file parts `package` holds on the
/// classpath that `view` reads, in classpath order. Multi-file facade
/// dispatchers (`@Metadata(k = 4)`) repeat their parts' JVM static methods
/// without Kotlin member metadata, so the parts (`k = 5`) supply the
/// declarations while `const val` backing fields on the dispatcher are
/// resolved via `KotlinClassInfo::multifile_facade`.
pub(crate) fn classpath_facades<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
    view: ClassViewKey<'db>,
) -> impl Iterator<Item = TypeId<'db>> + use<'db> {
    classpath_kotlin_facades(db, package)
        .iter()
        .filter_map(move |fqn| {
            let (jvm_package, simple) = fqn.rsplit_once('.').unwrap_or(("", fqn.as_str()));
            let tid = classpath_type_id(db, jvm_package, simple)?;
            class_copy_in(db, view, tid)?;
            let decl = type_decl_in(db, view, tid);
            (decl.is_kotlin_file_facade(db) && !decl.is_kotlin_multifile_facade(db)).then_some(tid)
        })
}

/// The public static members of the Kotlin file facades `package` holds on
/// the classpath, stably sorted by Kotlin name to keep overloads in
/// declaration order.
///
/// Built once per package and compilation view, with binary search by name.
/// The candidates are the classes the archives' `.kotlin_module` files name
/// for the package, and the package's classes in archives without one, so
/// a library with a module file costs no read of its other classes. A
/// class the index lists but no type id resolves is skipped, and the
/// facades after it in the package stay.
#[salsa::tracked(returns(ref))]
fn classpath_facade_members<'db>(
    db: &'db dyn Db,
    package: vlie_salsa::Name<'db>,
    view: ClassViewKey<'db>,
) -> Box<[(Box<str>, TypeId<'db>, u32)]> {
    let mut members = Vec::new();
    for tid in classpath_facades(db, package, view) {
        let decl = type_decl_in(db, view, tid);
        for m in decl.members(db).iter() {
            if (m.visibility == crate::Visibility::Public
                || (m.visibility == crate::Visibility::Internal
                    && is_friend_archive(db, view, tid)))
                && m.modifiers.contains(crate::Modifiers::STATIC)
            {
                // Kotlin code names a function as its source does, whatever
                // JVM name `@JvmName` gives it: `sum` and not `sumOfInt`.
                let name = decl
                    .kotlin_member(m.member_index)
                    .and_then(|member| member.function())
                    .map_or(m.name.as_str(), |function| function.name.as_str());
                members.push((Box::<str>::from(name), tid, m.member_index));
            }
        }
    }
    // A stable sort keeps the first facade's member first among equal names.
    members.sort_by(|a, b| a.0.cmp(&b.0));
    members.into_boxed_slice()
}

/// Whether javac, completing the classpath class `tid` for the file `from`,
/// finds no class file it can load — the fact `CannotAccessClassFile`
/// (J04005) needs. The copy the file's compilation reads is **present but
/// unloadable** (unreadable, corrupt or truncated), or `tid` is a member class
/// that a Java reader sees declared and **no copy** supplies. A compilation
/// reads its own copy of a class, such as the base or a `META-INF/versions/N`
/// entry of a multi-release archive (ADR-0571), so only that copy decides.
/// Returns `false` when no classpath is set or the copy loads cleanly.
pub fn classpath_class_unloadable(db: &dyn Db, from: FileId, tid: TypeId<'_>) -> bool {
    let Some(classpath) = db.classpath() else {
        return false;
    };
    let Some(copy) = class_copy_from(db, from, tid) else {
        return is_unsupplied_member_class(db, ClassViewKey::of_file(db, from), tid);
    };
    let Some(jar_id) = jar_id_at(db, classpath, copy.jar_index) else {
        return false;
    };
    // The class is indexed on the classpath. An absent stub or a stub that
    // records a parse failure means the indexed class cannot be loaded.
    // `lookup_class_stub` is
    // salsa-memoized and disk-cached, so the common (loadable) case is not
    // re-parsed on every import.
    let interned = vlie_salsa::InternedPath::new(db, copy.class_path);
    vlie_stubs::lookup_class_stub(db, jar_id, interned).is_none_or(|stub| stub.parse_failed())
}

/// Whether `tid`, of which the view reads no copy, is a member class that the
/// class file enclosing it declares.
fn is_unsupplied_member_class(db: &dyn Db, view: ClassViewKey<'_>, tid: TypeId<'_>) -> bool {
    if !matches!(tid.origin(db), DeclOrigin::Bytecode) {
        return false;
    }
    let fqn = tid.fqn(db);
    let Some((name, enclosing)) = fqn.class_path.split_last() else {
        return false;
    };
    if enclosing.is_empty() {
        return false;
    }
    let parent = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::new(fqn.package, enclosing.into()),
    );
    declares_member_class(db, view, parent, name)
}

/// Whether the class file of `parent` a Java reader's view reads declares a
/// member class `name`. kotlinc resolves a member class by its class file
/// alone, so no other reader sees one that is only declared.
fn declares_member_class(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    parent: TypeId<'_>,
    name: &str,
) -> bool {
    !view.kotlin
        && class_copy_in(db, view, parent)
            .and_then(|copy| bytecode_class_stub(db, copy.jar_index, &copy.class_path))
            .is_some_and(|stub| stub.member_classes.iter().any(|member| member == name))
}

/// The `JarId` for the archive at `jar_index` on `classpath`.
///
/// The merged index names an archive by its classpath position; a stub read
/// needs the interned identity. Re-minting it here keeps the merged map free of
/// database-lifetime handles, so it stays a plain derived value.
fn jar_id_at<'db>(
    db: &'db dyn Db,
    classpath: vlie_salsa::ClasspathInput,
    jar_index: u32,
) -> Option<JarId<'db>> {
    Some(classpath.jars(db).get(jar_index as usize)?.jar_id(db))
}

/// Whether the copy of the classpath class `tid` the file `from` reads
/// declares a superclass or an interface naming a transitive dependency type
/// absent everywhere (source and classpath) — the fact
/// `MissingDependencyClass` (K06014) needs. Returns the first such missing
/// dependency's dotted FQN (superclass checked before interfaces, in
/// declaration order), or `None` when no classpath is set, `from` reads no
/// copy, the copy is corrupt, or every declared supertype resolves.
///
/// Checks only the class's own **immediate** supertypes — one hop into the
/// bytecode dependency graph. A deeper transitive gap (a supertype-of-a-
/// supertype) has no source-file span to attach a diagnostic to and is left
/// unflagged; it still surfaces indirectly once something in the workspace
/// references that deeper type directly.
pub fn classpath_class_missing_dependency(
    db: &dyn Db,
    from: FileId,
    tid: TypeId<'_>,
) -> Option<SmolStr> {
    let copy = class_copy_from(db, from, tid)?;
    let stub = bytecode_class_stub(db, copy.jar_index, &copy.class_path)?;
    stub.superclass
        .iter()
        .chain(stub.interfaces.iter())
        .find_map(|type_ref| {
            let vlie_stubs::TypeRef::Single(dep_fqn) = type_ref else {
                return None;
            };
            let (dep_package, dep_name) = crate::decl_provider::split_stub_fqn(dep_fqn);
            if resolve_type_id(db, dep_package, dep_name).is_some() {
                None
            } else {
                Some(dep_fqn.clone())
            }
        })
}

/// Resolve a `TypeId` back to the declaration it names.
///
/// For `DeclOrigin::Source`, re-walks the owning file's `item_tree` to locate
/// the `ClassItem` matching the FQN's simple name, then returns a
/// `TypeDecl::source(...)` for it.
///
/// For `DeclOrigin::Bytecode`, loads the `ClassStub` from the classpath JAR and
/// returns a `TypeDecl` backed by `BytecodeTypeDecl`.
///
/// For any other unrecognized origin, returns `TypeDecl::error(0)`.
/// The stub of the classfile at `class_path` in the classpath's
/// `jar_index`-th jar, if the classpath has it.
fn bytecode_class_stub(
    db: &dyn Db,
    jar_index: u32,
    class_path: &SmolStr,
) -> Option<Arc<vlie_stubs::ClassStub>> {
    let classpath = db.classpath()?;
    let jars = classpath.jars(db);
    let jar_id = jars.get(jar_index as usize)?.jar_id(db);
    let interned_path = vlie_salsa::InternedPath::new(db, SmolStr::clone(class_path));
    vlie_stubs::lookup_class_stub(db, jar_id, interned_path).filter(|stub| !stub.parse_failed())
}

/// The owner of the type parameters of the method, constructor, or property
/// at `member_index` of `class`, as the analysis of file `from` lists
/// `class`'s members — the `TypeId` every `TypeKind::TypeParam` standing for
/// one of them carries (`SPC-0580`, "Owners of method type parameters").
///
/// Location-keyed, so [`type_decl`] reads the declaration's bounds: a source
/// declaration's owner is `DeclOrigin::MethodTypeParams` and a classfile
/// declaration's is `DeclOrigin::BytecodeMethodTypeParams` on the archive
/// copy `from`'s compilation reads. Validates the member slot and kind in
/// `class`'s declaration view and derives the owner's canonical name from
/// the underlying source or bytecode declaration (mapping Kotlin JVM-projected
/// `@JvmName` methods and property accessors back to their Kotlin source
/// declaration name). Returns `None` when the class or member slot is missing
/// or is not a method, constructor, or property, or when `class` is a
/// body-local or anonymous class (which callers above `vlie-def` validate via
/// HIR and construct with [`inner_method_type_param_owner`]).
pub fn method_type_param_owner<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    method_type_param_owner_in_view(db, ClassViewKey::of_file(db, from), class, member_index)
}

/// The method, constructor, or property type-parameter owner in a declaration
/// view, including when the reader has no source file of its own. Validates
/// the slot and member kind and derives the canonical declaration name,
/// returning `None` when `class` or `member_index` cannot be validated in
/// `view`.
pub fn method_type_param_owner_in_view<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    member_index: u32,
) -> Option<TypeId<'db>> {
    fn member_owner_name(member: &crate::MemberItem) -> Option<&str> {
        match member {
            crate::MemberItem::Method(m) => Some(m.name.as_str()),
            crate::MemberItem::Constructor(_) => Some(crate::CONSTRUCTOR_NAME),
            crate::MemberItem::Property(p) => Some(p.name.as_str()),
            _ => None,
        }
    }
    fn top_level_owner_name(item: &Item) -> Option<&str> {
        match item {
            Item::Function(f) => Some(f.name.as_str()),
            Item::Property(p) => Some(p.name.as_str()),
            _ => None,
        }
    }
    let (origin, canonical_name): (DeclOrigin, SmolStr) = match class.origin(db) {
        DeclOrigin::Source(file) => {
            let sf = db.lookup_file(file)?;
            let class_path = &class.fqn(db).class_path;
            let view_tree = declarations_in(db, view, sf);
            match locate_class_path(view_tree, class_path) {
                Some(loc) => {
                    let view_member = crate::class_member(view_tree, &loc, member_index)?;
                    let view_name = member_owner_name(view_member)?;
                    // A projected Kotlin member's type parameters belong to
                    // the underlying Kotlin declaration, using its Kotlin
                    // location and canonical source name.
                    if view.source == SourceView::Jvm && is_kotlin_source(db, sf) {
                        let kotlin = crate::jvm_projection::jvm_projection(db, sf)
                            .kotlin_decl(&loc, member_index);
                        let source_tree = crate::extensions::source_declarations(db, sf);
                        match kotlin.member_index {
                            Some(index) => {
                                let source_member =
                                    crate::class_member(source_tree, &kotlin.loc, index)?;
                                let name = SmolStr::new(member_owner_name(source_member)?);
                                (
                                    DeclOrigin::MethodTypeParams {
                                        file,
                                        top_level: kotlin.loc.top_level,
                                        nesting: kotlin.loc.nesting,
                                        member_index: index,
                                    },
                                    name,
                                )
                            }
                            // A top-level function or property, as member 0 of
                            // its top-level item.
                            None => {
                                let source_item =
                                    source_tree.items.get(kotlin.loc.top_level as usize)?;
                                let name = SmolStr::new(top_level_owner_name(source_item)?);
                                (
                                    DeclOrigin::MethodTypeParams {
                                        file,
                                        top_level: kotlin.loc.top_level,
                                        nesting: kotlin.loc.nesting,
                                        member_index: 0,
                                    },
                                    name,
                                )
                            }
                        }
                    } else {
                        (
                            DeclOrigin::MethodTypeParams {
                                file,
                                top_level: loc.top_level,
                                nesting: loc.nesting,
                                member_index,
                            },
                            SmolStr::new(view_name),
                        )
                    }
                }
                // A Kotlin file facade in the declared view numbers its
                // members by top-level item index; each top-level function or
                // property uses `(ItemLoc::top_level(member_index), 0)`.
                None if matches!(
                    &class_path[..],
                    [name] if source_facade_name(db, sf).as_ref() == Some(name)
                ) =>
                {
                    let source_item = view_tree.items.get(member_index as usize)?;
                    let name = SmolStr::new(top_level_owner_name(source_item)?);
                    (
                        DeclOrigin::MethodTypeParams {
                            file,
                            top_level: member_index,
                            nesting: Default::default(),
                            member_index: 0,
                        },
                        name,
                    )
                }
                None => return None,
            }
        }
        DeclOrigin::Bytecode => {
            let copy = class_copy_in(db, view, class)
                .or_else(|| class_copies(db, class).first().cloned())?;
            let stub = bytecode_class_stub(db, copy.jar_index, &copy.class_path)?;
            let member = stub.members.get(member_index as usize)?;
            let name = match member.kind {
                vlie_stubs::MemberKind::Method { .. } | vlie_stubs::MemberKind::Property { .. } => {
                    member.name.clone()
                }
                vlie_stubs::MemberKind::Constructor { .. } => {
                    SmolStr::new_static(crate::CONSTRUCTOR_NAME)
                }
                vlie_stubs::MemberKind::Field { .. } | vlie_stubs::MemberKind::EnumConstant => {
                    return None;
                }
            };
            (
                DeclOrigin::BytecodeMethodTypeParams {
                    jar_index: copy.jar_index,
                    class_path: copy.class_path,
                    member_index,
                },
                name,
            )
        }
        _ => return None,
    };
    Some(TypeId::new(
        db,
        origin,
        FqName::from_segments("<method-type-param>", &[canonical_name.as_str()]),
    ))
}

/// Build the `DeclOrigin::InnerMethodTypeParams` owner for a validated member
/// of a local or anonymous class. Returns `None` if `class` is not a
/// `DeclOrigin::Local` or `DeclOrigin::Anonymous` type or `canonical_name` is
/// empty. Callers above `vlie-def` validate `member_index` against HIR before
/// invoking this constructor.
pub fn inner_method_type_param_owner<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    member_index: u32,
    canonical_name: &str,
) -> Option<TypeId<'db>> {
    if canonical_name.is_empty() {
        return None;
    }
    let origin = match class.origin(db) {
        origin @ (DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }) => {
            DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(origin),
                member_index,
            }
        }
        _ => return None,
    };
    Some(TypeId::new(
        db,
        origin,
        FqName::from_segments("<method-type-param>", &[canonical_name]),
    ))
}

/// [`method_type_param_owner`] for a source function known by location: a
/// method at `member_index` of the class at `loc`, or — with `loc` a
/// top-level item and `member_index` 0 — a top-level function.
pub fn source_method_type_param_owner<'db>(
    db: &'db dyn Db,
    file: FileId,
    loc: &ItemLoc,
    member_index: u32,
    method_name: &str,
) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file,
            top_level: loc.top_level,
            nesting: loc.nesting.clone(),
            member_index,
        },
        FqName::from_segments("<method-type-param>", &[method_name]),
    )
}

/// The source file declaring `type_id` when it is an auxiliary class: a
/// top-level Java class whose name isn't its file's, which javac's
/// `auxiliaryclass` lint asks no other file to use, because a compiler
/// looking for the class by name can't find its file.
pub fn auxiliary_class_file(db: &dyn Db, type_id: TypeId<'_>) -> Option<FileId> {
    let DeclOrigin::Source(file) = type_id.origin(db) else {
        return None;
    };
    let fqn = type_id.fqn(db);
    let [name] = &fqn.class_path[..] else {
        return None;
    };
    let source = db.lookup_file(file)?;
    let path = source.path(db);
    let file_name = path.rsplit(['/', '\\']).next()?;
    let stem = file_name.strip_suffix(".java")?;
    (stem != name.as_str()).then_some(file)
}

#[salsa::tracked(returns(clone))]
pub fn type_decl<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> Arc<TypeDecl> {
    let origin = type_id.origin(db);

    // A Kotlin builtin type no library declares has the declaration Vlie
    // models, so its subtype chain resolves without a standard library.
    if matches!(origin, DeclOrigin::Error)
        && let Some(builtin) = crate::decl_provider::builtin_of(type_id.fqn_ref(db))
    {
        return Arc::new(TypeDecl::kotlin_builtin(builtin));
    }

    // A library class without a file that looks: the pool's first copy
    // (ADR-0571); `type_decl_from` reads the looking compilation's.
    if let DeclOrigin::Bytecode = origin {
        return match class_copies(db, type_id).first() {
            Some(copy) => class_copy_decl_of(db, type_id, copy),
            None => Arc::new(TypeDecl::error(0)),
        };
    }

    // A classfile method's own type parameters: their declaration is the
    // method's generic signature in the stub of the copy that listed it.
    if let DeclOrigin::BytecodeMethodTypeParams {
        jar_index,
        ref class_path,
        member_index,
    } = origin
    {
        return match bytecode_class_stub(db, jar_index, class_path) {
            Some(stub) => Arc::new(TypeDecl::bytecode_method_type_params(
                stub,
                ClassCopy {
                    jar_index,
                    class_path: class_path.clone(),
                },
                member_index,
                origin.clone(),
            )),
            None => Arc::new(TypeDecl::error(0)),
        };
    }

    // A function's own type parameters: their declaration is the function in
    // its file's item tree (`MethodTypeParamsDecl`).
    if let DeclOrigin::MethodTypeParams {
        file,
        top_level,
        ref nesting,
        member_index,
    } = origin
    {
        let Some(source_file) = db.lookup_file(file) else {
            return Arc::new(TypeDecl::error(0));
        };
        // A plugin's generic method, `builder()`, indexes the extended tree.
        let tree = crate::extensions::source_declarations(db, source_file);
        let loc = ItemLoc {
            top_level,
            nesting: nesting.clone(),
        };
        return Arc::new(TypeDecl::method_type_params(
            crate::queries::file_header(db, source_file),
            tree,
            &loc,
            member_index,
            origin.clone(),
        ));
    }

    let DeclOrigin::Source(file_id) = origin else {
        return Arc::new(TypeDecl::error(0));
    };

    let Some(source_file) = db.lookup_file(file_id) else {
        return Arc::new(TypeDecl::error(0));
    };

    let tree = crate::extensions::source_declarations(db, source_file);
    let fqn = type_id.fqn(db);

    match locate_class_path(tree, &fqn.class_path) {
        Some(loc) => Arc::new(TypeDecl::source(
            crate::queries::file_header(db, source_file),
            tree,
            loc,
        )),
        None if matches!(&fqn.class_path[..], [name] if source_facade_name(db, source_file).as_ref() == Some(name)) => {
            Arc::new(TypeDecl::source_facade(file_id, tree, fqn))
        }
        None => Arc::new(TypeDecl::error(0)),
    }
}

/// The name of the facade class a Kotlin source file's top-level functions
/// and properties compile into, `BoxKt` for `Box.kt` or the name
/// `@file:JvmName` gives, or `None` for a Java file or a Kotlin file without
/// top-level members (SPC-0600, REQ-9913).
pub fn source_facade_name(db: &dyn Db, file: vlie_salsa::SourceFile) -> Option<SmolStr> {
    if !matches!(file.language(db), vlie_salsa::Language::Kotlin) {
        return None;
    }
    indexed_file_types(db, file).kotlin_facade.clone()
}

/// One facade class Java sees, with the Kotlin source files kotlinc compiles
/// into it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceFacadeClass {
    package: SmolStr,
    name: SmolStr,
    /// The build module of its files, `None` where it isn't known.
    module: Option<SmolStr>,
    /// Its parts, one file, or every file of a multi-file class, in path
    /// order.
    files: Box<[FileId]>,
}

/// The facade classes of the workspace's Kotlin files. The files of one
/// module whose facades share a package and a name are one class, as kotlinc
/// merges the files of a `@file:JvmMultifileClass` (and refuses two files
/// that clash without one). Sorted by package, name, module and path, so no
/// lookup depends on the order the workspace lists its files in.
#[salsa::tracked(returns(clone))]
fn source_facade_classes(db: &dyn Db) -> Arc<[SourceFacadeClass]> {
    let Some(workspace) = db.workspace() else {
        return Arc::from([]);
    };
    let assignments = db.module_assignments();
    let mut parts: Vec<_> = workspace
        .files(db)
        .iter()
        .filter(|&&file| vlie_salsa::declaring_file(db, file) == file)
        .filter_map(|&file| {
            let source = db.lookup_file(file)?;
            let fqn = source_facade(db, source)?.fqn(db);
            let module = assignments.and_then(|a| a.module_of(db, file));
            Some((
                fqn.package.clone(),
                fqn.class_path.first()?.clone(),
                module,
                db.file_compilations()
                    .and_then(|t| t.compilation_of(db, file))
                    .map(|id| id.name),
                item_tree(db, source)
                    .file_annotations
                    .iter()
                    .any(|a| a.simple_name_is("JvmMultifileClass")),
                source.path(db).to_string(),
                file,
            ))
        })
        .collect();
    parts.sort();
    let mut classes: Vec<SourceFacadeClass> = Vec::new();
    let mut previous = None;
    for (package, name, module, compilation, multifile, _, file) in parts {
        let merge = multifile && previous.as_ref() == Some(&compilation);
        previous = multifile.then_some(compilation);
        match classes.last_mut() {
            Some(class)
                if merge
                    && class.package == package
                    && class.name == name
                    && class.module == module =>
            {
                let mut files = std::mem::take(&mut class.files).into_vec();
                files.push(file);
                class.files = files.into_boxed_slice();
            }
            _ => classes.push(SourceFacadeClass {
                package,
                name,
                module,
                files: Box::new([file]),
            }),
        }
    }
    Arc::from(classes)
}

/// The parts of the facade class `facade` belongs to, each the facade of one
/// of its files, in path order: `facade` alone for a single-file class, and
/// every file's facade for a `@file:JvmMultifileClass` (ADR-0453). Java sees
/// one class, so a Java lookup on it searches every part, and each member
/// stays the member of its own file's facade. Any other type is its own
/// only part.
pub fn source_facade_parts<'db>(db: &'db dyn Db, facade: TypeId<'db>) -> Vec<TypeId<'db>> {
    let DeclOrigin::Source(file) = facade.origin(db) else {
        return vec![facade];
    };
    let fqn = facade.fqn(db);
    let [name] = &fqn.class_path[..] else {
        return vec![facade];
    };
    if !type_decl(db, facade).is_kotlin_file_facade(db) {
        return vec![facade];
    }
    let classes = source_facade_classes(db);
    let key = (fqn.package.as_str(), name.as_str());
    let start = classes.partition_point(|c| (c.package.as_str(), c.name.as_str()) < key);
    let Some(class) = classes[start..]
        .iter()
        .take_while(|c| (c.package.as_str(), c.name.as_str()) == key)
        .find(|c| c.files.contains(&file))
    else {
        return vec![facade];
    };
    class
        .files
        .iter()
        .filter_map(|&part| source_facade(db, db.lookup_file(part)?))
        .collect()
}

/// The facade class of a Kotlin source file, as Java names it, or `None`
/// where the file has none (see [`source_facade_name`]).
pub fn source_facade<'db>(db: &'db dyn Db, file: vlie_salsa::SourceFile) -> Option<TypeId<'db>> {
    if !matches!(file.language(db), vlie_salsa::Language::Kotlin) {
        return None;
    }
    let types = indexed_file_types(db, file);
    let name = types.kotlin_facade.as_ref()?;
    let fqn = FqName::new(types.package.clone(), Box::new([name.clone()]));
    Some(TypeId::new(db, DeclOrigin::Source(file.file_id(db)), fqn))
}

/// Resolve a `class_path` (top-level name, then nested names) to the [`ItemLoc`]
/// of the [`crate::item_tree::ClassItem`] it names within `tree`.
///
/// The first segment matches a top-level `Item::Class`; each subsequent segment
/// matches a `MemberItem::Nested` by name, and its **raw member index** is
/// recorded in the returned `ItemLoc::nesting`. Returns `None` if any segment
/// fails to match.
pub fn locate_class_path(tree: &crate::ItemTree, class_path: &[SmolStr]) -> Option<ItemLoc> {
    let (first, rest) = class_path.split_first()?;

    let (top_idx, mut class) = tree.items.iter().enumerate().find_map(|(i, item)| {
        let Item::Class(c) = item else { return None };
        (c.name.as_ref().map(|n| n.as_str()) == Some(first.as_str())).then_some((i as u32, c))
    })?;

    let mut loc = ItemLoc::top_level(top_idx);
    for seg in rest {
        let (member_idx, child) = class
            .members
            .iter()
            .enumerate()
            .find_map(|(i, m)| match m {
                crate::item_tree::MemberItem::Nested(c)
                    if c.name.as_ref().map(|n| n.as_str()) == Some(seg.as_str()) =>
                {
                    Some((i as u32, c))
                }
                _ => None,
            })?;
        loc = loc.nested(member_idx);
        class = child;
    }
    Some(loc)
}

/// The [`crate::item_tree::ClassItem`] named by `fqn` within `tree` (`tree`
/// must be `fqn`'s own file's item tree) — the full-nesting-aware
/// counterpart of matching `fqn.class_path` against only `tree.items`'
/// top-level entries, which silently misses (or, worse, matches a same-named
/// *different* top-level class than) any nested type.
pub fn class_item_for_fqn<'a>(
    tree: &'a crate::ItemTree,
    fqn: &FqName,
) -> Option<&'a crate::item_tree::ClassItem> {
    let loc = locate_class_path(tree, &fqn.class_path)?;
    crate::decl_provider::navigate_class_item(tree, &loc)
}

// ── Nested-type resolution ───────────────────────────────────────────────────

/// The outcome of looking a nested type up *through* an enclosing type.
///
/// The distinction between [`NestedLookup::Declared`] and
/// [`NestedLookup::Inherited`] is exactly the canonical-vs-non-canonical name
/// question `import a.b.Outer.Inner` (J03005) turns on: a nested type named
/// through the type that *declares* it is canonical; named through a subtype
/// that merely *inherits* it, it is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NestedLookup<'db> {
    /// The nested type is declared directly in the queried type.
    Declared(TypeId<'db>),
    /// The nested type is inherited; `declaring` is the supertype that declares
    /// it, and `type_id` is rooted there (its canonical name).
    Inherited {
        type_id: TypeId<'db>,
        declaring: TypeId<'db>,
    },
    /// No nested type of that name is reachable from the queried type.
    Absent,
}

impl<'db> NestedLookup<'db> {
    /// The resolved nested `TypeId`, if any (declared or inherited).
    pub fn type_id(self) -> Option<TypeId<'db>> {
        match self {
            NestedLookup::Declared(t) => Some(t),
            NestedLookup::Inherited { type_id, .. } => Some(type_id),
            NestedLookup::Absent => None,
        }
    }
}

/// Resolve a nested type named `name` *declared directly* within `parent`.
///
/// Inheritance-blind: it returns the child `TypeId` — `parent`'s class-path
/// extended by `name` — only when `parent`'s own body declares a nested type of
/// that name. Supports source parents (via the item tree) and, best-effort,
/// bytecode parents (via the JAR index's `Outer$Inner` binary name).
pub fn declared_nested_type_id<'db>(
    db: &'db dyn Db,
    parent: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    declared_nested_type_id_in(db, ClassViewKey::POOL, parent, name)
}

/// [`declared_nested_type_id`] as the view `view` sees the classpath
/// (ADR-0571, ADR-0702): a bytecode nested type resolves when an archive
/// `view` reads holds `Outer$Inner`, or, for a Java reader, when the class
/// file of `Outer` it reads declares the member class, which javac then fails
/// to complete (see [`classpath_class_unloadable`]).
pub fn declared_nested_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let fqn = parent.fqn(db);
    match parent.origin(db) {
        DeclOrigin::Source(file_id) => {
            let source_file = db.lookup_file(file_id)?;
            let tree = crate::extensions::source_declarations(db, source_file);
            let loc = locate_class_path(tree, &fqn.class_path)?;
            let class = crate::decl_provider::navigate_class_item(tree, &loc)?;
            let declares = class.members.iter().any(|m| {
                matches!(m,
                    crate::item_tree::MemberItem::Nested(c)
                        if c.name.as_ref().map(|n| n.as_str()) == Some(name))
            });
            if !declares {
                return None;
            }
            let mut segs: Vec<SmolStr> = fqn.class_path.to_vec();
            segs.push(SmolStr::new(name));
            let child = FqName::new(fqn.package, segs.into_boxed_slice());
            Some(TypeId::new(db, DeclOrigin::Source(file_id), child))
        }
        DeclOrigin::Bytecode => {
            // Binary nested name: `pkg.Outer$Inner`, one identity whichever
            // archive holds it (ADR-0571), checked against `view` so hidden
            // archives cannot leak removed nested types (ADR-0702).
            let binary = format!("{}${name}", binary_name(&fqn));
            if class_copy_named(db, view, &binary).is_none()
                && !declares_member_class(db, view, parent, name)
            {
                return None;
            }
            let mut segs: Vec<SmolStr> = fqn.class_path.to_vec();
            segs.push(SmolStr::new(name));
            let child = FqName::new(fqn.package, segs.into_boxed_slice());
            Some(TypeId::new(db, DeclOrigin::Bytecode, child))
        }
        _ => None,
    }
}

/// The class that declares the member type `tid`, the inverse of
/// [`declared_nested_type_id`]: `p.Outer` for `p.Outer.Inner`, read from the
/// same file for a source class and the same JAR for a class file. `None`
/// for a top-level type.
pub fn enclosing_class_type_id<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<TypeId<'db>> {
    enclosing_class_type_id_in(db, ClassViewKey::POOL, tid)
}

/// [`enclosing_class_type_id`] as the view `view` sees the classpath: a
/// bytecode enclosing class resolves only when an archive `view` reads holds
/// it.
pub fn enclosing_class_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let fqn = tid.fqn(db);
    let (_, enclosing_path) = fqn.class_path.split_last()?;
    if enclosing_path.is_empty() {
        return None;
    }
    let enclosing = FqName::new(fqn.package, enclosing_path.into());
    match tid.origin(db) {
        DeclOrigin::Source(file_id) => {
            Some(TypeId::new(db, DeclOrigin::Source(file_id), enclosing))
        }
        DeclOrigin::Bytecode => {
            class_copy_in(db, view, tid)?;
            class_copy_named(db, view, &binary_name(&enclosing))?;
            Some(TypeId::new(db, DeclOrigin::Bytecode, enclosing))
        }
        _ => None,
    }
}

/// The class whose instance encloses every instance of the inner class
/// `tid` (JLS 8.1.3): its [`enclosing_class_type_id`] when `tid` is an inner
/// class, and `None` for any other type.
pub fn enclosing_instance_class<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<TypeId<'db>> {
    enclosing_instance_class_in(db, ClassViewKey::POOL, tid)
}

/// [`enclosing_instance_class`] reading `tid`'s declaration and enclosing
/// class from the copy `view` selects.
pub fn enclosing_instance_class_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if matches!(tid.origin(db), DeclOrigin::Bytecode) && class_copy_in(db, view, tid).is_none() {
        return None;
    }
    if !type_decl_in(db, view, tid).is_inner_class(db) {
        return None;
    }
    enclosing_class_type_id_in(db, view, tid)
}

/// The companion object `tid` declares, as a `TypeId`.
///
/// Kotlin makes a companion's members reachable through the *containing
/// class's* name (`Result.success(x)` means `Result.Companion.success(x)`),
/// but the members themselves live on the companion type, never on the class:
/// on the JVM they are `Outer$Companion` members, and an `@InlineOnly` one
/// (`kotlin.Result.Companion.success`) is emitted `private` there, so nothing
/// about it appears on `Outer` at all. Every lookup that follows a bare class
/// name therefore has to hop here first.
///
/// Uniform across origins: the companion's simple name comes from the
/// declaration itself (the item tree for source, `@Metadata`'s
/// `companion_object_name` for bytecode), and the type is then the ordinary
/// nested type under that name. `None` when the declaration has no companion.
pub fn companion_type_id<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Option<TypeId<'db>> {
    companion_type_id_in(db, ClassViewKey::POOL, tid)
}

/// [`companion_type_id`] reading `tid`'s declaration and nested companion
/// class from the copy `view` selects.
pub fn companion_type_id_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if matches!(tid.origin(db), DeclOrigin::Bytecode) && class_copy_in(db, view, tid).is_none() {
        return None;
    }
    let name = type_decl_in(db, view, tid).companion_object_name(db)?;
    declared_nested_type_id_in(db, view, tid, name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_tree::MemberItem;
    use vlie_salsa::TestDb;

    #[test]
    fn class_views_select_the_multi_release_entry_per_compilation() {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let mut fixture = TestDb::new();
        let db = fixture.db();
        let path = std::path::PathBuf::from("socket.jar");
        let jars = [8, 17].map(|r| JarEntry::at_release(path.clone(), [0; 16], r));
        let classpath = vlie_salsa::ClasspathInput::new(db, Arc::from(jars));
        let ids = ["test", "main"].map(|name| CompilationId {
            module: "m".into(),
            name: name.into(),
        });
        let table = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    Compilation {
                        archives: Some(Arc::from([path.clone()])),
                        depends_on: Vec::new(),
                        platform: None,
                        patches: Arc::default(),
                        ..Compilation::default()
                    },
                )
            })
            .collect();
        let compilations = FileCompilations::builder(BTreeMap::new(), table)
            .jar_releases(BTreeMap::from([(ids[0].clone(), 8), (ids[1].clone(), 17)]))
            .new(db);
        let views = class_views(db, compilations, classpath);
        for (index, id) in ids.iter().enumerate() {
            let view = &views.by_compilation[id];
            assert_eq!(view.ranks[index], 0);
            assert_eq!(view.ranks[1 - index], ClassView::HIDDEN);
        }
        use salsa::Setter as _;
        compilations
            .set_jar_releases(fixture.db_mut())
            .to(BTreeMap::from([(ids[0].clone(), 17), (ids[1].clone(), 17)]));
        let updated = class_views(fixture.db(), compilations, classpath);
        assert_eq!(
            updated.by_compilation[&ids[0]],
            views.by_compilation[&ids[1]]
        );
        assert_eq!(
            updated.by_compilation[&ids[1]],
            views.by_compilation[&ids[1]]
        );
    }

    /// A facade and a function's type-parameter declaration hold only their
    /// own part of the file, so adding a member to another class of the file
    /// leaves both equal, which is what lets Salsa backdate them.
    #[test]
    fn an_edit_to_another_class_leaves_a_facade_and_method_type_params_equal() {
        let before = "fun top() {}\nclass C { fun <T : Any> m(t: T) {} }\nclass D { fun x() {} }\n";
        let after = "fun top() {}\nclass C { fun <T : Any> m(t: T) {} }\nclass D { fun x() {} fun y() {} }\n";
        let mut db = TestDb::new();
        let (sf, file) = db.add_kotlin(before);
        let decls = |db: &TestDb| {
            let tree = crate::extensions::source_declarations(db.db(), sf);
            let header = crate::queries::file_header(db.db(), sf);
            let facade =
                TypeDecl::source_facade(file, tree, FqName::from_segments("", &["TestKt"]));
            let loc = ItemLoc {
                top_level: 1,
                nesting: Box::new([]),
            };
            let params = TypeDecl::method_type_params(
                header,
                tree,
                &loc,
                0,
                DeclOrigin::MethodTypeParams {
                    file,
                    top_level: loc.top_level,
                    nesting: loc.nesting.clone(),
                    member_index: 0,
                },
            );
            (facade, params)
        };
        let (facade_before, params_before) = decls(&db);
        assert_eq!(params_before.type_params(db.db()).len(), 1);
        db.set_file_text(sf, after);
        let (facade_after, params_after) = decls(&db);
        assert_eq!(facade_before, facade_after);
        assert_eq!(params_before, params_after);
    }

    #[test]
    fn empty_workspace_gives_empty_index() {
        let db = TestDb::new();
        let index = workspace_type_index(db.db());
        assert!(index.lookup("java.lang", "String").is_empty());
    }

    /// Regression test: several `vlie-infer` call sites matched a `TypeId`'s
    /// own `ClassItem` by comparing only the *first* segment of its class
    /// path against each top-level item — correct for a top-level owner, but
    /// silently wrong for a nested one, which would either match nothing or
    /// (worse) the *enclosing* class's own item. `class_item_for_fqn` is the
    /// shared, full-nesting-aware replacement for that pattern.
    #[test]
    fn class_item_for_fqn_finds_a_nested_owner() {
        let mut db = TestDb::new();
        db.add_java(
            r#"class Outer {
                interface Inner {
                    default void m() {}
                }
            }"#,
        );
        db.seal_workspace();

        let index = workspace_type_index(db.db());
        let &(_, outer_id) = index
            .types_in_package("")
            .iter()
            .find(|(n, _)| n.as_str() == "Outer")
            .unwrap();
        let inner_id =
            declared_nested_type_id(db.db(), outer_id, "Inner").expect("Inner must be declared");

        let sf = db.db().lookup_file(match inner_id.origin(db.db()) {
            DeclOrigin::Source(f) => f,
            _ => panic!("Inner must be source-declared"),
        });
        let tree = crate::queries::item_tree(db.db(), sf.unwrap());
        let cls = class_item_for_fqn(tree, &inner_id.fqn(db.db()))
            .expect("class_item_for_fqn must find the nested Inner interface");
        assert_eq!(cls.name.as_ref().map(|n| n.as_str()), Some("Inner"));
        assert_eq!(cls.members.len(), 1);
    }

    /// ADR-0437: a module edge only `test` states leaves `main` blind to the
    /// other module, as javac compiles `main` without the test classpath;
    /// an edge to the other module's `main` reads every non-test
    /// compilation sharing its output, and a module with unknown edges is
    /// seen by all.
    #[test]
    fn a_module_only_test_reads_is_invisible_from_main() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut db = TestDb::new();
        let (_, fixture) = db.add_java("package f; public class Fixture {}");
        let (_, extra) = db.add_java("package e; public class Extra {}");
        let (_, lib_main) = db.add_java("package l; public class Lib {}");
        let (_, loose) = db.add_java("package o; public class Loose {}");
        let (_, main) = db.add_java("package a; class Main {}");
        let (_, test) = db.add_java("package a; class MainTest {}");
        db.seal_workspace();
        let id = |module: &str, name: &str| vlie_salsa::CompilationId {
            module: SmolStr::new(module),
            name: SmolStr::new(name),
        };
        let compilation = |depends_on| vlie_salsa::Compilation {
            archives: None,
            depends_on,
            platform: None,
            patches: Default::default(),
            ..Default::default()
        };
        let by_file = BTreeMap::from([
            (fixture, id(":lib", "testFixtures")),
            (extra, id(":lib", "compile-extra")),
            (lib_main, id(":lib", "main")),
            (loose, id("loose", "main")),
            (main, id(":app", "main")),
            (test, id(":app", "test")),
        ]);
        let table = BTreeMap::from([
            (
                id(":lib", "testFixtures"),
                compilation(vec![id(":lib", "main")]),
            ),
            (
                id(":lib", "compile-extra"),
                compilation(vec![id(":lib", "main")]),
            ),
            (id(":lib", "main"), compilation(Vec::new())),
            (id("loose", "main"), compilation(Vec::new())),
            (id(":app", "main"), compilation(vec![id(":lib", "main")])),
            (
                id(":app", "test"),
                compilation(vec![id(":app", "main"), id(":lib", "testFixtures")]),
            ),
        ]);
        let compilations = vlie_salsa::FileCompilations::builder(by_file, table)
            .tests(BTreeSet::from([
                id(":lib", "testFixtures"),
                id(":app", "test"),
            ]))
            .new(db.db());
        db.db_mut().set_file_compilations(compilations);
        let modules = BTreeMap::from([
            (fixture, SmolStr::new(":lib")),
            (extra, SmolStr::new(":lib")),
            (lib_main, SmolStr::new(":lib")),
            (loose, SmolStr::new("loose")),
            (main, SmolStr::new(":app")),
            (test, SmolStr::new(":app")),
        ]);
        let dependencies = BTreeMap::from([
            (SmolStr::new(":lib"), Vec::new()),
            (SmolStr::new(":app"), vec![SmolStr::new(":lib")]),
        ]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), modules, dependencies);
        db.db_mut().set_module_assignments(assignments);

        let sees =
            |from, package, name| resolve_type_id_from(db.db(), from, package, name).is_some();
        assert!(!sees(main, "f", "Fixture"));
        assert!(sees(test, "f", "Fixture"));
        assert!(sees(main, "e", "Extra"));
        assert!(sees(test, "l", "Lib"));
        assert!(sees(main, "o", "Loose"));
        assert!(compilation_sees(db.db(), test, lib_main));
        assert!(compilation_sees(db.db(), test, extra));
        assert!(compilation_sees(db.db(), main, loose));
        assert!(!compilation_sees(db.db(), main, fixture));
    }

    #[test]
    fn shared_source_view_shadows_its_dependency_copy() {
        use std::collections::BTreeMap;

        use salsa::Setter;
        use vlie_common::Language;

        for (language, extension) in [(Language::Java, "java"), (Language::Kotlin, "kt")] {
            let mut db = TestDb::new();
            let path = format!("generated/A.{extension}");
            let (_, main) = db.add_file_at(&path, "package p; class A {}", language);
            let (_, test) = db.add_file_at(&path, "package p; class A {}", language);
            let (_, reader) = db.add_file_at(
                &format!("test/Reader.{extension}"),
                "package q; class Reader {}",
                language,
            );
            let (_, unrelated) = db.add_file_at(
                &format!("other/A.{extension}"),
                "package p; class A { /* distinct source */ }",
                language,
            );
            db.seal_workspace();
            let id = |name: &str| vlie_salsa::CompilationId {
                module: "app".into(),
                name: name.into(),
            };
            let table = vlie_salsa::FileCompilations::new(
                db.db(),
                BTreeMap::from([
                    (main, id("main")),
                    (test, id("test")),
                    (reader, id("integrationTest")),
                    (unrelated, id("test")),
                ]),
                BTreeMap::from([
                    (id("main"), vlie_salsa::Compilation::default()),
                    (
                        id("integrationTest"),
                        vlie_salsa::Compilation {
                            depends_on: vec![id("test")],
                            ..Default::default()
                        },
                    ),
                    (
                        id("test"),
                        vlie_salsa::Compilation {
                            depends_on: vec![id("main")],
                            ..Default::default()
                        },
                    ),
                ]),
            );
            db.db_mut().set_file_compilations(table);
            let index = workspace_type_index(db.db());
            let visible = visible_types(db.db(), reader, index.lookup("p", "A"));
            assert_eq!(visible.len(), 2);
            assert!(
                visible
                    .iter()
                    .any(|ty| ty.origin(db.db()) == DeclOrigin::Source(test))
            );
            assert!(
                visible
                    .iter()
                    .any(|ty| ty.origin(db.db()) == DeclOrigin::Source(unrelated))
            );
            assert!(!compilation_sees(db.db(), test, main));
            assert!(!compilation_sees(db.db(), reader, main));
            assert!(compilation_sees(db.db(), reader, test));
            assert!(compilation_sees(db.db(), main, main));
            assert!(!compilation_sees(db.db(), main, test));

            drop(visible);
            drop(index);
            // Removing the reader's view exposes the dependency again. The
            // memo must follow changes to the file-to-compilation input.
            let mut membership = table.by_file(db.db()).clone();
            membership.remove(&test);
            table.set_by_file(db.db_mut()).to(membership);
            assert!(compilation_sees(db.db(), reader, main));
        }
    }

    #[test]
    fn shared_kotlin_source_view_shadows_through_refinement() {
        use std::collections::BTreeMap;
        use vlie_common::Language;

        let mut db = TestDb::new();
        let (_, common_main) =
            db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
        let (_, common_test) =
            db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
        let (_, jvm_main) =
            db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
        let (_, jvm_test) =
            db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
        db.seal_workspace();
        let id = |name: &str| vlie_salsa::CompilationId {
            module: "app".into(),
            name: name.into(),
        };
        let table = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (common_main, id("commonMain")),
                (common_test, id("commonTest")),
                (jvm_main, id("jvmMain")),
                (jvm_test, id("jvmTest")),
            ]),
            BTreeMap::from([
                (id("commonMain"), vlie_salsa::Compilation::default()),
                (id("commonTest"), vlie_salsa::Compilation::default()),
                (
                    id("jvmMain"),
                    vlie_salsa::Compilation {
                        kmp_depends_on: vec![id("commonMain")],
                        ..Default::default()
                    },
                ),
                (
                    id("jvmTest"),
                    vlie_salsa::Compilation {
                        kmp_depends_on: vec![id("commonTest")],
                        depends_on: vec![id("jvmMain")],
                        ..Default::default()
                    },
                ),
            ]),
        );
        db.db_mut().set_file_compilations(table);
        assert_eq!(vlie_salsa::declaring_file(db.db(), jvm_test), common_test);
        assert_eq!(vlie_salsa::declaring_file(db.db(), jvm_main), common_main);
        assert!(compilation_sees(db.db(), jvm_test, common_test));
        assert!(!compilation_sees(db.db(), jvm_test, common_main));
        assert!(compilation_sees(db.db(), jvm_main, common_main));
        let index = workspace_type_index(db.db());
        let visible = visible_types(db.db(), jvm_test, index.lookup("p", "A"));
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].origin(db.db()), DeclOrigin::Source(common_test));
    }

    #[test]
    fn shared_source_view_shadows_across_modules() {
        use std::collections::BTreeMap;
        use vlie_common::Language;

        let mut db = TestDb::new();
        let (_, near) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
        let (_, far) = db.add_file_at("generated/A.kt", "package p; class A", Language::Kotlin);
        let (_, reader) = db.add_file_at("app/Reader.kt", "class Reader", Language::Kotlin);
        db.seal_workspace();
        let id = |module: &str, name: &str| vlie_salsa::CompilationId {
            module: module.into(),
            name: name.into(),
        };
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([
                (near, "near".into()),
                (far, "far".into()),
                (reader, "app".into()),
            ]),
            BTreeMap::from([
                ("near".into(), vec![]),
                ("far".into(), vec![]),
                ("app".into(), vec!["far".into(), "near".into()]),
            ]),
        );
        db.db_mut().set_module_assignments(assignments);
        let table = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (near, id("near", "main")),
                (far, id("far", "main")),
                (reader, id("app", "test")),
            ]),
            BTreeMap::from([
                (id("near", "main"), vlie_salsa::Compilation::default()),
                (id("far", "main"), vlie_salsa::Compilation::default()),
                (
                    id("app", "main"),
                    vlie_salsa::Compilation {
                        depends_on: vec![id("far", "main")],
                        ..Default::default()
                    },
                ),
                (
                    id("app", "test"),
                    vlie_salsa::Compilation {
                        depends_on: vec![id("app", "main"), id("near", "main")],
                        ..Default::default()
                    },
                ),
            ]),
        );
        db.db_mut().set_file_compilations(table);
        assert!(compilation_sees(db.db(), reader, near));
        assert!(!compilation_sees(db.db(), reader, far));
        let index = workspace_type_index(db.db());
        let visible = visible_types(db.db(), reader, index.lookup("p", "A"));
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].origin(db.db()), DeclOrigin::Source(near));
    }

    /// ADR-0387: two build modules with no edge between them each declare
    /// `p.X`, and a file in each resolves the name to its own module's
    /// declaration; a module depending on one of them sees that one.
    #[test]
    fn unrelated_modules_each_resolve_their_own_declaration() {
        use std::collections::BTreeMap;
        let mut db = TestDb::new();
        let (_, a_x) = db.add_java("package p; public class X {}");
        let (_, b_x) = db.add_java("package p; public class X { int b; }");
        let (_, c_use) = db.add_java("package q; class Use {}");
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (a_x, SmolStr::new(":a")),
            (b_x, SmolStr::new(":b")),
            (c_use, SmolStr::new(":c")),
        ]);
        let dependencies = BTreeMap::from([
            (SmolStr::new(":a"), Vec::new()),
            (SmolStr::new(":b"), Vec::new()),
            (SmolStr::new(":c"), vec![SmolStr::new(":b")]),
        ]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, dependencies);
        db.db_mut().set_module_assignments(assignments);

        let origin = |tid: Option<TypeId<'_>>| match tid.map(|t| t.origin(db.db())) {
            Some(DeclOrigin::Source(file)) => Some(file),
            _ => None,
        };
        assert_eq!(
            origin(resolve_type_id_from(db.db(), a_x, "p", "X")),
            Some(a_x)
        );
        assert_eq!(
            origin(resolve_type_id_from(db.db(), b_x, "p", "X")),
            Some(b_x)
        );
        assert_eq!(
            origin(resolve_type_id_from(db.db(), c_use, "p", "X")),
            Some(b_x)
        );
    }

    #[test]
    fn workspace_type_index_finds_top_level_class() {
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Foo {}");
        db.seal_workspace();
        let index = workspace_type_index(db.db());
        let hits = index.lookup("com.example", "Foo");
        assert_eq!(hits.len(), 1);
    }

    /// A convention module wins a collision with an earlier catch-all file
    /// even when both files have incomplete classpaths.
    #[test]
    fn workspace_type_index_prefers_non_catch_all_file_on_fqn_collision() {
        use std::collections::{BTreeMap, BTreeSet};

        let mut db = TestDb::new();
        let (_, fixture_id) =
            db.add_java("package com.example; public class Foo { void fixture() {} }");
        let (_, real_id) = db.add_java("package com.example; public class Foo { void real() {} }");
        db.seal_workspace();

        let inner = db.db_mut();
        let assignments = vlie_salsa::ModuleAssignments::builder(
            BTreeMap::from([(real_id, "module".into())]),
            BTreeMap::new(),
        )
        .workspace_roots(BTreeSet::from(["/workspace".into()]))
        .new(inner);
        inner.set_module_assignments(assignments);
        let incomplete = BTreeSet::from([fixture_id, real_id]);
        let completeness = vlie_salsa::ClasspathCompleteness::new(inner, incomplete);
        inner.set_classpath_completeness(completeness);

        let index = workspace_type_index(db.db());
        let matches = index.lookup("com.example", "Foo");
        assert_eq!(
            matches.len(),
            1,
            "the catch-all-only duplicate must not add a second entry"
        );
        assert_eq!(
            matches[0].origin(db.db()),
            DeclOrigin::Source(real_id),
            "the non-catch-all file's declaration must win the slot"
        );
    }

    #[test]
    fn workspace_type_index_multiple_files() {
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Foo {}");
        db.add_java("package com.example; public class Bar {}");
        db.seal_workspace();
        let index = workspace_type_index(db.db());
        assert_eq!(index.lookup("com.example", "Foo").len(), 1);
        assert_eq!(index.lookup("com.example", "Bar").len(), 1);
        assert!(index.lookup("com.example", "Baz").is_empty());
    }

    #[test]
    fn type_decl_roundtrip() {
        let mut db = TestDb::new();
        db.add_java("package com.example; public class Foo {}");
        db.seal_workspace();
        let index = workspace_type_index(db.db());
        let hits = index.lookup("com.example", "Foo");
        assert_eq!(hits.len(), 1);
        let decl = type_decl(db.db(), hits[0]);
        let fqn = decl.fqn(db.db());
        assert_eq!(fqn.package.as_str(), "com.example");
        assert_eq!(fqn.class_path[0].as_str(), "Foo");
    }

    #[test]
    fn nested_type_declared_resolves_with_multi_segment_class_path() {
        let mut db = TestDb::new();
        db.add_java("package p; class Outer { static class Inner {} }");
        db.seal_workspace();
        let outer = resolve_type_id(db.db(), "p", "Outer").expect("Outer resolves");
        let inner = declared_nested_type_id(db.db(), outer, "Inner").expect("Inner resolves");
        let fqn = inner.fqn(db.db());
        assert_eq!(fqn.package.as_str(), "p");
        let path: Vec<_> = fqn.class_path.iter().map(|s| s.as_str()).collect();
        assert_eq!(path, ["Outer", "Inner"]);
        // The child TypeId must round-trip back to a real declaration.
        assert_eq!(type_decl(db.db(), inner).fqn(db.db()), fqn);
    }

    #[test]
    fn java_varargs_param_is_flagged_array() {
        // `int... xs` must collect as a VARARG-flagged `int[]` — overload
        // resolution relies on the flag to expand the tail (J11004).
        let mut db = TestDb::new();
        let (sf, _) = db.add_java("class A { static int sum(int... xs) { return 0; } }");
        db.seal_workspace();
        let tree = item_tree(db.db(), sf);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected class");
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected method");
        };
        let p = &m.params[0];
        assert!(
            p.modifiers.contains(crate::item_tree::Modifiers::VARARG),
            "varargs param must carry the VARARG flag"
        );
        assert!(
            matches!(p.type_ref, crate::item_tree::TypeRef::Array { .. }),
            "varargs param type must be modelled as an array"
        );
    }

    #[test]
    fn java_plain_array_param_is_not_vararg() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_java("class A { static int sum(int[] xs) { return 0; } }");
        db.seal_workspace();
        let tree = item_tree(db.db(), sf);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected class");
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected method");
        };
        assert!(
            !m.params[0]
                .modifiers
                .contains(crate::item_tree::Modifiers::VARARG),
            "a plain array param must not be flagged VARARG"
        );
    }

    #[test]
    fn type_decl_unknown_returns_error() {
        let db = TestDb::new();
        // Construct a TypeId with no real backing source
        let type_id = TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments("x", &["Y"]),
        );
        let decl = type_decl(db.db(), type_id);
        assert_eq!(
            decl.fqn(db.db()),
            FqName::empty(),
            "error decl should have empty fqn"
        );
    }

    // Regression: Java/Kotlin interface methods have no `abstract` keyword in
    // source (it's implicit), so the collector must synthesize the modifier —
    // otherwise SAM-interface detection (`extract_sam_signature` in vlie-infer)
    // never finds an abstract method and silently treats every interface as
    // having zero SAM candidates. Found while testing method-reference
    // inference against an ordinary `interface Foo { Bar method(); }`.
    #[test]
    fn java_interface_method_without_body_is_implicitly_abstract() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_java("interface Greeter { String greet(String name); }");
        db.seal_workspace();
        let tree = item_tree(db.db(), sf);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected a class/interface item");
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected a method member");
        };
        assert!(
            m.modifiers.contains(crate::item_tree::Modifiers::ABSTRACT),
            "interface method without a body must be implicitly abstract"
        );
    }

    #[test]
    fn java_interface_default_method_is_not_abstract() {
        let mut db = TestDb::new();
        let (sf, _) =
            db.add_java("interface Greeter { default String greet() { return \"hi\"; } }");
        db.seal_workspace();
        let tree = item_tree(db.db(), sf);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected a class/interface item");
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected a method member");
        };
        assert!(
            !m.modifiers.contains(crate::item_tree::Modifiers::ABSTRACT),
            "interface method with a default body must not be marked abstract"
        );
    }

    /// Verifies a bytecode type resolves through the lazy classpath lookup when a
    /// `ClasspathInput` containing a real JAR is registered on the database.
    ///
    /// Classpath types are never eagerly interned into `workspace_type_index` (that
    /// indexes source types only — see `workspace_type_index_jdk_includes_java_lang_string`
    /// just above) — `resolve_type_id` is the correct API for a classpath type, and is
    /// what this test actually exercises, over the Kotlin standard library jar.
    /// Skips locally, and fails on CI, when no stdlib is found.
    #[test]
    fn workspace_type_index_includes_bytecode_types_from_classpath() {
        use std::sync::Arc;
        use vlie_salsa::{ClasspathInput, FileId, JarEntry, VlieDatabase, Workspace};

        let Some(jar_path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };

        let entry = JarEntry::new(jar_path, [0u8; 16]);
        let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());

        let mut db = VlieDatabase::new();
        let classpath = ClasspathInput::new(&db, jars);
        db.set_classpath(classpath);
        let empty_files: Arc<[FileId]> = Arc::from([]);
        db.set_workspace_handle(Workspace::new(&db, empty_files));

        // Not eagerly indexed…
        assert!(
            workspace_type_index(&db)
                .lookup("kotlin", "Deprecated")
                .is_empty(),
            "classpath types are not eagerly interned into workspace_type_index"
        );
        // …but resolvable lazily. kotlin.Any maps to java.lang.Object at the JVM
        // level and is not a class in the JAR; kotlin.Deprecated is a real
        // annotation class present in all stdlib versions.
        assert!(
            resolve_type_id(&db, "kotlin", "Deprecated").is_some(),
            "kotlin.Deprecated should resolve through the lazy classpath lookup"
        );
    }

    /// #164: JDK types (java.lang.String) resolve through the lazy classpath
    /// lookup when the JDK is registered as a classpath entry. Classpath types are
    /// no longer eagerly interned into `workspace_type_index` (that indexes source
    /// types only); `resolve_type_id`/`classpath_type_id` resolve them on demand.
    /// Skips locally, and fails on CI, when no JDK is detected.
    #[test]
    fn workspace_type_index_jdk_includes_java_lang_string() {
        use std::sync::Arc;
        use vlie_salsa::{ClasspathInput, FileId, JarEntry, VlieDatabase, Workspace};

        let jdk = vlie_stubs::detect_jdk();
        let Some(jdk_path) = jdk.path() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };

        let entry = JarEntry::new(jdk_path.to_path_buf(), [0u8; 16]);
        let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());

        let mut db = VlieDatabase::new();
        let classpath = ClasspathInput::new(&db, jars);
        db.set_classpath(classpath);
        let empty_files: Arc<[FileId]> = Arc::from([]);
        db.set_workspace_handle(Workspace::new(&db, empty_files));

        // Not eagerly indexed…
        assert!(
            workspace_type_index(&db)
                .lookup("java.lang", "String")
                .is_empty(),
            "classpath types are not eagerly interned into workspace_type_index"
        );
        // …but resolvable lazily.
        assert!(
            resolve_type_id(&db, "java.lang", "String").is_some(),
            "java.lang.String should resolve through the lazy classpath lookup"
        );
    }

    #[test]
    fn property_declarations_distinguish_custom_accessor_bodies() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin("package p\nclass C {\n var x: Int = 0\n get() = field\n set(v) { field = v }\n val y = 1\n}");
        fixture.seal_workspace();
        let db = fixture.db();
        let class = TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::new("p".into(), Box::new(["C".into()])),
        );
        let decl = type_decl(db, class);
        let accessors = decl
            .members(db)
            .iter()
            .filter_map(|m| match m.kind {
                crate::MemberDeclKind::Property {
                    has_custom_getter,
                    has_custom_setter,
                    ..
                } => Some((has_custom_getter, has_custom_setter)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(accessors, [(true, true), (false, false)]);
    }

    #[test]
    fn kotlin_interface_method_without_body_is_implicitly_abstract() {
        let mut db = TestDb::new();
        let (sf, _) = db.add_kotlin("interface Greeter { fun greet(name: String): String }");
        db.seal_workspace();
        let tree = item_tree(db.db(), sf);
        let Item::Class(cls) = &tree.items[0] else {
            panic!("expected a class/interface item");
        };
        let MemberItem::Method(m) = &cls.members[0] else {
            panic!("expected a method member");
        };
        assert!(
            m.modifiers.contains(crate::item_tree::Modifiers::ABSTRACT),
            "Kotlin interface function without a body must be implicitly abstract"
        );
    }

    #[test]
    fn kotlin_annotation_lookup_uses_raw_source_visibility() {
        use std::collections::BTreeMap;
        let mut fixture = TestDb::new();
        let (source, from) = fixture.add_file_at(
            "src/Same.kt",
            "package p\nannotation class Marker\n@Marker class Marked\nclass SameKt\nfun top() {}",
            vlie_salsa::Language::Kotlin,
        );
        let (_, facade) = fixture.add_file_at(
            "src/Facade.kt",
            "package p\nfun another() {}",
            vlie_salsa::Language::Kotlin,
        );
        let (_, hidden) = fixture.add_file_at(
            "src/Hidden.kt",
            "package p\ninternal annotation class Tag\ninternal class HiddenOnly",
            vlie_salsa::Language::Kotlin,
        );
        let (_, public) = fixture.add_file_at(
            "src/Public.kt",
            "package p\nannotation class Tag",
            vlie_salsa::Language::Kotlin,
        );
        let (_, java) = fixture.add_file_at(
            "src/Caller.java",
            "package p; class Caller {}",
            vlie_salsa::Language::Java,
        );
        fixture.seal_workspace();
        let modules = BTreeMap::from([
            (from, "app".into()),
            (facade, "app".into()),
            (hidden, "lib".into()),
            (public, "app".into()),
            (java, "app".into()),
        ]);
        let assignments =
            vlie_salsa::ModuleAssignments::new(fixture.db(), modules, BTreeMap::new());
        fixture.db_mut().set_module_assignments(assignments);
        let db = fixture.db();
        // Looking up Marker while augmenting its own file must never require
        // that file's augmented tree.
        let raw = item_tree(db, source);
        let declared = crate::extensions::source_declarations(db, source);
        assert!(Arc::ptr_eq(raw, declared));
        let index = ScopedTypeIndex::new(db, from);
        assert!(index.lookup("p", "FacadeKt").is_empty());
        let class = index.lookup("p", "SameKt");
        assert_eq!(class.len(), 1);
        assert_eq!(class[0].origin(db), DeclOrigin::Source(from));
        let candidates = index.lookup("p", "Tag");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].origin(db), DeclOrigin::Source(public));
        let hidden_only = index.lookup("p", "HiddenOnly");
        assert_eq!(hidden_only.len(), 1);
        assert_eq!(hidden_only[0].origin(db), DeclOrigin::Source(hidden));
        let java_index = ScopedTypeIndex::new(db, java);
        let facade_types = java_index.lookup("p", "FacadeKt");
        assert_eq!(facade_types.len(), 1);
        assert_eq!(facade_types[0].origin(db), DeclOrigin::Source(facade));
    }

    /// The override walk reads a subtype only in the view that equals its
    /// file's declared view, so a Java and a Kotlin file of one compilation
    /// must each take that compilation's view for its language.
    #[test]
    fn a_files_declared_view_is_its_compilations() {
        use std::collections::BTreeMap;

        let mut fixture = TestDb::new();
        let (_, java) = fixture.add_file_at("src/A.java", "class A {}", vlie_salsa::Language::Java);
        let (_, kotlin) = fixture.add_file_at("src/B.kt", "class B", vlie_salsa::Language::Kotlin);
        fixture.seal_workspace();
        assert!(ClassViewKey::of_file(fixture.db(), java).declared() == ClassViewKey::POOL);
        let id = vlie_salsa::CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let compilations = vlie_salsa::FileCompilations::new(
            fixture.db(),
            BTreeMap::from([(java, id.clone()), (kotlin, id.clone())]),
            BTreeMap::from([(id.clone(), vlie_salsa::Compilation::default())]),
        );
        fixture.db_mut().set_file_compilations(compilations);
        let db = fixture.db();
        assert!(
            ClassViewKey::of_file(db, java).declared()
                == ClassViewKey::of_compilation(db, id.clone())
        );
        assert!(
            ClassViewKey::of_file(db, kotlin).declared()
                == ClassViewKey::of_kotlin_compilation(db, id)
        );
    }

    #[test]
    fn generated_serializer_companion_field_maps_to_type() {
        let mut fixture = TestDb::new();
        fixture.add_file_at(
            "src/kotlinx/serialization/Serialization.kt",
            "package kotlinx.serialization\nannotation class Serializable\ninterface KSerializer<T>",
            vlie_salsa::Language::Kotlin,
        );
        let (_, java_id) =
            fixture.add_file_at("src/User.java", "class User {}", vlie_salsa::Language::Java);
        let (_, file) = fixture.add_file_at(
            "src/R.kt",
            "import kotlinx.serialization.Serializable\n@Serializable class R<T>",
            vlie_salsa::Language::Kotlin,
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let jvm = ClassViewKey::of_file(db, java_id);
        let owner = TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::new("".into(), Box::new([SmolStr::new("R")])),
        );
        let companion = companion_type_id_in(db, jvm.declared(), owner).unwrap();
        let decl = type_decl_in(db, jvm, owner);
        let field = decl.members_by_name(db, &crate::Name::new("Companion"));
        assert_eq!(field.len(), 1);
        assert_eq!(
            declared_member(db, jvm, owner, field.first().unwrap().member_index),
            DeclaredMember::Type(companion),
        );
    }

    /// ADR-0679: each member Java reads in a Kotlin file's JVM projection
    /// maps to the Kotlin declaration it comes from, in the declared view.
    #[test]
    fn a_projected_member_maps_to_its_kotlin_declaration() {
        let mut db = TestDb::new();
        let kotlin = "package p\nclass Box {\n  var size: Int = 0\n  \
                      companion object { @JvmField val NAME = \"n\" }\n}\n\
                      object Reg\n@JvmName(\"topIt\") fun top(): Int = 1\n";
        let (kt, kt_id) = db.add_file_at("/w/p/Box.kt", kotlin, vlie_salsa::Language::Kotlin);
        let (_, java_id) = db.add_file_at(
            "/w/q/User.java",
            "package q; class User {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();
        let db = db.db();
        let jvm = ClassViewKey::of_file(db, java_id);
        assert_eq!(jvm.source_view(), SourceView::Jvm);
        let class = |path: &[&str]| {
            TypeId::new(
                db,
                DeclOrigin::Source(kt_id),
                FqName::new("p".into(), path.iter().map(|s| SmolStr::new(*s)).collect()),
            )
        };
        let (box_, companion, reg) = (
            class(&["Box"]),
            class(&["Box", "Companion"]),
            class(&["Reg"]),
        );
        let facade = source_facade(db, kt).expect("the file has a facade");
        fn mapped<'db>(
            db: &'db dyn Db,
            key: ClassViewKey<'db>,
            owner: TypeId<'db>,
            name: &str,
        ) -> DeclaredMember<'db> {
            let decl = type_decl_in(db, key, owner);
            let members = decl.members_by_name(db, &crate::Name::new(name));
            let member = members
                .first()
                .unwrap_or_else(|| panic!("no member {name}"));
            declared_member(db, key, owner, member.member_index)
        }
        let mapped = |owner, name| mapped(db, jvm, owner, name);
        let member = |owner, index| DeclaredMember::Member { owner, index };
        // A getter keeps its property's slot, and a setter is appended.
        assert_eq!(mapped(box_, "getSize"), member(box_, 0));
        assert_eq!(mapped(box_, "setSize"), member(box_, 0));
        // A companion's `@JvmField` lives on the outer class.
        assert_eq!(mapped(box_, "NAME"), member(companion, 0));
        assert_eq!(mapped(box_, "Companion"), DeclaredMember::Type(companion));
        assert_eq!(mapped(reg, "INSTANCE"), DeclaredMember::Type(reg));
        // A facade member is its top-level item, under its JVM name.
        assert_eq!(mapped(facade, "topIt"), member(facade, 2));
        // The declared view names the facade member as Kotlin does.
        let declared = type_decl_in(db, jvm.declared(), facade);
        assert_eq!(
            declared.member(db, 2).map(|m| m.name.as_str().to_owned()),
            Some("top".to_owned())
        );
        // Any other view's member is its own declaration.
        let pool = ClassViewKey::POOL;
        assert_eq!(declared_member(db, pool, box_, 5), member(box_, 5));
    }

    #[test]
    fn type_index_package_and_prefix_lookups() {
        let mut db = TestDb::new();
        db.add_java("package java.util.concurrent; public class Flow {}");
        db.add_java("package java.util.concurrent; public interface Future {}");
        db.seal_workspace();
        let index = workspace_type_index(db.db());
        assert!(index.has_package_prefix("java"));
        assert!(index.has_package_prefix("java.util"));
        assert!(index.has_package_prefix("java.util.concurrent"));
        assert!(!index.has_package_prefix("java.u"));
        assert!(!index.has_package_prefix("javax"));
        assert!(!index.has_package_prefix(""));
        let mut names: Vec<String> = index
            .types_in_package("java.util.concurrent")
            .iter()
            .map(|(n, _)| n.to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["Flow", "Future"]);
        assert!(index.types_in_package("java.util").is_empty());

        let mut db_default = TestDb::new();
        db_default.add_java("class Root {}");
        db_default.seal_workspace();
        let default_index = workspace_type_index(db_default.db());
        assert!(default_index.has_package_prefix(""));
        assert_eq!(default_index.types_in_package("").len(), 1);
    }

    /// ADR-0862 step 4: the per-package facade-member table answers a Kotlin
    /// top-level import with a public static member of a file facade, here
    /// `apply` from a part of `kotlin.StandardKt`, and answers nothing for a
    /// name no facade of the package declares.
    #[test]
    fn classpath_package_member_finds_a_stdlib_facade_member() {
        let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let (facade, index) =
            classpath_package_member(db.db(), "kotlin", "apply").expect("`apply` must be found");
        let decl = type_decl(db.db(), facade);
        assert!(decl.is_kotlin_file_facade(db.db()));
        let member = decl
            .member(db.db(), index)
            .expect("the index must name a member");
        assert_eq!(member.name.as_str(), "apply");
        assert!(classpath_package_member(db.db(), "kotlin", "noSuchTopLevelName").is_none());
    }

    #[test]
    fn classpath_package_members_obey_binary_kotlin_api_availability() {
        use crate::{KotlinApiUseSite, SinceKotlinVersion};
        use vlie_common::KotlinVersion;
        use vlie_stubs::kotlin_model::KotlinClassifier;

        let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };
        let (mut db, java_file) = TestDb::single_java("class Reader {} ");
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let db = db.db();
        let from_iterable = |owner, index| {
            let declaration = type_decl(db, owner);
            let function = declaration.kotlin_member(index)?.function()?;
            matches!(&function.receiver.as_ref()?.classifier,
                KotlinClassifier::Class(class) if class == "kotlin.collections.Iterable")
            .then_some((
                function.return_type.nullable,
                declaration.member_kotlin_api_availability(db, index),
            ))
        };
        let declarations = |name, api| {
            classpath_package_members(db, ClassViewKey::POOL, "kotlin.collections", name)
                .filter_map(|(owner, index)| from_iterable(owner, index))
                .filter(|(_, availability)| availability.available_at(api, KotlinApiUseSite::Read))
                .map(|(nullable, _)| nullable)
                .collect::<Vec<_>>()
        };

        // The nullable compatibility declaration is hidden since API 1.6, so
        // each supported version reads the replacement alone.
        for api in [KotlinVersion::MIN, KotlinVersion::LATEST] {
            assert_eq!(declarations("minBy", api), [false]);
            assert_eq!(declarations("minByOrNull", api), [true]);
        }

        let (owner, index) =
            classpath_package_members(db, ClassViewKey::POOL, "kotlin.collections", "minBy")
                .find(|(owner, index)| {
                    from_iterable(*owner, *index).is_some_and(|(nullable, availability)| {
                        nullable
                            && availability.hidden_since == Some(SinceKotlinVersion::new(1, 6, 0))
                    })
                })
                .expect("compatibility declaration");
        let from = java_file.file_id(db);
        assert!(type_decl_from(db, from, owner).member(db, index).is_none());
        assert!(
            type_decl_in(db, ClassViewKey::of_file(db, from), owner)
                .member(db, index)
                .is_none()
        );
    }

    #[test]
    fn equal_classpaths_share_storage_and_keep_patch_precedence() {
        use std::collections::BTreeMap;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let db = vlie_salsa::VlieDatabase::new();
        let jars = ["a.jar", "b.jar", "patch.jar"].map(|p| JarEntry::new(p.into(), [0; 16]));
        let classpath = vlie_salsa::ClasspathInput::new(&db, Arc::from(jars));
        let id = |module: &str| CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let plain = Compilation {
            archives: Some(Arc::from(["b.jar".into(), "a.jar".into()])),
            depends_on: Vec::new(),
            patches: Default::default(),
            platform: None,
            ..Compilation::default()
        };
        let patched = Compilation {
            patches: Arc::from([vlie_salsa::PatchArchive {
                module: "java.base".into(),
                path: "patch.jar".into(),
            }]),
            ..plain.clone()
        };
        let input = FileCompilations::new(
            &db,
            BTreeMap::new(),
            BTreeMap::from([
                (id("one"), plain.clone()),
                (id("two"), plain),
                (id("three"), patched),
            ]),
        );
        let views = class_views(&db, input, classpath);
        let view = |module| &views.by_compilation[&id(module)];
        assert!(Arc::ptr_eq(view("one"), view("two")));
        assert!(view("one").hides(2));
        assert!(!view("three").hides(2));
        assert!(view("three").search_rank(2) < view("three").search_rank(1));
        assert!(view("one").search_rank(1) < view("one").search_rank(0));
    }

    /// The stdlib's built-ins reach the declaration model with their Kotlin
    /// facts: `List<out E>` is covariant, `String.length` is a Kotlin
    /// property, and `Map.get` returns a nullable `V?` (REQ-9890).
    #[test]
    fn stdlib_builtins_keep_their_kotlin_facts() {
        let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let db = db.db();

        let list = classpath_type_id(db, "kotlin.collections", "List").expect("List");
        let params = type_decl(db, list).type_params(db);
        assert_eq!(params[0].variance, crate::Variance::Covariant);

        let string = type_decl(
            db,
            classpath_type_id(db, "kotlin", "String").expect("String"),
        );
        let length = string
            .members(db)
            .iter()
            .find(|m| {
                m.name.as_str() == "length"
                    && matches!(m.kind, crate::MemberDeclKind::Property { .. })
            })
            .expect("String.length")
            .member_index;
        assert!(string.member_is_kotlin_property(db, length));

        let map = type_decl(
            db,
            classpath_type_id(db, "kotlin.collections", "Map").expect("Map"),
        );
        let get = map
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "get")
            .expect("Map.get")
            .member_index;
        assert!(matches!(
            map.member_type_ref(db, get),
            Some(crate::TypeRef::TypeVariable {
                nullable: crate::item_tree::Nullability::Nullable,
                ..
            })
        ));
    }

    /// A `java.*` class another workspace module compiles as a stub loses to
    /// the JDK's own (JLS 7.3, JEP 261), and wins once `--patch-module`
    /// places it in the JDK module it patches.
    #[test]
    fn common_view_cannot_fall_back_to_the_jdk() {
        use std::collections::BTreeMap;
        let Some(mut jdk) = vlie_stubs::jdk_jar_entry().cloned() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        jdk.jdk_platform = true;
        let mut fixture = TestDb::new();
        let (_, common) = fixture.add_kotlin("class Shared");
        let (_, jvm) = fixture.add_kotlin("class Platform");
        fixture.seal_workspace();
        let classpath = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from([jdk]));
        fixture.db_mut().set_classpath(classpath);
        let id = |name: &str| vlie_salsa::CompilationId {
            module: "app".into(),
            name: name.into(),
        };
        let table = vlie_salsa::FileCompilations::builder(
            BTreeMap::from([(common, id("common")), (jvm, id("jvm"))]),
            BTreeMap::from([
                (
                    id("common"),
                    vlie_salsa::Compilation {
                        target_platform: vlie_common::TargetPlatform::Common,
                        ..Default::default()
                    },
                ),
                (id("jvm"), vlie_salsa::Compilation::default()),
            ]),
        )
        .new(fixture.db());
        fixture.db_mut().set_file_compilations(table);
        let db = fixture.db();
        let string = resolve_type_id_from(db, jvm, "java.lang", "String").unwrap();
        assert!(class_copy_from(db, common, string).is_none());
        assert!(resolve_type_id_from(db, common, "java.lang", "String").is_none());
    }

    #[test]
    fn a_foreign_java_stub_yields_to_the_jdk_unless_it_patches_the_module() {
        let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone()].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, app_file) = db.add_file_at(
            "/w/app/src/app/Use.java",
            "package app; class Use {}",
            vlie_salsa::Language::Java,
        );
        let (_, stub_file) = db.add_file_at(
            "/w/stub/src/java/lang/invoke/VarHandle.java",
            "package java.lang.invoke; public abstract class VarHandle {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();
        let mut by_file = std::collections::BTreeMap::new();
        by_file.insert(app_file, SmolStr::new("app"));
        by_file.insert(stub_file, SmolStr::new("stub"));
        let mut deps = std::collections::BTreeMap::new();
        deps.insert(SmolStr::new("app"), vec![SmolStr::new("stub")]);
        deps.insert(SmolStr::new("stub"), Vec::new());
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, deps);
        db.db_mut().set_module_assignments(assignments);

        let resolved = resolve_type_id_from(db.db(), app_file, "java.lang.invoke", "VarHandle")
            .expect("VarHandle resolves");
        assert_eq!(resolved.origin(db.db()), DeclOrigin::Bytecode);

        let mut placements = std::collections::BTreeMap::new();
        placements.insert(
            stub_file,
            vlie_salsa::ModulePlacement::Patch {
                name: "java.base".into(),
            },
        );
        let placements = vlie_salsa::ModulePlacements::new(db.db_mut(), placements);
        db.db_mut().set_module_placements(placements);
        let resolved = resolve_type_id_from(db.db(), app_file, "java.lang.invoke", "VarHandle")
            .expect("VarHandle resolves");
        assert_eq!(resolved.origin(db.db()), DeclOrigin::Source(stub_file));
    }

    /// A workspace whose `stub` module declares the methodless
    /// `java.lang.invoke` handles and whose `app` module depends on it, all
    /// over the classpath pool `jdk`; `app` is compiled against `platform`.
    struct HandleStubs {
        fixture: TestDb,
        app: FileId,
        vh: FileId,
    }

    fn handle_stubs(
        jdk: vlie_salsa::JarEntry,
        platform: &vlie_salsa::PlatformArchive,
    ) -> HandleStubs {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations};

        let mut fixture = TestDb::new();
        let classpath = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from([jdk]));
        fixture.db_mut().set_classpath(classpath);
        let (_, app) = fixture.add_java("import java.lang.invoke.MethodHandle; class Use {}");
        let (_, mh) = fixture.add_java("package java.lang.invoke; public class MethodHandle {}");
        let (_, vh) = fixture.add_java("package java.lang.invoke; public class VarHandle {}");
        fixture.seal_workspace();
        let assignments = vlie_salsa::ModuleAssignments::new(
            fixture.db(),
            BTreeMap::from([
                (app, "app".into()),
                (mh, "stub".into()),
                (vh, "stub".into()),
            ]),
            BTreeMap::from([("app".into(), vec!["stub".into()]), ("stub".into(), vec![])]),
        );
        fixture.db_mut().set_module_assignments(assignments);
        let id = |module: &str| CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let compilation = |depends_on| Compilation {
            archives: None,
            depends_on,
            platform: Some(platform.clone()),
            patches: Arc::default(),
            ..Default::default()
        };
        let compilations = FileCompilations::new(
            fixture.db(),
            BTreeMap::from([(app, id("app")), (mh, id("stub")), (vh, id("stub"))]),
            BTreeMap::from([
                (id("app"), compilation(vec![id("stub")])),
                (id("stub"), compilation(Vec::new())),
            ]),
        );
        fixture.db_mut().set_file_compilations(compilations);
        HandleStubs { fixture, app, vh }
    }

    /// The declarations `app` names `java.lang.invoke.name` by, through each
    /// of its readings: the scoped index, an on-demand import, a view and its
    /// file. Each must agree, or an import and a signature of one file name
    /// two types.
    fn handle_readings<'a>(stubs: &'a HandleStubs, name: &str) -> TypeId<'a> {
        let db = stubs.fixture.db();
        let package = "java.lang.invoke";
        let index = ScopedTypeIndex::new(db, stubs.app);
        let tid = resolve_type_id_from(db, stubs.app, package, name).unwrap();
        assert_eq!(index.lookup(package, name).as_slice(), &[tid], "{name}");
        assert!(
            index
                .types_in_package(package)
                .contains(&(name.into(), tid)),
            "{name}"
        );
        let view = ClassViewKey::of_file(db, stubs.app);
        assert_eq!(
            resolve_type_id_in_view(db, view, package, name),
            Some(tid),
            "{name}"
        );
        tid
    }

    #[test]
    fn another_module_reads_platform_handles_over_its_stubs() {
        let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let platform = vlie_salsa::PlatformArchive {
            path: jdk.path.clone(),
            release: None,
        };
        let stubs = handle_stubs(jdk.clone(), &platform);
        for name in ["MethodHandle", "VarHandle"] {
            let tid = handle_readings(&stubs, name);
            assert_eq!(
                tid.origin(stubs.fixture.db()),
                DeclOrigin::Bytecode,
                "{name}"
            );
        }
    }

    #[test]
    fn changing_the_readers_release_reconsiders_a_platform_collision() {
        let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        if vlie_stubs::jdk_release_view(&jdk.path, 8).is_none() {
            vlie_common::testing::lacks("a JDK whose ct.sym serves release 8", false);
            return;
        }
        let platform = vlie_salsa::PlatformArchive {
            path: jdk.path.clone(),
            release: None,
        };
        let set_release = |stubs: &mut HandleStubs, release: u8| {
            let versions = vlie_salsa::LanguageVersions::new(
                stubs.fixture.db(),
                std::collections::BTreeMap::from([(
                    stubs.app,
                    vlie_common::TargetVersions {
                        java: vlie_common::JavaVersion(release),
                        java_release: true,
                        ..Default::default()
                    },
                )]),
                Default::default(),
            );
            stubs.fixture.db_mut().set_language_versions(versions);
        };
        // What `app` reads for each handle: its identity and the superclass
        // of the declaration it reads, comparable across databases.
        let observe = |stubs: &HandleStubs| -> Vec<String> {
            let db = stubs.fixture.db();
            let view = ClassViewKey::of_file(db, stubs.app);
            let name = |tid: TypeId<'_>| format!("{:?} {:?}", tid.origin(db), tid.fqn(db));
            ["MethodHandle", "VarHandle"]
                .into_iter()
                .map(|handle| {
                    let tid = handle_readings(stubs, handle);
                    let superclass = type_decl_in(db, view, tid).superclass();
                    format!("{handle}: {} extends {superclass:?}", name(tid))
                })
                .collect()
        };
        let mut stubs = handle_stubs(jdk.clone(), &platform);
        for release in [8, 17, 8] {
            set_release(&mut stubs, release);
            let mut fresh = handle_stubs(jdk.clone(), &platform);
            set_release(&mut fresh, release);
            assert_eq!(observe(&stubs), observe(&fresh), "release {release}");
            let origin = handle_readings(&stubs, "VarHandle").origin(stubs.fixture.db());
            let expected = if release == 8 {
                DeclOrigin::Source(stubs.vh)
            } else {
                DeclOrigin::Bytecode
            };
            assert_eq!(origin, expected, "release {release}");
        }
    }

    /// `javac --release 8` reads the JDK from `ct.sym` at 8, which has
    /// `MethodHandle` and no `VarHandle`, so the stub `VarHandle` stays, and
    /// the `String` it reads has neither Java 11's `strip` nor Java 12's
    /// `Constable`.
    #[test]
    fn a_release_eight_compilation_reads_classes_members_and_supertypes_at_eight() {
        let Some(image) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let Some(ct_sym) = vlie_stubs::jdk_release_view(&image.path, 8) else {
            vlie_common::testing::lacks("a JDK whose ct.sym serves release 8", false);
            return;
        };
        let fingerprint = vlie_stubs::archive_version_fingerprint(&ct_sym);
        let entry = vlie_salsa::JarEntry::at_release(ct_sym.clone(), fingerprint, 8);
        let platform = vlie_salsa::PlatformArchive {
            path: ct_sym,
            release: Some(8),
        };
        let stubs = handle_stubs(entry, &platform);
        let db = stubs.fixture.db();
        let mh = handle_readings(&stubs, "MethodHandle");
        assert_eq!(mh.origin(db), DeclOrigin::Bytecode);
        let vh = handle_readings(&stubs, "VarHandle");
        assert_eq!(vh.origin(db), DeclOrigin::Source(stubs.vh));
        let view = ClassViewKey::of_file(db, stubs.app);
        assert!(resolve_type_id_in_view(db, view, "java.lang.foreign", "Linker").is_none());
        let string = resolve_type_id_from(db, stubs.app, "java.lang", "String").unwrap();
        let decl = type_decl_in(db, view, string);
        let members: Vec<SmolStr> = decl
            .members(db)
            .iter()
            .map(|m| m.name.as_str().into())
            .collect();
        assert!(members.iter().any(|m| m == "trim"), "{members:?}");
        assert!(!members.iter().any(|m| m == "strip"), "{members:?}");
        let interfaces: Vec<String> = decl
            .binary_supertypes(db)
            .unwrap()
            .interfaces
            .iter()
            .map(|t| t.fqn(db).class_path.join("."))
            .collect();
        assert!(
            interfaces.iter().any(|i| i == "Comparable"),
            "{interfaces:?}"
        );
        assert!(
            !interfaces.iter().any(|i| i == "Constable"),
            "{interfaces:?}"
        );
    }

    /// Matches javac 25's `Types.isSignaturePolymorphic` (`MemberEnter`):
    /// `native`, declared directly in `java.lang.invoke.MethodHandle` or
    /// `VarHandle`, with a single `java.lang.Object[]` parameter — without
    /// checking `@PolymorphicSignature` or `VARARGS`.
    #[test]
    fn a_source_handle_follows_javac_signature_polymorphic_rule() {
        let mut fixture = TestDb::new();
        let (_, vh) = fixture.add_java(
            "package java.lang.invoke; public class VarHandle {
                @MethodHandle.PolymorphicSignature public native Object get(Object... xs);
                @PolymorphicSignature public native void set(java.lang.Object... xs);
                public native Object array(Object[] xs);
                public native Object ordinary(Object... xs);
                public native Object wrong(String... xs);
                public Object nonNative(Object... xs) { return null; }
                public native Object matrix(Object[][] xs);
                public native Object twoParams(Object[] xs, int n);
                public native <Object> java.lang.Object shadowed(Object... xs);
                public static class Inner {
                    public native Object inner(Object... xs);
                }
            }",
        );
        let (_, other) = fixture.add_java(
            "package com.example; public class VarHandle {
                public native Object get(Object... xs);
            }",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let tid = ScopedTypeIndex::new(db, vh).lookup("java.lang.invoke", "VarHandle")[0];
        let decl = type_decl(db, tid);
        for name in [
            "get",
            "set",
            "array",
            "ordinary",
            "wrong",
            "nonNative",
            "matrix",
            "twoParams",
            "shadowed",
        ] {
            let member = decl
                .members(db)
                .iter()
                .find(|m| m.name.as_str() == name)
                .unwrap()
                .member_index;
            assert_eq!(
                decl.member_polymorphic_signature(db, member),
                matches!(name, "get" | "set" | "array" | "ordinary"),
                "{name}"
            );
        }
        let inner_tid = declared_nested_type_id(db, tid, "Inner").expect("Inner exists");
        let inner_decl = type_decl(db, inner_tid);
        let inner_member = inner_decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "inner")
            .unwrap()
            .member_index;
        assert!(!inner_decl.member_polymorphic_signature(db, inner_member));

        let other_tid = ScopedTypeIndex::new(db, other).lookup("com.example", "VarHandle")[0];
        let other_decl = type_decl(db, other_tid);
        let other_member = other_decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "get")
            .unwrap()
            .member_index;
        assert!(!other_decl.member_polymorphic_signature(db, other_member));
    }

    #[test]
    fn resolve_type_id_in_view_isolates_unrelated_module_source() {
        let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = TestDb::new();
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone()].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let (_, base_file) = db.add_file_at(
            "/w/java.base/java/lang/String.java",
            "package java.lang; public final class String {}",
            vlie_salsa::Language::Java,
        );
        let (_, other_file) = db.add_file_at(
            "/w/jdk.localedata/sun/text/Bundle.java",
            "package sun.text; public class Bundle {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();

        let mut by_file = std::collections::BTreeMap::new();
        by_file.insert(base_file, SmolStr::new("java.base"));
        by_file.insert(other_file, SmolStr::new("jdk.localedata"));
        let mut deps = std::collections::BTreeMap::new();
        deps.insert(SmolStr::new("java.base"), Vec::new());
        deps.insert(SmolStr::new("jdk.localedata"), Vec::new());
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, deps);
        db.db_mut().set_module_assignments(assignments);

        let base_comp = vlie_salsa::CompilationId {
            module: SmolStr::new("java.base"),
            name: SmolStr::new("main"),
        };
        let other_comp = vlie_salsa::CompilationId {
            module: SmolStr::new("jdk.localedata"),
            name: SmolStr::new("main"),
        };
        let mut comp_by_file = std::collections::BTreeMap::new();
        comp_by_file.insert(base_file, base_comp.clone());
        comp_by_file.insert(other_file, other_comp.clone());
        let empty_comp = || vlie_salsa::Compilation {
            archives: None,
            depends_on: Vec::new(),
            platform: None,
            patches: Arc::default(),
            ..Default::default()
        };
        let mut comp_map = std::collections::BTreeMap::new();
        comp_map.insert(base_comp, empty_comp());
        comp_map.insert(other_comp, empty_comp());
        let file_comps = vlie_salsa::FileCompilations::new(db.db(), comp_by_file, comp_map);
        db.db_mut().set_file_compilations(file_comps);

        let db = db.db();
        let base_view = ClassViewKey::of_file(db, base_file);
        let other_view = ClassViewKey::of_file(db, other_file);

        let in_base = resolve_type_id_in_view(db, base_view, "java.lang", "String")
            .expect("String resolves in java.base");
        let in_other = resolve_type_id_in_view(db, other_view, "java.lang", "String")
            .expect("String resolves in jdk.localedata");
        assert_eq!(in_base.origin(db), DeclOrigin::Source(base_file));
        assert_eq!(in_other.origin(db), DeclOrigin::Bytecode);
    }

    #[test]
    fn method_type_param_owner_returns_none_for_missing_or_error_class_and_maps_kotlin_facade() {
        let mut fixture = TestDb::new();
        let (kt_sf, kt_file) = fixture.add_file_at(
            "/w/p/Util.kt",
            "package p\n\
             @JvmName(\"renamed\") fun <T> id(x: T): T = x\n\
             val <T> T.prop: T get() = this\n\
             class Box {\n\
                 @JvmName(\"boxRenamed\") fun <T> pick(x: T): T = x\n\
                 val <T> T.memberProp: T get() = this\n\
                 val plainField: Int = 1\n\
             }\n\
             class Empty\n",
            vlie_salsa::Language::Kotlin,
        );
        let (_, java_file) = fixture.add_file_at(
            "/w/p/Use.java",
            "package p; class Use { int field; }",
            vlie_salsa::Language::Java,
        );
        fixture.seal_workspace();
        let db = fixture.db();

        // Missing or error origins never synthesize a `DeclOrigin::Error` owner.
        let error_class = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("p", &["Missing"]),
        );
        assert!(method_type_param_owner(db, kt_file, error_class, 0).is_none());

        let missing_source = TypeId::new(
            db,
            DeclOrigin::Source(kt_file),
            FqName::from_segments("p", &["NoSuchClass"]),
        );
        assert!(method_type_param_owner(db, kt_file, missing_source, 0).is_none());

        let missing_bytecode = TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("p", &["NoSuchBytecode"]),
        );
        assert!(method_type_param_owner(db, kt_file, missing_bytecode, 0).is_none());

        // Known source classes reject out-of-range indices and fields.
        let empty_class = TypeId::new(
            db,
            DeclOrigin::Source(kt_file),
            FqName::from_segments("p", &["Empty"]),
        );
        assert!(method_type_param_owner(db, kt_file, empty_class, 99).is_none());

        let java_use = TypeId::new(
            db,
            DeclOrigin::Source(java_file),
            FqName::from_segments("p", &["Use"]),
        );
        // Member 0 of `Use` is a Java field, not a method/constructor.
        assert!(method_type_param_owner(db, java_file, java_use, 0).is_none());
        assert!(method_type_param_owner(db, java_file, java_use, 5).is_none());

        // A Kotlin source file facade validates top-level item kind and maps
        // `@JvmName` functions and generic properties to their canonical
        // Kotlin source name in both Declared and JVM views.
        let facade = source_facade(db, kt_sf).expect("Util.kt has a facade");
        // Item 2 is `class Box`, not a function/property; item 99 is out of range.
        assert!(method_type_param_owner(db, kt_file, facade, 2).is_none());
        assert!(method_type_param_owner(db, kt_file, facade, 99).is_none());

        let jvm_view = ClassViewKey::of_file(db, java_file);
        let jvm_facade = type_decl_in(db, jvm_view, facade);
        let renamed_idx = jvm_facade
            .members_by_name(db, &crate::Name::new("renamed"))
            .first()
            .expect("UtilKt exposes renamed")
            .member_index;
        let get_prop_idx = jvm_facade
            .members_by_name(db, &crate::Name::new("getProp"))
            .first()
            .expect("UtilKt exposes getProp")
            .member_index;

        let declared_id = method_type_param_owner(db, kt_file, facade, 0)
            .expect("facade id has a declared-view owner");
        let jvm_id = method_type_param_owner(db, java_file, facade, renamed_idx)
            .expect("facade renamed has a jvm-view owner");
        let direct_id =
            source_method_type_param_owner(db, kt_file, &ItemLoc::top_level(0), 0, "id");
        assert_eq!(declared_id, direct_id);
        assert_eq!(jvm_id, direct_id);
        assert_eq!(jvm_id.fqn(db).class_path.as_ref(), &["id"]);

        let declared_prop = method_type_param_owner(db, kt_file, facade, 1)
            .expect("facade prop has a declared-view owner");
        let jvm_prop = method_type_param_owner(db, java_file, facade, get_prop_idx)
            .expect("facade getProp has a jvm-view owner");
        let direct_prop =
            source_method_type_param_owner(db, kt_file, &ItemLoc::top_level(1), 0, "prop");
        assert_eq!(declared_prop, direct_prop);
        assert_eq!(jvm_prop, direct_prop);
        assert_eq!(jvm_prop.fqn(db).class_path.as_ref(), &["prop"]);

        // Member `@JvmName` function and generic property getter on `Box` also
        // derive canonical Kotlin names across Declared and JVM views.
        let box_tid = TypeId::new(
            db,
            DeclOrigin::Source(kt_file),
            FqName::from_segments("p", &["Box"]),
        );
        let jvm_box = type_decl_in(db, jvm_view, box_tid);
        let box_renamed_idx = jvm_box
            .members_by_name(db, &crate::Name::new("boxRenamed"))
            .first()
            .expect("Box exposes boxRenamed")
            .member_index;
        let box_prop_idx = jvm_box
            .members_by_name(db, &crate::Name::new("getMemberProp"))
            .first()
            .expect("Box exposes getMemberProp")
            .member_index;
        assert_eq!(
            method_type_param_owner(db, java_file, box_tid, box_renamed_idx),
            method_type_param_owner(db, kt_file, box_tid, 0)
        );
        assert_eq!(
            method_type_param_owner(db, java_file, box_tid, box_prop_idx),
            method_type_param_owner(db, kt_file, box_tid, 1)
        );

        // Bytecode validation: reject fields and out-of-range slots when JDK is present.
        if let Some(jdk) = vlie_stubs::jdk_jar_entry() {
            let mut bc_fixture = TestDb::new();
            let (_, f) = bc_fixture.add_java("class C {}");
            let cp = vlie_salsa::ClasspathInput::new(
                bc_fixture.db(),
                Arc::from([jdk.clone()].as_slice()),
            );
            bc_fixture.db_mut().set_classpath(cp);
            bc_fixture.seal_workspace();
            let bdb = bc_fixture.db();
            let system = classpath_type_id(bdb, "java.lang", "System").expect("System on JDK");
            let system_decl = type_decl(bdb, system);
            let out_field = system_decl
                .members(bdb)
                .iter()
                .find(|m| {
                    m.name.as_str() == "out"
                        && matches!(m.kind, crate::MemberDeclKind::Field { .. })
                })
                .expect("System.out field")
                .member_index;
            assert!(method_type_param_owner(bdb, f, system, out_field).is_none());
            assert!(method_type_param_owner(bdb, f, system, 99_999).is_none());
        }
    }
}
