// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! View-scoped source and classpath type lookup.

use std::sync::Arc;

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};

use super::{
    ClassViewKey, class_copy_from, class_copy_in, is_friend_archive, type_decl_in, visible_types,
};
use vlie_declaration_visibility::{compilation_id_distance, filter_module_visible};
use vlie_workspace_type_index::{TypeIndex, workspace_type_index};

/// The workspace type index as one file sees it (ADR-0387): every lookup
/// returns only the declarations the file's module can see, best first.
pub struct ScopedTypeIndex<'db> {
    db: &'db dyn Db,
    from: FileId,
    index: Arc<TypeIndex<'db>>,
    view: ClassViewKey<'db>,
}

impl<'db> ScopedTypeIndex<'db> {
    /// The index as seen from `from`.
    pub fn new(db: &'db dyn Db, from: FileId) -> Self {
        Self {
            db,
            from,
            index: workspace_type_index(db),
            view: ClassViewKey::of_file(db, from).declared(),
        }
    }

    /// The same file's index for reads before extensions are applied.
    pub fn unaugmented(mut self) -> Self {
        self.view = self.view.unaugmented();
        self
    }

    /// The declaration view used when resolving member types.
    pub fn view(&self) -> ClassViewKey<'db> {
        self.view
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
            let canonical = crate::canonical_in_view(self.db, self.view, first);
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
            && vlie_workspace_type_index::source_declares_top_level_under(db, package))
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
