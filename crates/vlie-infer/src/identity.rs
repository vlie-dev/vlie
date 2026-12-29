// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac's `identity` lint reads (JEP 390): the classes the JDK marks
//! value-based (`@jdk.internal.ValueBased`), the type parameters and
//! parameters it marks as needing an object with identity
//! (`@jdk.internal.RequiresIdentity`), and whether a type gives such a type
//! parameter a value-based class (`Check.RequiresIdentityVisitor`).
//!
//! A class file says both through its annotations, which the stub reader
//! keeps. A source declaration says them through annotations whose names
//! its scope resolves, which javac honors once `jdk.internal` is exported to
//! the code (`Annotate`); `ct.sym` doesn't hold the two annotation types, so
//! a name that resolves to no type counts when it is written
//! `jdk.internal.X` or imported from `jdk.internal`.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Type, TypeArg, TypeKind};

/// Whether `class` is value-based: its class file carries
/// `@jdk.internal.ValueBased`, or its source declaration is annotated with
/// it (javac's `VALUE_BASED` flag). A library class is read through `view`
/// (ADR-0620).
pub fn is_value_based<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> bool {
    let decl = vlie_def::type_decl_in(db, view, class);
    if decl.is_value_based(db) {
        return true;
    }
    matches!(class.origin(db), DeclOrigin::Source(_))
        && decl
            .annotations(db)
            .iter()
            .any(|a| names_annotation(db, class, Some(class), a, "jdk.internal", "ValueBased"))
}

/// Whether the type parameter at `index` of `owner`, a class or the owner
/// of a method's type parameters, is marked `@jdk.internal.RequiresIdentity`.
pub fn type_param_requires_identity<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: usize,
) -> bool {
    let decl = vlie_def::type_decl_in(db, view, owner);
    if decl.type_param_requires_identity(db, index) {
        return true;
    }
    let annotations = decl.type_param_annotations(db, index);
    if annotations.is_empty() {
        return false;
    }
    let scope = match owner.origin(db) {
        DeclOrigin::Source(_) => Some(owner),
        DeclOrigin::MethodTypeParams {
            file,
            top_level,
            nesting,
            ..
        } => db.lookup_file(file).map(|sf| {
            let tree = vlie_def::queries::item_tree(db, sf);
            let loc = vlie_def::ItemLoc { top_level, nesting };
            TypeId::new(
                db,
                DeclOrigin::Source(file),
                vlie_def::compute_fqn(file, tree, &loc),
            )
        }),
        _ => None,
    };
    annotations
        .iter()
        .any(|a| names_annotation(db, owner, scope, a, "jdk.internal", "RequiresIdentity"))
}

/// Whether the parameter at `param` of the method or constructor at
/// `member_index` of `owner` is marked `@jdk.internal.RequiresIdentity`
/// (javac's `REQUIRES_IDENTITY` flag), as the analysis of `from` lists
/// `owner`'s members (ADR-0571).
pub fn param_requires_identity(
    db: &dyn Db,
    from: vlie_salsa::FileId,
    owner: TypeId<'_>,
    member_index: u32,
    param: usize,
) -> bool {
    if vlie_def::type_decl_from(db, from, owner).member_param_requires_identity(
        db,
        member_index,
        param,
    ) {
        return true;
    }
    let annotations = match owner.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).and_then(|sf| {
            let tree = vlie_def::declarations_in(db, vlie_def::ClassViewKey::of_file(db, from), sf);
            let loc = vlie_def::locate_class_path(tree, &owner.fqn(db).class_path)?;
            let class = vlie_def::navigate_class_item(tree, &loc)?;
            let params = match class.members.get(member_index as usize)? {
                vlie_def::MemberItem::Method(m) => &m.params,
                vlie_def::MemberItem::Constructor(c) => &c.params,
                _ => return None,
            };
            Some(params.get(param)?.annotations.clone())
        }),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            vlie_hir::local_or_anon_member_method(db, owner, member_index)
                .and_then(|m| Some(m.params.get(param)?.annotations.clone()))
        }
        _ => None,
    };
    let scope = matches!(owner.origin(db), DeclOrigin::Source(_)).then_some(owner);
    annotations.is_some_and(|annotations| {
        annotations
            .iter()
            .any(|a| names_annotation(db, owner, scope, a, "jdk.internal", "RequiresIdentity"))
    })
}

