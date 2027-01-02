// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Visibility and member-access filtering for Kotlin classifier lookup.

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use vlie_declaration_index::decl_queries::{
    ClassViewKey, ScopedTypeIndex, companion_type_id_in, declared_nested_type_id_in, type_decl_in,
};
use vlie_declaration_index::declaration_resolver::supertypes_in;
use vlie_item_tree::item_tree::{Name, Visibility};
use vlie_item_tree::queries::file_header;

use super::lookup::ClassifierLookup;
use super::{TypeAliasLoc, declared_type_alias, dotted};

/// Which declarations of a name a lookup takes. kotlinc's
/// `FirTypeCandidateCollector` ranks those a use can access, and the Kotlin API
/// version of its file has, over those it can't access, and these over the
/// hidden ones: an outer scope answers where the nearer ones have only a worse
/// candidate.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub(super) struct Accepts {
    /// Those the use has no access to.
    inaccessible: bool,
    /// Those deprecated at the hidden level, or newer than the API version.
    hidden: bool,
}

impl Accepts {
    /// The accessible declarations that aren't hidden.
    pub(super) const AVAILABLE: Self = Self {
        inaccessible: false,
        hidden: false,
    };
    /// Every accessible declaration.
    pub(super) const ACCESSIBLE: Self = Self {
        inaccessible: false,
        hidden: true,
    };
    /// Every declaration that isn't hidden.
    pub(super) const INACCESSIBLE: Self = Self {
        inaccessible: true,
        hidden: false,
    };
    /// Every declaration.
    pub(super) const ANY: Self = Self {
        inaccessible: true,
        hidden: true,
    };
    /// The passes of a lookup for an accessible declaration, best first.
    pub(super) const ACCESSIBLE_RANKS: [Self; 2] = [Self::AVAILABLE, Self::ACCESSIBLE];
    /// The passes of a lookup for any declaration, best first.
    pub(super) const ALL_RANKS: [Self; 3] = [Self::AVAILABLE, Self::INACCESSIBLE, Self::ANY];

    /// What the classes before a dot have to be for this lookup. kotlinc asks
    /// the last name alone whether it is hidden.
    pub(super) fn for_qualifier(self) -> Self {
        Self {
            hidden: true,
            ..self
        }
    }

    /// Whether this lookup takes declarations the use has no access to.
    pub(super) fn takes_inaccessible(self) -> bool {
        self.inaccessible
    }

    fn takes<'db>(self, db: &'db dyn Db, from: FileId, candidate: ClassifierLookup<'db>) -> bool {
        self.hidden
            || match candidate {
                ClassifierLookup::Class { type_id, .. } => {
                    !vlie_declaration_index::decl_provider::class_gives_way(db, from, type_id)
                }
                ClassifierLookup::Alias(alias) => !super::type_alias_gives_way(db, from, alias),
                _ => true,
            }
    }
}

/// Access-check context for a member classifier lookup.
#[derive(Copy, Clone)]
pub(super) struct AccessSite<'a, 'db> {
    pub(super) from: FileId,
    pub(super) enclosing: &'a [TypeId<'db>],
    pub(super) in_subclass: bool,
    pub(super) accepts: Accepts,
}

/// The class or typealias `name` that `package` declares, a modeled Kotlin
/// builtin included when no library supplies it.
pub(super) fn package_classifier<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
    accepts: Accepts,
) -> Option<ClassifierLookup<'db>> {
    let class = |type_id| ClassifierLookup::Class {
        type_id,
        via_enclosing: None,
    };
    package_class(db, view, from, package, name, accepts)
        .map(class)
        .or_else(|| {
            super::package_alias(db, view, from, package, name, accepts)
                .map(ClassifierLookup::Alias)
        })
        .or_else(|| {
            vlie_declaration_index::kotlin_builtin_type_id_from(db, from, name)
                .filter(|builtin| builtin.fqn(db).package == package)
                .map(class)
        })
        .filter(|&found| accepts.takes(db, from, found))
}

