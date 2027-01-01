// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Visibility and member-access filtering for Kotlin classifier lookup.

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use vlie_declaration_index::decl_queries::{
    ClassViewKey, ScopedTypeIndex, companion_type_id_in, declared_nested_type_id_in,
    enclosing_class_type_id, type_decl_in,
};
use vlie_declaration_index::declaration_resolver::{nested_type_in, supertypes_in};
use vlie_item_tree::item_tree::{Name, Visibility};
use vlie_item_tree::queries::file_header;

use super::lookup::ClassifierLookup;
use super::{TypeAliasLoc, declared_type_alias, dotted};

/// Access-check context for a member classifier lookup.
#[derive(Copy, Clone)]
pub(super) struct AccessSite<'a, 'db> {
    pub(super) from: FileId,
    pub(super) enclosing: &'a [TypeId<'db>],
    pub(super) in_subclass: bool,
    pub(super) include_inaccessible: bool,
}

/// Top-level class `(package, name)` for `from`.
///
/// Always prefers `from`'s own declarations first, then accessible
/// declarations. When `include_inaccessible` is `true`, falls back to an
/// inaccessible declaration when no accessible one matches so visibility
/// diagnostics (`K04004`) can report inaccessible types instead of unresolved
/// references.
pub(super) fn visible_package_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    name: &str,
    include_inaccessible: bool,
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
    if include_inaccessible && let Some(&any_source) = candidates.first() {
        return Some(any_source);
    }
    vlie_declaration_index::classpath_type_id_from(db, from, package, name).filter(|&tid| {
        include_inaccessible || top_level_class_visible(db, view, from, package, tid)
    })
}

fn top_level_class_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    package: &str,
    tid: TypeId<'db>,
) -> bool {
    if let DeclOrigin::Source(file) = tid.origin(db)
        && vlie_salsa::same_declaring_file(db, from, file)
    {
        return true;
    }
    match type_decl_in(db, view, tid).visibility(db) {
        Visibility::Public | Visibility::Protected => true,
        Visibility::Private => false,
        Visibility::Internal => internal_visible_from(db, view, from, tid),
        Visibility::PackagePrivate => file_package(db, from).as_deref() == Some(package),
    }
}

/// Member classifier `name` reached through a qualified receiver class `owner`:
/// nested class (declared or inherited) first, then a typealias declared by
/// `owner` itself (inherited aliases are not reachable via `Sub.Alias`).
pub(super) fn member_classifier_qualified<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<ClassifierLookup<'db>> {
    if let Some(nested) = member_nested_class_visible(db, view, site, owner, name) {
        return Some(ClassifierLookup::Class {
            type_id: nested,
            via_enclosing: None,
        });
    }
    let alias = declared_type_alias(db, view, owner, name)?;
    let vis = alias_visibility(db, view, alias);
    member_visible_from(db, view, site, owner, vis).then_some(ClassifierLookup::Alias(alias))
}

pub(super) fn member_nested_class_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    let nested = nested_type_in(db, view, owner, name)?;
    let declaring_owner = enclosing_class_type_id(db, nested).unwrap_or(owner);
    let vis = type_decl_in(db, view, nested).visibility(db);
    member_visible_from(db, view, site, declaring_owner, vis).then_some(nested)
}

/// Classifier `name` declared directly on `owner` and visible from `site`.
pub(super) fn declared_classifier_visible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    name: &str,
    via_enclosing: Option<TypeId<'db>>,
) -> Option<ClassifierLookup<'db>> {
    if let Some(nested) = declared_nested_type_id_in(db, view, owner, name) {
        let vis = type_decl_in(db, view, nested).visibility(db);
        if member_visible_from(db, view, site, owner, vis) {
            return Some(ClassifierLookup::Class {
                type_id: nested,
                via_enclosing,
            });
        }
    }
    let alias = declared_type_alias(db, view, owner, name)?;
    let vis = alias_visibility(db, view, alias);
    member_visible_from(db, view, site, owner, vis).then_some(ClassifierLookup::Alias(alias))
}

fn member_visible_from<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    site: AccessSite<'_, 'db>,
    owner: TypeId<'db>,
    vis: Visibility,
) -> bool {
    if site.include_inaccessible {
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

/// Class `path` names from its package down, using only declared nested
/// classes (reads no supertypes).
pub(super) fn declared_class_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &[Name],
    include_inaccessible: bool,
) -> Option<TypeId<'db>> {
    let site = AccessSite {
        from,
        enclosing: &[],
        in_subclass: false,
        include_inaccessible,
    };
    (0..path.len()).find_map(|split| {
        let top = visible_package_class(
            db,
            view,
            from,
            &dotted(&path[..split]),
            path[split].as_str(),
            include_inaccessible,
        )?;
        path[split + 1..].iter().try_fold(top, |owner, segment| {
            let nested = declared_nested_type_id_in(db, view, owner, segment.as_str())?;
            let vis = type_decl_in(db, view, nested).visibility(db);
            member_visible_from(db, view, site, owner, vis).then_some(nested)
        })
    })
}

/// Class `path` names from its package down, allowing inherited nested classes.
pub(super) fn inherited_class_path<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    from: FileId,
    path: &[Name],
    include_inaccessible: bool,
) -> Option<TypeId<'db>> {
    let site = AccessSite {
        from,
        enclosing: &[],
        in_subclass: false,
        include_inaccessible,
    };
    (0..path.len()).find_map(|split| {
        let top = visible_package_class(
            db,
            view,
            from,
            &dotted(&path[..split]),
            path[split].as_str(),
            include_inaccessible,
        )?;
        path[split + 1..].iter().try_fold(top, |owner, segment| {
            member_nested_class_visible(db, view, site, owner, segment.as_str())
        })
    })
}