/// The value-based class `ty` gives a type parameter that requires
/// identity, read as javac's `RequiresIdentityVisitor` reads a type: a
/// class type's own arguments and those of its enclosing type, a wildcard's
/// bound, an array's element type, and the upper bound of a type variable
/// with one bound or of a captured variable, and its lower bound. Only an
/// argument that is itself a value-based class counts; a wildcard or a type
/// variable bounded by one doesn't. An intersection is never read, as javac
/// reads its class type's own arguments, which it has none of.
pub fn value_based_where_identity_expected<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    visit(db, view, ty, &mut FxHashSet::default())
}

fn visit<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    seen: &mut FxHashSet<Type<'db>>,
) -> Option<Type<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => {
            for (index, arg) in args.iter().enumerate() {
                if let TypeArg::Invariant(arg) = arg
                    && is_value_based_class(db, view, *arg)
                    && type_param_requires_identity(db, view, *base, index)
                {
                    return Some(*arg);
                }
            }
            outer.and_then(|o| visit(db, view, o, seen)).or_else(|| {
                args.iter().find_map(|arg| match arg {
                    TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                        visit(db, view, *t, seen)
                    }
                    TypeArg::Star => None,
                })
            })
        }
        TypeKind::Array(element) => visit(db, view, *element, seen),
        TypeKind::TypeParam { owner, index } => {
            if !seen.insert(ty) {
                return None;
            }
            match crate::declared_bounds::declared_bounds_as_written(db, view, *owner, *index)?
                .as_slice()
            {
                [bound] => visit(db, view, *bound, seen),
                _ => None,
            }
        }
        TypeKind::Captured { lower, .. } => {
            if !seen.insert(ty) {
                return None;
            }
            visit(db, view, ty.captured_upper(db)?, seen)
                .or_else(|| lower.and_then(|l| visit(db, view, l, seen)))
        }
        TypeKind::Alias { expansion, .. } => visit(db, view, *expansion, seen),
        _ => None,
    }
}

/// Whether `ty` is a class type whose class is value-based, as javac's
/// `Type.isValueBased` asks: never a type variable, a wildcard or an array.
pub fn is_value_based_class<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => is_value_based(db, view, *base),
        TypeKind::Alias { expansion, .. } => is_value_based_class(db, view, *expansion),
        _ => false,
    }
}

/// Whether `annotation`, written on a declaration of `owner`, names
/// `<package>.<simple>`: its name resolves there in the scope of `scope`,
/// or, resolving to no type, it is written qualified by `package` or bare
/// under a single-type or on-demand import from it.
pub(crate) fn names_annotation(
    db: &dyn Db,
    owner: TypeId<'_>,
    scope: Option<TypeId<'_>>,
    annotation: &vlie_def::Annotation,
    package: &str,
    simple: &str,
) -> bool {
    if annotation.name.as_str() != simple {
        return false;
    }
    let qualifier = annotation.qualifier.clone().unwrap_or_default();
    let type_ref = vlie_def::TypeRef::named(qualifier.clone(), annotation.name.clone());
    if let Some(resolved) =
        scope.and_then(|scope| vlie_resolve::resolve_type_ref_in_class(db, scope, &type_ref))
    {
        let fqn = resolved.fqn(db);
        return fqn.package.as_str() == package
            && fqn.class_path.len() == 1
            && fqn.class_path[0].as_str() == simple;
    }
    let is_package = |path: &[vlie_def::Name]| {
        path.iter()
            .map(|segment| segment.as_str())
            .eq(package.split('.'))
    };
    if !qualifier.is_empty() {
        return is_package(&qualifier);
    }
    let (DeclOrigin::Source(file)
    | DeclOrigin::MethodTypeParams { file, .. }
    | DeclOrigin::Local { file, .. }
    | DeclOrigin::Anonymous { file, .. }) = owner.origin(db)
    else {
        return false;
    };
    let Some(sf) = db.lookup_file(file) else {
        return false;
    };
    vlie_def::queries::item_tree(db, sf)
        .imports
        .iter()
        .any(|import| match import {
            vlie_def::ImportItem::Named {
                path, alias: None, ..
            } => path
                .split_last()
                .is_some_and(|(last, prefix)| last.as_str() == simple && is_package(prefix)),
            vlie_def::ImportItem::Star { path, .. } => is_package(path),
            _ => false,
        })
}