/// Top-level class `(package, name)` for `from`: its own declaration first,
/// then an accessible one, then any other one where `accepts` takes it, so
/// K04004 reports an inaccessible type and not an unresolved reference.
fn package_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
    accepts: Accepts,
) -> Option<TypeId<'db>> {
    let candidates = ScopedTypeIndex::new(db, from).lookup(package, name);
    if let Some(&own) = candidates.iter().find(|&&tid| {
        matches!(
            tid.origin(db),
            DeclOrigin::Source(file) if vlie_salsa::same_declaring_file(db, from, file)
        )
    }) {
        return Some(own);
    }
    if let Some(&visible) = candidates
        .iter()
        .find(|&&tid| top_level_class_visible(db, view, from, package, tid))
    {
        return Some(visible);
    }
    if accepts.inaccessible
        && let Some(&any_source) = candidates.first()
    {
        return Some(any_source);
    }
    vlie_declaration_index::classpath_type_id_from(db, from, package, name).filter(|&tid| {
        accepts.inaccessible || top_level_class_visible(db, view, from, package, tid)
    })
}

/// Whether `from` can access `tid`, a class of another file.
fn top_level_class_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    tid: TypeId<'db>,
) -> bool {
    match type_decl_in(db, view, tid).visibility(db) {
        Visibility::Public | Visibility::Protected => true,
        Visibility::Private => false,
        Visibility::Internal => internal_visible_from(db, view, from, tid),
        Visibility::PackagePrivate => file_package(db, from).as_deref() == Some(package),
    }
}

/// The class `name` that `owner` itself declares, as a qualifier at `site`
/// reads it. A subclass doesn't pass the classifiers it inherits on through its
/// name: kotlinc finds `Sub.Nested` by the class ID alone.
pub(super) fn declared_class_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let nested = declared_nested_type_id_in(db, view, owner, name)?;
    let vis = type_decl_in(db, view, nested).visibility(db);
    member_visible_from(db, view, site, owner, vis).then_some(nested)
}

/// Classifier `name` declared directly on `owner` that `site` takes.
pub(super) fn declared_classifier_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    name: &str,
    via_enclosing: Option<TypeId<'db>>,
) -> Option<ClassifierLookup<'db>> {
    let takes = |found: &ClassifierLookup<'db>| site.accepts.takes(db, site.from, *found);
    let nested = declared_class_visible(db, view, site, owner, name)
        .map(|type_id| ClassifierLookup::Class {
            type_id,
            via_enclosing,
        })
        .filter(takes);
    if nested.is_some() {
        return nested;
    }
    let alias = declared_type_alias(db, view, owner, name)?;
    let vis = alias_visibility(db, view, alias);
    member_visible_from(db, view, site, owner, vis)
        .then_some(ClassifierLookup::Alias(alias))
        .filter(takes)
}

fn member_visible_from<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    vis: Visibility,
) -> bool {
    if site.accepts.inaccessible {
        return true;
    }
    let owner_canon = vlie_declaration_index::canonical_in_view(db, view, owner);
    match vis {
        Visibility::Public => true,
        Visibility::Private => site.enclosing.iter().any(|&c| {
            vlie_declaration_index::canonical_in_view(db, view, c) == owner_canon
                || is_companion_of(db, view, owner_canon, c)
        }),
        Visibility::Protected => {
            if site.in_subclass
                || site.enclosing.iter().any(|&c| {
                    is_same_or_subclass(db, view, c, owner_canon)
                        || is_companion_of(db, view, owner_canon, c)
                })
            {
                return true;
            }
            !is_kotlin_class(db, view, owner)
                && file_package(db, site.from).as_deref() == Some(owner.fqn(db).package.as_str())
        }
        Visibility::PackagePrivate => {
            file_package(db, site.from).as_deref() == Some(owner.fqn(db).package.as_str())
        }
        Visibility::Internal => internal_visible_from(db, view, site.from, owner),
    }
}

/// Whether `owner_canon` is the companion object of `class`. The class around
/// a companion sees the companion's private and protected members as its own.
fn is_companion_of<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner_canon: TypeId<'db>,
    class: TypeId<'db>,
) -> bool {
    companion_type_id_in(db, view, class).is_some_and(|companion| {
        vlie_declaration_index::canonical_in_view(db, view, companion) == owner_canon
    })
}

