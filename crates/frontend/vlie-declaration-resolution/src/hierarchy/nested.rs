// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declared and inherited nested member-type resolution (JLS 8.5).

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_index::{ClassViewKey, NestedLookup, SourceView};
use vlie_item_tree::{Name as WrittenName, Visibility};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use super::{direct_supertypes_in, source_file};

/// The member type `name` that `owner`, a class of any kind, itself declares.
pub(crate) fn declared_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        vlie_hir_queries::local_or_anon_member_type(db, owner, name)
    } else {
        vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name)
    }
}

/// The package of `owner`. A body class's own name doesn't tell it.
fn package_of(db: &dyn Db, owner: TypeId<'_>) -> SmolStr {
    match owner.origin(db) {
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => db
            .lookup_file(file)
            .and_then(|file| {
                let header = vlie_item_tree::queries::file_header(db, file);
                let package = header.package.as_ref()?;
                let segments: Vec<&str> =
                    package.segments().iter().map(WrittenName::as_str).collect();
                Some(SmolStr::from(segments.join(".")))
            })
            .unwrap_or_default(),
        _ => owner.fqn(db).package,
    }
}

/// Whether `parent`, in `package` (and `parent_file`, if declared in source),
/// can inherit `member` under `view`.
///
/// For Java JVM views (`SourceView::Jvm`) or Java declaring files, Kotlin
/// `internal` member types are JVM `public`. For Kotlin views
/// (`SourceView::Declared`), `Visibility::Internal` checks
/// `can_read_internal` / `is_friend_archive`.
fn accessible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent_file: Option<FileId>,
    member: TypeId<'db>,
    package: &str,
) -> bool {
    let visibility = if matches!(member.origin(db), DeclOrigin::Local { .. }) {
        vlie_hir_queries::local_class_item(db, member).map(|class| class.visibility)
    } else {
        Some(vlie_declaration_index::type_decl_in(db, view.declared(), member).visibility(db))
    };
    match visibility {
        Some(Visibility::Private) | None => false,
        Some(Visibility::PackagePrivate) => package_of(db, member) == package,
        Some(Visibility::Internal)
            if view.source_view() == SourceView::Declared
                && parent_file.is_none_or(|file| {
                    db.lookup_file(file)
                        .is_none_or(|sf| sf.language(db).is_kotlin())
                }) =>
        {
            match member.origin(db) {
                DeclOrigin::Source(owner_file) => {
                    if let Some(from_file) = parent_file {
                        vlie_salsa::can_read_internal(db, from_file, owner_file)
                    } else if let (Some(from), Some(to)) = (
                        view.compilation(db),
                        db.file_compilations()
                            .and_then(|t| t.compilation_of(db, owner_file)),
                    ) {
                        vlie_salsa::can_read_internal_from(db, from, &to)
                    } else {
                        true
                    }
                }
                DeclOrigin::Bytecode => vlie_declaration_index::is_friend_archive(db, view, member),
                _ => true,
            }
        }
        _ => true,
    }
}

/// Whether `parent` can inherit `member` under `view`, for bulk member-type
/// enumeration in `visible_names`.
pub fn is_inherited_nested_accessible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    member: TypeId<'db>,
    parent_package: &str,
) -> bool {
    accessible(db, view, source_file(db, parent), member, parent_package)
}

/// The member type named `name` reachable *through* `parent` as `view` reads
/// it, following the supertypes when `parent` itself declares none.
///
/// A class inherits the member types of each direct supertype that its own
/// declarations don't hide (JLS 8.5), so a name two direct supertypes supply
/// as two different types is ambiguous and resolves to
/// [`NestedLookup::Absent`]; [`inherited_nested_types_in`] names them.
pub fn resolve_nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> NestedLookup<'db> {
    if let Some(member) = declared_member(db, view, parent, name) {
        return NestedLookup::Declared(member);
    }
    match inherited_nested_types_in(db, view, parent, name).as_slice() {
        [(type_id, declaring)] => NestedLookup::Inherited {
            type_id: *type_id,
            declaring: *declaring,
        },
        _ => NestedLookup::Absent,
    }
}

/// Every distinct member type named `name` that `parent` inherits, each with
/// the supertype declaring it: the union over `parent`'s direct supertypes of
/// the type each declares, or else inherits, under that name (JLS 8.5). One
/// entry is an ordinary inherited type, two or more an ambiguous name.
pub fn inherited_nested_types_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> {
    let supertypes: SmallVec<[TypeId<'db>; 4]> =
        direct_supertypes_in(db, view, parent).iter().collect();
    // Most classes extend nothing that has member types, so the package,
    // which only an accessible one needs, waits for the first supertype.
    if supertypes.is_empty() {
        return SmallVec::new();
    }
    let visited = FxHashSet::from_iter([parent]);
    walk_member_types(db, view, parent, &supertypes, name, visited)
}

/// Walk `supertypes` iteratively to collect every distinct accessible member
/// type named `name` inherited by `parent`, leaving out the classes `visited`
/// already holds.
fn walk_member_types<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    supertypes: &[TypeId<'db>],
    name: &str,
    mut visited: FxHashSet<TypeId<'db>>,
) -> SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> {
    let parent_file = source_file(db, parent);
    let package = package_of(db, parent);
    let mut found: SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> = SmallVec::new();
    let mut pending: Vec<TypeId<'db>> = supertypes.iter().rev().copied().collect();
    while let Some(class) = pending.pop() {
        if !visited.insert(class) {
            continue;
        }
        let Some(member) = declared_member(db, view, class, name) else {
            pending.extend(direct_supertypes_in(db, view, class).iter().rev());
            continue;
        };
        // A class inherits only the member types its own code can access
        // (JLS 8.5), and one it can't still hides whatever `class` would
        // inherit under the name: `Properties`, whose superclass `Hashtable`
        // declares a private `Entry`, has no member type `Entry`.
        if accessible(db, view, parent_file, member, &package)
            && !found.iter().any(|(id, _)| *id == member)
        {
            found.push((member, class));
        }
    }
    found
}
