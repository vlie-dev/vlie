// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct supertypes and member types, resolved from written declarations.
//!
//! `supertypes::source_supertypes` is the one tracked query: it resolves
//! the clauses of a class through the header of its file and the classes
//! around it. Member types are walks over its memos. Resolving a clause can
//! look up a member type through the class the clause belongs to, so the
//! query iterates to a fixed point.

mod nested;
mod scopes;
mod supertypes;

use std::sync::Arc;

use smallvec::SmallVec;
use vlie_core::FileId;
use vlie_declaration_index::{ClassViewKey, DeclarationResolver, DirectSupertypes, SourceView};
use vlie_salsa::{Db, DeclOrigin, Name, TypeId};

pub(crate) use nested::declared_member;
pub use nested::is_inherited_nested_accessible;
pub use nested::{inherited_nested_types_in, resolve_nested_type_in};
pub use scopes::body_scopes;
pub use scopes::class_in_expression;
pub(crate) use scopes::{body_enclosing_type_params, body_resolve_type_ref, java_scope_name};
pub(crate) use supertypes::body_supertype_type_refs;

// The JVM projection, typealias expansion and the bounds of a source
// declaration sit below this crate and read these answers. They keep to the
// declared view: a projection that read another would depend on itself.
inventory::submit! {
    DeclarationResolver {
        class_named: scopes::class_named,
        unaugmented_class_named: scopes::unaugmented_class_named,
        unaugmented_nested_class_named: |db, view, owner, name| resolve_nested_type_in(db, view, owner, name).type_id(),
        unaugmented_java_scope_head: crate::receivers::unaugmented_java_scope_head,
        supertypes: |db, view, class| direct_supertypes_in(db, view.declared(), class),
    }
}

/// The interfaces a Kotlin class implements through delegation, resolved in
/// the same header scope as its other supertype clauses.
pub fn delegated_interfaces<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let local;
    let item = match owner.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).and_then(|source| {
            let tree = vlie_declaration_index::declarations_in(db, view.declared(), source);
            vlie_declaration_index::class_item_for_fqn(tree, owner.fqn_ref(db))
        }),
        DeclOrigin::Local { .. } => {
            local = vlie_hir_queries::local_class_item(db, owner);
            local.as_ref()
        }
        _ => None,
    };
    let Some(item) = item else {
        return Vec::new();
    };
    if item.delegates.is_empty() {
        return Vec::new();
    }
    let enclosing = std::iter::successors(
        vlie_declaration_index::enclosing_class_type_id(db, owner),
        |&class| vlie_declaration_index::enclosing_class_type_id(db, class),
    )
    .collect::<Vec<_>>();
    let names = item
        .type_params
        .iter()
        .map(|param| param.name.as_str())
        .collect::<Vec<_>>();
    item.delegates
        .iter()
        .filter_map(|ty| {
            let resolved = match owner.origin(db) {
                DeclOrigin::Source(file) => scopes::class_named(
                    db,
                    vlie_declaration_index::TypeScope::for_header(
                        db, file, owner, &enclosing, &names,
                    ),
                    ty,
                ),
                _ => scopes::body_resolve_type_ref(db, owner, ty),
            }?;
            Some(vlie_declaration_index::canonical_in_view(
                db, view, resolved,
            ))
        })
        .collect()
}

/// The direct superclass, as the declaration's file resolves its clause.
/// A bytecode declaration reads its superclass from its stub.
pub fn resolved_superclass<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<TypeId<'db>> {
    resolved_superclass_in(db, view_of(db, owner), owner)
}

/// [`resolved_superclass`] as `view` reads it.
pub fn resolved_superclass_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Option<TypeId<'db>> {
    direct_supertypes_in(db, view, owner).superclass
}

/// The direct interfaces, in declaration order, resolved in the same scope
/// as the superclass. Unresolved names contribute no edge.
pub fn resolved_interfaces<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Arc<[TypeId<'db>]> {
    resolved_interfaces_in(db, view_of(db, owner), owner)
}

/// [`resolved_interfaces`] as `view` reads them.
pub fn resolved_interfaces_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Arc<[TypeId<'db>]> {
    direct_supertypes_in(db, view, owner).interfaces
}

/// Whether every written direct supertype edge of `owner` resolved.
pub fn resolved_supertypes_complete<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> bool {
    direct_supertypes_in(db, view_of(db, owner), owner).complete
}

/// The unique member type declared or inherited by `owner` under `name`.
/// An inaccessible, missing or ambiguous inherited name has no answer.
pub fn resolved_nested_type<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Option<TypeId<'db>> {
    resolve_nested_type_in(db, view_of(db, owner), owner, &name.text(db)).type_id()
}

