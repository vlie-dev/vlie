// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace type indexing and view-scoped name lookup.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};

use super::facades::source_facade_classes;
use super::indexed_file_types;
use vlie_declaration_visibility::{compilation_id_distance, filter_module_visible};
use super::{
    ClassViewKey, class_copy_from, class_copy_in, is_friend_archive, source_facade, type_decl_in,
    visible_types,
};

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
    pub(crate) by_ordinal: Vec<TypeId<'db>>,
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

    fn resolve(&self, package: &str, name: &str) -> Option<TypeId<'db>> {
        self.lookup(package, name)
            .first()
            .copied()
            .or_else(|| classpath_type_id_from(self.db, self.from, package, name))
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
            let index = vlie_library_index::classpath_class_index(self.db, cp);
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
                let best = self.resolve(package, &name)?;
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
    ScopedTypeIndex::new(db, from).resolve(package, name)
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
        if view == view.pooled() {
            return resolve_type_id(db, package, name);
        }
        return workspace_type_index(db)
            .lookup(package, name)
            .first()
            .copied()
            .or_else(|| classpath_type_id_in(db, view, package, name));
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
        vlie_item_tree::Visibility::Public => true,
        vlie_item_tree::Visibility::Internal => match tid.origin(db) {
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
        vlie_item_tree::Visibility::Protected | vlie_item_tree::Visibility::PackagePrivate => {
            tid.fqn(db).package.as_str() == from_package
        }
        vlie_item_tree::Visibility::Private => false,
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
        .unwrap_or(vlie_core::JavaVersion::LATEST.0 as u16);
    if release >= served {
        return Some(tid);
    }
    let fqn = if package.is_empty() {
        name.to_string()
    } else {
        format!("{package}.{name}")
    };
    match vlie_library_index::jdk_has_class_at(entry, classpath.jars(db), release, &fqn) {
        Some(false) => None,
        _ => Some(tid),
    }
}

/// Resolve `(package, simple_name)` to a `TypeId`, consulting workspace **source**
/// types first (via [`workspace_type_index`]) and then the **classpath** (JDK /
/// dependency JARs) lazily.
///
/// This pool-scoped resolution entry point keeps `workspace_type_index`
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
    !vlie_library_index::classpath_class_index(db, classpath)
        .classes_in_package(package)
        .is_empty()
}

/// Whether `package` physically exists — some type is declared in it or in a
/// subpackage, in workspace **source** or on the **classpath** (JDK / dependency
/// JARs). The default (empty) package always exists. This is the fact
/// `import p.*` (J03002) and static-import-target classification (J03006) need to
/// distinguish a real but empty-on-demand package from a misspelled one.
///
/// Code in `language` asks: Kotlin also names a package that Kotlin source
/// gives only functions, properties or type aliases, which Java can't see.
pub fn package_exists(db: &dyn Db, language: Language, package: &str) -> bool {
    if package.is_empty() {
        return true;
    }
    if workspace_type_index(db).has_package_prefix(package)
        || (language.is_kotlin()
            && crate::source_callables::source_declares_top_level_under(db, package))
    {
        return true;
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    // One hash lookup in the merged classpath map. The per-archive form scanned
    // every FQN of every archive — `JarClassIndex::has_package` is a linear walk
    // of its key set — once per archive, for every package ever asked about.
    vlie_library_index::classpath_class_index(db, classpath).has_package(package)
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
    let index = vlie_library_index::classpath_class_index(db, classpath);
    index.location(&fqn_str)?;
    let fqn = FqName::new(SmolStr::new(package), Box::new([SmolStr::new(name)]));
    Some(TypeId::new(db, DeclOrigin::Bytecode, fqn))
}
