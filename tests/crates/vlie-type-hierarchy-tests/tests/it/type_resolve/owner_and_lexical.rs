// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for resolve_type_ref_with_owner and lexical nested type resolution.

use super::*;

#[test]
fn resolve_type_ref_with_owner_covers_own_tp_shadowing_siblings_qualified_and_member_alias() {
    let mut db = TestDb::new();
    let (jsf, jfile) = db.add_java(
        "package p;\n\
         class Item {}\n\
         class Box<T> {}\n\
         class Base { static class Inherited {} }\n\
         class Queue<E> extends Base {\n\
             static class Item {}\n\
             class Left {\n\
                 class Deep {}\n\
             }\n\
             class Right {}\n\
         }\n",
    );
    let (ksf, kfile) = db.add_kotlin(
        "package k\n\
         class Payload\n\
         class Holder<T> {\n\
             typealias Alias = Payload\n\
             typealias BadCycle = BadCycle\n\
             inner class Inner\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();

    let jview = ClassViewKey::of_file(db, jfile);
    let jfim = file_import_map(db, jsf);
    let pkg_item = resolve_type_id_in_view(db, jview, "p", "Item").unwrap();
    let box_tid = resolve_type_id_in_view(db, jview, "p", "Box").unwrap();
    let base_tid = resolve_type_id_in_view(db, jview, "p", "Base").unwrap();
    let inherited = declared_nested_type_id_in(db, jview, base_tid, "Inherited").unwrap();
    let queue = resolve_type_id_in_view(db, jview, "p", "Queue").unwrap();
    let queue_item = declared_nested_type_id_in(db, jview, queue, "Item").unwrap();
    let left = declared_nested_type_id_in(db, jview, queue, "Left").unwrap();
    let deep = declared_nested_type_id_in(db, jview, left, "Deep").unwrap();
    let right = declared_nested_type_id_in(db, jview, queue, "Right").unwrap();

    // `owner: None` resolves same-package top-level `p.Item`.
    let item_ref = TypeRef::named([], Name::new("Item"));
    assert!(matches!(
        resolve_type_ref_with_owner(db, &jfim, &item_ref, None).kind(db),
        TypeKind::Applied { base, .. } if *base == pkg_item
    ));

    // `owner: Some(Queue)` resolves nested `Queue.Item`, shadowing same-package `p.Item`.
    assert!(matches!(
        resolve_type_ref_with_owner(db, &jfim, &item_ref, Some(queue)).kind(db),
        TypeKind::Applied { base, .. } if *base == queue_item
    ));

    // Inherited nested type from `Base`.
    assert!(matches!(
        resolve_type_ref_with_owner(
            db,
            &jfim,
            &TypeRef::named([], Name::new("Inherited")),
            Some(queue),
        )
        .kind(db),
        TypeKind::Applied { base, .. } if *base == inherited
    ));

    // Own type parameter `E` directly and inside `Box<E>`.
    let e_ty =
        resolve_type_ref_with_owner(db, &jfim, &TypeRef::named([], Name::new("E")), Some(queue));
    assert_eq!(
        e_ty,
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: queue,
                index: 0,
            },
            Nullability::Unknown,
        )
    );
    let box_of_e = named_ref(
        &[],
        "Box",
        vec![TypeRef::named([], Name::new("E"))],
        Nullability::Unknown,
    );
    assert_eq!(
        resolve_type_ref_with_owner(db, &jfim, &box_of_e, Some(queue)),
        applied(
            db,
            box_tid,
            vec![TypeArg::Invariant(e_ty)],
            None,
            Nullability::Unknown,
        )
    );

    // Sibling nested type: inside `Queue.Left`, bare `Right` resolves to `Queue.Right` (with outer `Queue<E>`).
    let sibling_right = resolve_type_ref_with_owner(
        db,
        &jfim,
        &TypeRef::named([], Name::new("Right")),
        Some(left),
    );
    assert!(matches!(
        sibling_right.kind(db),
        TypeKind::Applied { base, outer: Some(o), .. }
            if *base == right
                && matches!(o.kind(db), TypeKind::Applied { base: ob, .. } if *ob == queue)
    ));

    // Enclosing class type parameter `E` from inside `Queue.Left`.
    assert_eq!(
        resolve_type_ref_with_owner(db, &jfim, &TypeRef::named([], Name::new("E")), Some(left)),
        e_ty
    );

    // Qualified nested type reachable only via lexical scope: from `Queue.Right`, `Left.Deep`.
    let left_deep = resolve_type_ref_with_owner(
        db,
        &jfim,
        &TypeRef::named([Name::new("Left")], Name::new("Deep")),
        Some(right),
    );
    assert!(matches!(
        left_deep.kind(db),
        TypeKind::Applied { base, .. } if *base == deep
    ));

    // Lexical head shadows outer names: `Left.Missing` resolves to Error.
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &jfim,
            &TypeRef::named([Name::new("Left")], Name::new("Missing")),
            Some(right),
        ),
        Type::new_error(db)
    );

    // TypeRef::TypeVariable with owner resolves own & enclosing class TPs; None or unknown -> Error.
    let tv_e = TypeRef::TypeVariable {
        name: Name::new("E"),
        nullable: Nullability::NotNull,
    };
    assert_eq!(
        resolve_type_ref_with_owner(db, &jfim, &tv_e, Some(queue)),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: queue,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        resolve_type_ref_with_owner(db, &jfim, &tv_e, Some(left)),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: queue,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        resolve_type_ref_with_owner(db, &jfim, &tv_e, None),
        Type::new_error(db)
    );
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &jfim,
            &TypeRef::TypeVariable {
                name: Name::new("UnknownTP"),
                nullable: Nullability::NotNull,
            },
            Some(queue),
        ),
        Type::new_error(db)
    );

    // Compound forms under resolve_type_ref_with_owner: Array, Annotated, DefinitelyNonNull, Function, Wildcard, Intersection, Error.
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &jfim,
            &TypeRef::Array {
                element: Box::new(TypeRef::named([], Name::new("E"))),
                nullable: Nullability::NotNull,
            },
            Some(queue),
        ),
        Type::new(db, TypeKind::Array(e_ty), Nullability::NotNull)
    );
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &jfim,
            &TypeRef::Wildcard {
                bound: Some((
                    WildcardBound::Extends,
                    Box::new(TypeRef::named([], Name::new("E")))
                )),
            },
            Some(queue),
        ),
        e_ty
    );
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &jfim,
            &TypeRef::Intersection(Box::new([
                TypeRef::named([], Name::new("E")),
                TypeRef::named([], Name::new("Item")),
            ])),
            Some(queue),
        ),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([
                e_ty,
                applied(db, queue_item, Vec::new(), None, Nullability::Unknown),
            ])),
            Nullability::Unknown,
        )
    );
    assert_eq!(
        resolve_type_ref_with_owner(db, &jfim, &TypeRef::Error, Some(queue)),
        Type::new_error(db)
    );

    // Kotlin member typealias on owner and enclosing class, plus cyclic member alias termination.
    let kview = ClassViewKey::of_file(db, kfile);
    let kfim = file_import_map(db, ksf);
    let payload = resolve_type_id_in_view(db, kview, "k", "Payload").unwrap();
    let holder = resolve_type_id_in_view(db, kview, "k", "Holder").unwrap();
    let holder_inner = declared_nested_type_id_in(db, kview, holder, "Inner").unwrap();

    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &kfim,
            &named_ref(&[], "Alias", Vec::new(), Nullability::NotNull),
            Some(holder),
        ),
        bare(db, payload)
    );
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &kfim,
            &named_ref(&[], "Alias", Vec::new(), Nullability::NotNull),
            Some(holder_inner),
        ),
        bare(db, payload)
    );
    assert_eq!(
        resolve_type_ref_with_owner(
            db,
            &kfim,
            &named_ref(&[], "BadCycle", Vec::new(), Nullability::NotNull),
            Some(holder),
        ),
        Type::new_error(db)
    );
}

