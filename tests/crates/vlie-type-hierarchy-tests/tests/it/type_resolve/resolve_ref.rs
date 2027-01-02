// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for resolve_type_ref_impl, Kotlin typealias expansion, and cycle/budget guards.

use super::*;

#[test]
fn resolve_type_ref_impl_covers_all_type_ref_variants_and_depth_guard() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class A {}\n\
         class B {}\n\
         class C {}\n\
         class Box<T> {}\n\
         class Outer<T> { class Inner {} }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let fim = file_import_map(db, sf);

    let a_tid = resolve_type_id(db, "p", "A").unwrap();
    let b_tid = resolve_type_id(db, "p", "B").unwrap();
    let c_tid = resolve_type_id(db, "p", "C").unwrap();
    let box_tid = resolve_type_id(db, "p", "Box").unwrap();
    let outer_tid = resolve_type_id(db, "p", "Outer").unwrap();
    let inner_tid = declared_nested_type_id(db, outer_tid, "Inner").unwrap();

    let a_unk = applied(db, a_tid, Vec::new(), None, Nullability::Unknown);
    let b_unk = applied(db, b_tid, Vec::new(), None, Nullability::Unknown);
    let c_unk = applied(db, c_tid, Vec::new(), None, Nullability::Unknown);

    // Primitives & Void.
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &TypeRef::Primitive(ItemPrimitiveType::Long)),
        Type::new_primitive(db, PrimitiveType::Long)
    );
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &TypeRef::Primitive(ItemPrimitiveType::Void)),
        Type::new_unit(db)
    );

    // Named with wildcard arguments: Star, Extends (Covariant), Super (Contravariant).
    let box_star = named_ref(
        &[],
        "Box",
        vec![TypeRef::Wildcard { bound: None }],
        Nullability::NotNull,
    );
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &box_star),
        applied(db, box_tid, vec![TypeArg::Star], None, Nullability::NotNull)
    );
    let box_ext = named_ref(
        &[],
        "Box",
        vec![TypeRef::Wildcard {
            bound: Some((
                WildcardBound::Extends,
                Box::new(TypeRef::named([], Name::new("A"))),
            )),
        }],
        Nullability::Unknown,
    );
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &box_ext),
        applied(
            db,
            box_tid,
            vec![TypeArg::Covariant(a_unk)],
            None,
            Nullability::Unknown,
        )
    );
    let box_sup = named_ref(
        &[],
        "Box",
        vec![TypeRef::Wildcard {
            bound: Some((
                WildcardBound::Super,
                Box::new(TypeRef::named([], Name::new("B"))),
            )),
        }],
        Nullability::Nullable,
    );
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &box_sup),
        applied(
            db,
            box_tid,
            vec![TypeArg::Contravariant(b_unk)],
            None,
            Nullability::Nullable,
        )
    );

    // Qualified inner class `Outer<A>.Inner`.
    let qual_inner = TypeRef::Named {
        qualifier: Box::new([Name::new("Outer")]),
        name: Name::new("Inner"),
        type_args: Box::default(),
        qualifier_args: Box::new([Box::new([TypeRef::named([], Name::new("A"))])]),
        nullable: Nullability::NotNull,
    };
    let resolved_qual = resolve_type_ref_impl(db, &fim, &qual_inner);
    assert!(matches!(
        resolved_qual.kind(db),
        TypeKind::Applied { base, outer: Some(o), .. }
            if *base == inner_tid
                && matches!(o.kind(db), TypeKind::Applied { base: ob, args, .. }
                    if *ob == outer_tid && args.as_ref() == [TypeArg::Invariant(a_unk)])
    ));

    // Unresolved Named -> Error.
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &TypeRef::named([], Name::new("Missing"))),
        Type::new_error(db)
    );

    // Array.
    let arr_ref = TypeRef::Array {
        element: Box::new(TypeRef::named([], Name::new("A"))),
        nullable: Nullability::Nullable,
    };
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &arr_ref),
        Type::new(db, TypeKind::Array(a_unk), Nullability::Nullable)
    );

    // Annotated unwraps to inner.
    let ann_ref = TypeRef::Annotated {
        annotations: Box::new([Annotation {
            name: Name::new("Nullable"),
            qualifier: None,
            arguments: Box::new([]),
            use_site: None,
        }]),
        outward: 0,
        inner: Box::new(TypeRef::named([], Name::new("A"))),
    };
    assert_eq!(resolve_type_ref_impl(db, &fim, &ann_ref), a_unk);

    // DefinitelyNonNull wraps the resolved type as `T & Object` in Java view.
    let dnn_ref = TypeRef::DefinitelyNonNull(Box::new(named_ref(
        &[],
        "A",
        Vec::new(),
        Nullability::Nullable,
    )));
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &dnn_ref),
        vlie_type_hierarchy::kotlin_nullability::definitely_non_null(
            db,
            ClassViewKey::of_file(db, fim.file),
            applied(db, a_tid, Vec::new(), None, Nullability::Nullable),
        )
    );

    // Function with context, receiver, params, ret, suspend, nullable.
    let fn_ref = TypeRef::Function {
        context: Box::new([TypeRef::named([], Name::new("C"))]),
        receiver: Some(Box::new(TypeRef::named([], Name::new("A")))),
        params: Box::new([TypeRef::named([], Name::new("B"))]),
        ret: Box::new(TypeRef::named([], Name::new("A"))),
        suspend: true,
        nullable: Nullability::Nullable,
    };
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &fn_ref),
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(a_unk),
                params: Box::new([c_unk, b_unk]),
                ret: a_unk,
                suspend: true,
            },
            Nullability::Nullable,
        )
    );

    // Wildcard: Extends -> inner; None and Super -> synthetic Object when java.lang.Object absent.
    let wild_ext = TypeRef::Wildcard {
        bound: Some((
            WildcardBound::Extends,
            Box::new(TypeRef::named([], Name::new("A"))),
        )),
    };
    assert_eq!(resolve_type_ref_impl(db, &fim, &wild_ext), a_unk);
    for wild in [
        TypeRef::Wildcard { bound: None },
        TypeRef::Wildcard {
            bound: Some((
                WildcardBound::Super,
                Box::new(TypeRef::named([], Name::new("A"))),
            )),
        },
    ] {
        let resolved = resolve_type_ref_impl(db, &fim, &wild);
        assert!(matches!(
            resolved.kind(db),
            TypeKind::Applied { base, args, outer: None }
                if base.fqn(db).package == "java.lang"
                    && base.fqn(db).class_path.as_ref() == ["Object"]
                    && args.is_empty()
        ));
    }

    // Intersection produces Unknown nullability.
    let inter_ref = TypeRef::Intersection(Box::new([
        TypeRef::named([], Name::new("A")),
        TypeRef::named([], Name::new("B")),
    ]));
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &inter_ref),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([a_unk, b_unk])),
            Nullability::Unknown,
        )
    );

    // TypeVariable and Error both resolve to Error in resolve_type_ref_impl.
    assert_eq!(
        resolve_type_ref_impl(
            db,
            &fim,
            &TypeRef::TypeVariable {
                name: Name::new("T"),
                nullable: Nullability::NotNull,
            },
        ),
        Type::new_error(db)
    );
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &TypeRef::Error),
        Type::new_error(db)
    );

    // Depth guard (> 512 nested arrays) terminates cleanly with Error inside.
    let mut deep = TypeRef::named([], Name::new("A"));
    for _ in 0..600 {
        deep = TypeRef::Array {
            element: Box::new(deep),
            nullable: Nullability::NotNull,
        };
    }
    let resolved_deep = resolve_type_ref_impl(db, &fim, &deep);
    let mut cur = resolved_deep;
    while let TypeKind::Array(elem) = cur.kind(db) {
        cur = *elem;
    }
    assert_eq!(cur, Type::new_error(db));
}

