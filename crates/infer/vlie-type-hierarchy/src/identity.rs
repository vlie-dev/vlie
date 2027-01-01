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
use vlie_type_model::{Type, TypeArg, TypeKind};

/// Whether `class` is value-based: its class file carries
/// `@jdk.internal.ValueBased`, or its source declaration is annotated with
/// it (javac's `VALUE_BASED` flag). A library class is read through `view`
/// (ADR-0620).
pub fn is_value_based<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> bool {
    let decl = vlie_declaration_index::type_decl_in(db, view, class);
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
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: usize,
) -> bool {
    let decl = vlie_declaration_index::type_decl_in(db, view, owner);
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
            let tree = vlie_item_tree::queries::item_tree(db, sf);
            let loc = vlie_declaration_types::ItemLoc { top_level, nesting };
            TypeId::new(
                db,
                DeclOrigin::Source(file),
                vlie_declaration_index::compute_fqn(file, tree, &loc),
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
    if vlie_declaration_index::type_decl_from(db, from, owner).member_param_requires_identity(
        db,
        member_index,
        param,
    ) {
        return true;
    }
    let check = |scope: Option<TypeId<'_>>, member: &vlie_item_tree::MemberItem| -> bool {
        let params = match member {
            vlie_item_tree::MemberItem::Method(m) => &m.params,
            vlie_item_tree::MemberItem::Constructor(c) => &c.params,
            _ => return false,
        };
        params.get(param).is_some_and(|p| {
            p.annotations
                .iter()
                .any(|a| names_annotation(db, owner, scope, a, "jdk.internal", "RequiresIdentity"))
        })
    };
    match owner.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).is_some_and(|sf| {
            let tree = vlie_declaration_index::declarations_in(db, vlie_declaration_index::ClassViewKey::of_file(db, from), sf);
            let Some(loc) = vlie_declaration_index::locate_class_path(tree, &owner.fqn_ref(db).class_path) else {
                return false;
            };
            let Some(class) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
                return false;
            };
            class
                .members
                .get(member_index as usize)
                .is_some_and(|member| check(Some(owner), member))
        }),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            vlie_hir_queries::local_or_anon_members(db, owner).is_some_and(|members| {
                members
                    .get(member_index as usize)
                    .is_some_and(|member| check(None, member))
            })
        }
        _ => false,
    }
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
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    const MAX_DEPTH: usize = 64;
    let mut seen = FxHashSet::default();
    let mut work = vec![(ty, 0usize)];
    while let Some((cur, depth)) = work.pop() {
        if depth >= MAX_DEPTH || !seen.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::Applied { base, args, outer } => {
                for (index, arg) in args.iter().enumerate() {
                    if let TypeArg::Invariant(arg) = arg
                        && is_value_based_class(db, view, *arg)
                        && type_param_requires_identity(db, view, *base, index)
                    {
                        return Some(*arg);
                    }
                }
                for arg in args.iter().rev() {
                    if let Some(inner) = arg.inner() {
                        work.push((inner, depth + 1));
                    }
                }
                if let Some(outer) = outer {
                    work.push((*outer, depth + 1));
                }
            }
            TypeKind::Array(element) => {
                work.push((*element, depth + 1));
            }
            TypeKind::TypeParam { owner, index } => {
                if let Some(bounds) =
                    crate::declared_bounds::declared_bounds_as_written(db, view, *owner, *index)
                    && let [bound] = bounds.as_slice()
                {
                    work.push((*bound, depth + 1));
                }
            }
            TypeKind::Captured { lower, .. } => {
                if let Some(lower) = lower {
                    work.push((*lower, depth + 1));
                }
                if let Some(upper) = cur.captured_upper(db) {
                    work.push((upper, depth + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether `ty` is a class type whose class is value-based, as javac's
/// `Type.isValueBased` asks: never a type variable, a wildcard or an array.
pub fn is_value_based_class<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => is_value_based(db, view, *base),
        _ => false,
    }
}

fn origin_file(mut origin: &DeclOrigin) -> Option<vlie_salsa::FileId> {
    loop {
        match origin {
            DeclOrigin::Source(file)
            | DeclOrigin::MethodTypeParams { file, .. }
            | DeclOrigin::Local { file, .. }
            | DeclOrigin::Anonymous { file, .. } => return Some(*file),
            DeclOrigin::InnerMethodTypeParams { class_origin, .. } => {
                origin = class_origin;
            }
            _ => return None,
        }
    }
}

/// Whether `annotation`, written on a declaration of `owner`, names
/// `<package>.<simple>`: its name resolves there in the scope of `scope`,
/// or, resolving to no type, it is written qualified by `package` or bare
/// under a same-package declaration or single-type or on-demand import from it.
pub fn names_annotation(
    db: &dyn Db,
    owner: TypeId<'_>,
    scope: Option<TypeId<'_>>,
    annotation: &vlie_item_tree::Annotation,
    package: &str,
    simple: &str,
) -> bool {
    if annotation.name.as_str() != simple {
        return false;
    }
    let qualifier = annotation.qualifier.as_deref().unwrap_or(&[]);
    if let Some(scope) = scope {
        let type_ref = vlie_item_tree::TypeRef::named(
            Box::<[vlie_item_tree::Name]>::from(qualifier),
            annotation.name.clone(),
        );
        if let Some(resolved) = vlie_name_resolution::resolve_type_ref_in_class(db, scope, &type_ref) {
            let fqn = resolved.fqn_ref(db);
            return fqn.package.as_str() == package
                && fqn.class_path.len() == 1
                && fqn.class_path[0].as_str() == simple;
        }
    }
    let is_package = |path: &[vlie_item_tree::Name]| {
        path.iter()
            .map(|segment| segment.as_str())
            .eq(package.split('.'))
    };
    if !qualifier.is_empty() {
        return is_package(qualifier);
    }
    let Some(file) = origin_file(owner.origin_ref(db)) else {
        return false;
    };
    let Some(sf) = db.lookup_file(file) else {
        return false;
    };
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let in_same_package = if package.is_empty() {
        tree.package.is_none()
    } else {
        tree.package
            .as_ref()
            .is_some_and(|pkg| is_package(pkg.segments()))
    };
    if in_same_package {
        return true;
    }
    tree.imports.iter().any(|import| match import {
        vlie_item_tree::ImportItem::Named {
            path, alias: None, ..
        } => path
            .split_last()
            .is_some_and(|(last, prefix)| last.as_str() == simple && is_package(prefix)),
        vlie_item_tree::ImportItem::Star { path, .. } => is_package(path),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_salsa::TestDb;
    use vlie_type_model::Nullability;

    use super::*;

    #[test]
    fn value_based_where_identity_expected_finds_nested_and_handles_deep_arrays() {
        let mut db = TestDb::new();
        let (_, file) = db.add_java(
            "@jdk.internal.ValueBased final class Val {}\n\
             class Plain {}\n\
             class Holder<@jdk.internal.RequiresIdentity T> {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let val_id = resolve_type_id_in_view(db, view, "", "Val").expect("Val");
        let plain_id = resolve_type_id_in_view(db, view, "", "Plain").expect("Plain");
        let holder_id = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");

        let val_ty = Type::new(
            db,
            TypeKind::Applied {
                base: val_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let plain_ty = Type::new(
            db,
            TypeKind::Applied {
                base: plain_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let holder_val = Type::new(
            db,
            TypeKind::Applied {
                base: holder_id,
                args: Box::new([TypeArg::Invariant(val_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let holder_plain = Type::new(
            db,
            TypeKind::Applied {
                base: holder_id,
                args: Box::new([TypeArg::Invariant(plain_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );

        assert_eq!(
            value_based_where_identity_expected(db, view, holder_val),
            Some(val_ty)
        );
        assert_eq!(
            value_based_where_identity_expected(
                db,
                view,
                Type::new(db, TypeKind::Array(holder_val), Nullability::NotNull)
            ),
            Some(val_ty)
        );
        assert_eq!(
            value_based_where_identity_expected(db, view, holder_plain),
            None
        );

        // Deeply nested arrays beyond the depth cap terminate cleanly.
        let mut deep = holder_val;
        for _ in 0..100 {
            deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
        }
        assert_eq!(value_based_where_identity_expected(db, view, deep), None);
    }

    #[test]
    fn param_requires_identity_detects_source_and_local_class_params() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (_, file) = db.add_java(
            "class Host {\n\
                 void top(@jdk.internal.RequiresIdentity Object a, Object b) {\n\
                     class Local {\n\
                         void inner(@jdk.internal.RequiresIdentity Object x, Object y) {}\n\
                     }\n\
                 }\n\
             }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let host = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
        assert!(param_requires_identity(db, file, host, 0, 0));
        assert!(!param_requires_identity(db, file, host, 0, 1));

        let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
        let bwsm = vlie_hir_queries::function_body(db, func);
        let local = vlie_hir_queries::local_class_type_id(db, &bwsm.body, func, 0).expect("Local");
        assert!(param_requires_identity(db, file, local, 0, 0));
        assert!(!param_requires_identity(db, file, local, 0, 1));
    }
}