#[test]
fn resolve_nested_in_lexical_scope_walks_from_local_and_anonymous_to_named_enclosing_class() {
    // Regression test: `resolve_nested_in_lexical_scope` on a local class
    // nested inside a named class must climb through `lexically_enclosing_class`
    // to find `Outer.Nested` (`DeclOrigin::Source`) instead of fabricating a
    // bogus `DeclOrigin::Local` `TypeId`.
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             static class Nested {}\n\
             void m() {\n\
                 class Local {\n\
                     class LocalMember {}\n\
                 }\n\
                 new Object() {\n\
                     class AnonMember {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let fim = file_import_map(db, sf);

    let outer = resolve_type_id_in_view(db, view, "p", "Outer").unwrap();
    let outer_nested = declared_nested_type_id_in(db, view, outer, "Nested").unwrap();

    let (func, bwsm) = file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            (!bwsm.body.local_classes.is_empty()).then_some((f, bwsm))
        })
        .expect("Outer.m");
    let find_local = |name: &str| {
        let idx = bwsm
            .body
            .local_classes
            .iter()
            .position(|c| c.name.as_str() == name)
            .unwrap() as u32;
        local_class_type_id(db, &bwsm.body, func, idx).unwrap()
    };
    let local_tid = find_local("Local");
    let local_member_tid = find_local("LocalMember");
    let anon_tid = anonymous_class_type_id(db, func, 0);
    let anon_member_tid = find_local("AnonMember");

    let nested_ref = TypeRef::named([], Name::new("Nested"));

    // From Local, Local.LocalMember, Anon, and Anon.AnonMember: all must resolve
    // `Nested` to `Outer.Nested` with `DeclOrigin::Source(file)`.
    for owner in [local_tid, local_member_tid, anon_tid, anon_member_tid] {
        let resolved = resolve_type_ref_with_owner(db, &fim, &nested_ref, Some(owner));
        assert!(
            matches!(
                resolved.kind(db),
                TypeKind::Applied { base, .. }
                    if *base == outer_nested && matches!(base.origin(db), DeclOrigin::Source(f) if f == file)
            ),
            "owner {owner:?} must resolve `Nested` to Outer.Nested (DeclOrigin::Source), got {resolved:?}"
        );
    }

    // And Local's own member class `LocalMember` still resolves directly on `Local`.
    let local_member_resolved = resolve_type_ref_with_owner(
        db,
        &fim,
        &TypeRef::named([], Name::new("LocalMember")),
        Some(local_tid),
    );
    assert!(matches!(
        local_member_resolved.kind(db),
        TypeKind::Applied { base, .. } if *base == local_member_tid
    ));
}