#[test]
fn resolve_type_ref_impl_expands_kotlin_typealiases_and_bounds_cycles() {
    let (mut db, sf) = TestDb::single_kotlin(
        "package k\n\
         class Target\n\
         class Box<T>\n\
         typealias Alias = Target\n\
         typealias BoxOf<X> = Box<X>\n\
         typealias Chain1 = Alias\n\
         typealias Chain2 = Chain1\n\
         typealias CycA = CycB\n\
         typealias CycB = CycA\n\
         typealias SelfLoop = SelfLoop\n",
    );
    db.seal_workspace();
    let db = db.db();
    let fim = file_import_map(db, sf);
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let target_tid = resolve_type_id_in_view(db, view, "k", "Target").unwrap();
    let box_tid = resolve_type_id_in_view(db, view, "k", "Box").unwrap();

    // Simple & chained typealias.
    let alias_res = resolve_type_ref_impl(
        db,
        &fim,
        &named_ref(&[], "Alias", Vec::new(), Nullability::NotNull),
    );
    assert_eq!(alias_res, bare(db, target_tid));

    let chain_res = resolve_type_ref_impl(
        db,
        &fim,
        &named_ref(&[], "Chain2", Vec::new(), Nullability::NotNull),
    );
    assert_eq!(chain_res, bare(db, target_tid));

    // Nullable use of non-null alias preserves Nullable.
    let nullable_alias = resolve_type_ref_impl(
        db,
        &fim,
        &named_ref(&[], "Alias", Vec::new(), Nullability::Nullable),
    );
    assert_eq!(
        nullable_alias,
        applied(db, target_tid, Vec::new(), None, Nullability::Nullable)
    );

    // Parameterized typealias `BoxOf<Alias>` -> `Box<Target>`.
    let box_of_alias = named_ref(
        &[],
        "BoxOf",
        vec![named_ref(&[], "Alias", Vec::new(), Nullability::NotNull)],
        Nullability::NotNull,
    );
    assert_eq!(
        resolve_type_ref_impl(db, &fim, &box_of_alias),
        applied(
            db,
            box_tid,
            vec![TypeArg::Invariant(bare(db, target_tid))],
            None,
            Nullability::NotNull,
        )
    );

    // Cyclic typealiases hit expansion guard and return Error without stack overflow.
    assert_eq!(
        resolve_type_ref_impl(
            db,
            &fim,
            &named_ref(&[], "CycA", Vec::new(), Nullability::NotNull)
        ),
        Type::new_error(db)
    );
    assert_eq!(
        resolve_type_ref_impl(
            db,
            &fim,
            &named_ref(&[], "SelfLoop", Vec::new(), Nullability::NotNull)
        ),
        Type::new_error(db)
    );
}