fn is_same_or_subclass<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    candidate: TypeId<'db>,
    target_canon: TypeId<'db>,
) -> bool {
    let start_canon = vlie_declaration_index::canonical_in_view(db, view, candidate);
    if start_canon == target_canon {
        return true;
    }
    let mut seen = SmallVec::<[TypeId<'db>; 4]>::new();
    seen.push(start_canon);
    let mut at = candidate;
    while let Some(sup) = supertypes_in(db, view, at).superclass {
        let sup_canon = vlie_declaration_index::canonical_in_view(db, view, sup);
        if sup_canon == target_canon {
            return true;
        }
        if seen.contains(&sup_canon) {
            break;
        }
        seen.push(sup_canon);
        at = sup;
    }
    false
}

fn is_kotlin_class<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, owner: TypeId<'db>) -> bool {
    match owner.origin(db) {
        DeclOrigin::Source(file) => db
            .lookup_file(file)
            .is_some_and(|sf| sf.language(db).is_kotlin()),
        DeclOrigin::Bytecode => type_decl_in(db, view, owner).kotlin_class_info().is_some(),
        _ => false,
    }
}

fn internal_visible_from<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    tid: TypeId<'db>,
) -> bool {
    match tid.origin(db) {
        DeclOrigin::Source(other) => vlie_salsa::can_read_internal(db, from, other),
        DeclOrigin::Bytecode => vlie_declaration_index::is_friend_archive(db, view, tid),
        _ => true,
    }
}

fn alias_visibility<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    alias: TypeAliasLoc<'db>,
) -> Visibility {
    match alias {
        TypeAliasLoc::Source { file, item_index } => super::source_type_alias(db, file, item_index)
            .map_or(Visibility::Public, |item| item.visibility),
        TypeAliasLoc::Member { .. } => super::source_alias_item(db, alias)
            .map_or(Visibility::Public, |(_, item)| item.visibility),
        TypeAliasLoc::Library { facade, index } => type_decl_in(db, view, facade)
            .kotlin_type_aliases()
            .get(index as usize)
            .map_or(Visibility::Public, |item| {
                super::kotlin_visibility(item.visibility)
            }),
    }
}

/// Whether a file of `view` can access `alias`, which the library facade
/// `facade` holds.
pub(super) fn library_alias_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    facade: TypeId<'db>,
    alias: TypeAliasLoc<'db>,
) -> bool {
    match alias_visibility(db, view, alias) {
        Visibility::Private => false,
        Visibility::Internal => vlie_declaration_index::is_friend_archive(db, view, facade),
        _ => true,
    }
}

fn file_package(db: &dyn Db, file: FileId) -> Option<SmolStr> {
    let source = db.lookup_file(file)?;
    let header = file_header(db, source);
    Some(
        header
            .package
            .as_ref()
            .map(|pkg| dotted(pkg.segments()))
            .unwrap_or_default(),
    )
}

/// The class `path` names from its package down, each class declared in the one
/// before it. The longest package goes first, as in kotlinc. An import there
/// tries no package shorter than the longest that exists, but whether one
/// exists is known here for the whole workspace and not for one compilation, so
/// a shorter one still answers.
pub(super) fn declared_class_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &[Name],
    accepts: Accepts,
) -> Option<TypeId<'db>> {
    let accepts = accepts.for_qualifier();
    let site = AccessSite {
        from,
        enclosing: &[],
        in_subclass: false,
        accepts,
    };
    (0..path.len()).rev().find_map(|split| {
        let (top, nested) = path[split..].split_first()?;
        let package = dotted(&path[..split]);
        let top = package_class(db, view, from, &package, top.as_str(), accepts)?;
        nested.iter().try_fold(top, |owner, segment| {
            declared_class_visible(db, view, site, owner, segment.as_str())
        })
    })
}

/// The class of `package` that a qualified name starts with, a modeled Kotlin
/// builtin included when no library supplies it.
pub(super) fn qualifier_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
    accepts: Accepts,
) -> Option<TypeId<'db>> {
    package_classifier(db, view, from, package, name, accepts.for_qualifier())?.as_class()
}