/// Every distinct member type declared or inherited by `owner` under `name`.
/// A declared member returns a single entry; more than one entry indicates
/// an ambiguous inherited member type (JLS 8.5).
pub fn resolved_nested_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Arc<[TypeId<'db>]> {
    let view = view_of(db, owner);
    let name = name.text(db);
    if let Some(member) = nested::declared_member(db, view, owner, &name) {
        return Arc::from([member]);
    }
    inherited_nested_types_in(db, view, owner, &name)
        .iter()
        .map(|&(id, _)| id)
        .collect()
}

/// Direct superclass followed by direct interfaces of `owner`.
pub(crate) fn resolved_direct_supertypes<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> SmallVec<[TypeId<'db>; 2]> {
    let edges = direct_supertypes_in(db, view_of(db, owner), owner);
    let mut out =
        SmallVec::with_capacity(usize::from(edges.superclass.is_some()) + edges.interfaces.len());
    if let Some(superclass) = edges.superclass {
        out.push(superclass);
    }
    out.extend(edges.interfaces.iter().copied());
    out
}

pub(super) fn source_file(db: &dyn Db, owner: TypeId<'_>) -> Option<FileId> {
    match owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => Some(file),
        _ => None,
    }
}

pub(super) fn view_of<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> ClassViewKey<'db> {
    source_file(db, owner).map_or(ClassViewKey::POOL, |file| ClassViewKey::of_file(db, file))
}

/// The direct supertypes of `owner` as `view` reads them.
///
/// The clauses resolve in the declaring file, whoever reads them. The view
/// then decides which copy of a class file is read, which class stands for
/// one that its compilation reads elsewhere, and whether a Kotlin class is
/// read as its class file, whose implicit supertypes are Java's.
pub fn direct_supertypes_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> DirectSupertypes<'db> {
    let Some(file) = source_file(db, owner) else {
        return vlie_declaration_index::type_decl_in(db, view, owner)
            .binary_supertypes(db)
            .unwrap_or_default();
    };
    let jvm = view.source_view() == SourceView::Jvm
        && matches!(owner.origin(db), DeclOrigin::Source(_))
        && db
            .lookup_file(file)
            .is_some_and(|source| source.language(db).is_kotlin());
    let source_view = if view.source_view() == SourceView::Unaugmented {
        SourceView::Unaugmented
    } else if jvm {
        SourceView::Jvm
    } else {
        SourceView::Declared
    };
    let mut supertypes = supertypes::source_supertypes(db, owner, source_view);
    if vlie_declaration_index::has_reader_dependent_sources(db) {
        let read = |class| vlie_declaration_index::canonical_in_view(db, view, class);
        supertypes.superclass = supertypes.superclass.map(read);
        supertypes.interfaces = supertypes.interfaces.iter().copied().map(read).collect();
    }
    supertypes
}

/// The Kotlin class that the class `java` is as well to `view`'s reader when
/// that is Kotlin and `java` is a mapped type it reads by its members: a
/// `java.util.List` is a `MutableList`. `None` when no library declares it.
/// `java.lang.Object` has none, since every type is an `Any`.
pub fn kotlin_side<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    java: TypeId<'db>,
) -> Option<TypeId<'db>> {
    let fqn = java.fqn_ref(db);
    if view.source_view() != SourceView::Declared || !fqn.package.starts_with("java.") {
        return None;
    }
    let dotted = format!("{}.{}", fqn.package, fqn.class_path.join("."));
    if dotted == "java.lang.Object" {
        return None;
    }
    let mapped = vlie_metadata_kotlin::kotlin_inherited_name(&dotted)?;
    mapped_kotlin_class(db, view, mapped, |package, name| {
        vlie_declaration_index::resolve_type_id_in_view(db, view, package, name)
    })
}

/// The class the dotted Kotlin name `mapped` of a mapped type names, `top`
/// giving the top-level class of a package and a simple name:
/// `kotlin.collections.MutableMap.MutableEntry` is the class `MutableEntry`
/// nested in the `MutableMap` that `top` gives.
pub fn mapped_kotlin_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    mapped: &str,
    top: impl FnOnce(&str, &str) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    // The package is the leading lowercase segments.
    let start = mapped.find(|c: char| c.is_ascii_uppercase())?;
    let package = mapped[..start].trim_end_matches('.');
    let mut classes = mapped[start..].split('.');
    let outer = top(package, classes.next()?)?;
    classes.try_fold(outer, |class, name| {
        vlie_declaration_index::declared_nested_type_id_in(db, view, class, name)
    })
}