#[test]
fn resolve_type_ref_impl_handles_imports_kotlin_nothing_and_exponential_alias_budget() {
    let mut db = TestDb::new();
    let _ = db.add_java("package other; public class Target {} public class StarTarget {}");
    let (jsf, _) = db.add_java(
        "package app;\n\
         import other.Target;\n\
         import other.*;\n\
         class Use {}\n",
    );
    let (ksf, kfile) = db.add_kotlin(
        "package k\n\
         class Pair<A, B>\n\
         class Leaf\n\
         typealias Swap<A, B> = Pair<B, A>\n\
         typealias D0<T> = Pair<T, T>\n\
         typealias D1<T> = D0<D0<T>>\n\
         typealias D2<T> = D1<D1<T>>\n\
         typealias D3<T> = D2<D2<T>>\n\
         typealias D4<T> = D3<D3<T>>\n\
         typealias D5<T> = D4<D4<T>>\n",
    );
    db.seal_workspace();
    let db = db.db();

    let jfim = file_import_map(db, jsf);
    let target = resolve_type_id(db, "other", "Target").unwrap();
    let star_target = resolve_type_id(db, "other", "StarTarget").unwrap();

    assert!(matches!(
        resolve_type_ref_impl(db, &jfim, &TypeRef::named([], Name::new("Target"))).kind(db),
        TypeKind::Applied { base, .. } if *base == target
    ));
    assert!(matches!(
        resolve_type_ref_impl(db, &jfim, &TypeRef::named([], Name::new("StarTarget"))).kind(db),
        TypeKind::Applied { base, .. } if *base == star_target
    ));

    // Kotlin `Nothing` & `Nothing?`, `Swap<Leaf, Nothing>`, and exponential alias node budget.
    let kfim = file_import_map(db, ksf);
    let kview = ClassViewKey::of_file(db, kfile);
    let pair = resolve_type_id_in_view(db, kview, "k", "Pair").unwrap();
    let leaf = resolve_type_id_in_view(db, kview, "k", "Leaf").unwrap();

    let nothing_nn = resolve_type_ref_impl(
        db,
        &kfim,
        &named_ref(&[], "Nothing", Vec::new(), Nullability::NotNull),
    );
    assert_eq!(nothing_nn.kind(db), &TypeKind::Never);
    assert_eq!(nothing_nn.nullability(db), Nullability::NotNull);

    let nothing_null = resolve_type_ref_impl(
        db,
        &kfim,
        &named_ref(&[], "Nothing", Vec::new(), Nullability::Nullable),
    );
    assert_eq!(nothing_null.kind(db), &TypeKind::Never);
    assert_eq!(nothing_null.nullability(db), Nullability::Nullable);

    let swap_ref = named_ref(
        &[],
        "Swap",
        vec![
            named_ref(&[], "Leaf", Vec::new(), Nullability::NotNull),
            named_ref(&[], "Nothing", Vec::new(), Nullability::Nullable),
        ],
        Nullability::NotNull,
    );
    assert_eq!(
        resolve_type_ref_impl(db, &kfim, &swap_ref),
        applied(
            db,
            pair,
            vec![
                TypeArg::Invariant(nothing_null),
                TypeArg::Invariant(bare(db, leaf)),
            ],
            None,
            Nullability::NotNull,
        )
    );

    // Exponential alias `D5<Leaf>` expands cleanly without hanging or overflowing the stack.
    let blowup = named_ref(
        &[],
        "D5",
        vec![named_ref(&[], "Leaf", Vec::new(), Nullability::NotNull)],
        Nullability::NotNull,
    );
    let resolved_blowup = resolve_type_ref_impl(db, &kfim, &blowup);
    assert!(
        resolved_blowup.has_error(db)
            || matches!(resolved_blowup.kind(db), TypeKind::Applied { .. })
    );
}
