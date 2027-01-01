// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The raw workspace index of source classes and Kotlin file facades.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_item_tree::file_types::indexed_file_types;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};

use crate::source_facades::{source_facade, source_facade_classes};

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
    by_ordinal: Vec<TypeId<'db>>,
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

    /// All indexed type identities, in their assigned ordinal order.
    pub fn types_in_ordinal_order(&self) -> &[TypeId<'db>] {
        &self.by_ordinal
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
