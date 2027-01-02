// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for enclosing_type_of, enclosing_type_of_ref, substitute_enclosing, and type_args_as_types.

use super::*;

#[test]
fn enclosing_type_of_covers_qualifiers_inheritance_lexical_and_self_subclass() {
    let (mut db, sf) = TestDb::single_java(
        "class Val {}\n\
         class Other {}\n\
         class Top {}\n\
         class PlainOuter {\n\
             class PlainInner {}\n\
         }\n\
         class Outer<T> {\n\
             static class StaticNested {}\n\
             class Inner {}\n\
             class GenInner<U> {}\n\
         }\n\
         class Sub extends Outer<Val> {}\n\
         class RawSub extends Outer {}\n\
         class Grand<A> {\n\
             class Mid<B> {\n\
                 class Leaf {}\n\
             }\n\
             class SubMid extends Mid<Val> {}\n\
         }\n\
         class AbstractBidi<K, V> {\n\
             class Inverse extends AbstractBidi<V, K> {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let tid = |name| resolve_type_id(db, "", name).unwrap();
    let val = bare(db, tid("Val"));
    let other = bare(db, tid("Other"));
    let top = tid("Top");
    let plain_outer = tid("PlainOuter");
    let plain_inner = declared_nested_type_id(db, plain_outer, "PlainInner").unwrap();
    let outer = tid("Outer");
    let static_nested = declared_nested_type_id(db, outer, "StaticNested").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();
    let sub = tid("Sub");
    let raw_sub = tid("RawSub");
    let grand = tid("Grand");
    let mid = declared_nested_type_id(db, grand, "Mid").unwrap();
    let leaf = declared_nested_type_id(db, mid, "Leaf").unwrap();
    let sub_mid = declared_nested_type_id(db, grand, "SubMid").unwrap();
    let bidi = tid("AbstractBidi");
    let inverse = declared_nested_type_id(db, bidi, "Inverse").unwrap();

    // Top-level, static nested, and inner of non-generic outer -> None.
    assert_eq!(enclosing_type_of(db, view, top, None, None), None);
    assert_eq!(enclosing_type_of(db, view, static_nested, None, None), None);
    assert_eq!(enclosing_type_of(db, view, plain_inner, None, None), None);
    assert_eq!(
        enclosing_type_of(db, view, plain_inner, Some(bare(db, plain_outer)), None),
        None
    );

    // Explicit parameterized qualifier `Outer<Val>` -> Some(Outer<Val>).
    let outer_of_val = applied(
        db,
        outer,
        vec![TypeArg::Invariant(val)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of(db, view, inner, Some(outer_of_val), None),
        Some(outer_of_val)
    );

    // Explicit raw qualifier `Outer` -> erased Outer.
    assert_eq!(
        enclosing_type_of(db, view, inner, Some(bare(db, outer)), None),
        Some(bare(db, outer))
    );

    // Non-applied qualifier -> None.
    assert_eq!(
        enclosing_type_of(db, view, inner, Some(Type::new_error(db)), None),
        None
    );

    // Inherited inner class via parameterized subclass qualifier `Sub extends Outer<Val>`.
    let through_sub = enclosing_type_of(db, view, inner, Some(bare(db, sub)), None)
        .expect("Sub extends Outer<Val>");
    assert!(matches!(
        through_sub.kind(db),
        TypeKind::Applied { base, args, outer: None }
            if *base == outer
                && args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base: v, .. } if *v == tid("Val")))
    ));

    // Inherited inner class via raw subclass qualifier `RawSub extends Outer` -> erased Outer.
    assert_eq!(
        enclosing_type_of(db, view, inner, Some(bare(db, raw_sub)), None),
        Some(bare(db, outer))
    );

    // Unrelated qualifier -> None.
    assert_eq!(enclosing_type_of(db, view, inner, Some(other), None), None);

    // Inherited nested inner class through `Grand<Other>.SubMid` preserves `Grand<Other>` as outer of `Mid<Val>`.
    let grand_of_other = applied(
        db,
        grand,
        vec![TypeArg::Invariant(other)],
        None,
        Nullability::NotNull,
    );
    let sub_mid_ty = applied(
        db,
        sub_mid,
        Vec::new(),
        Some(grand_of_other),
        Nullability::NotNull,
    );
    let leaf_outer =
        enclosing_type_of(db, view, leaf, Some(sub_mid_ty), None).expect("Grand<Other>.Mid<Val>");
    assert!(matches!(
        leaf_outer.kind(db),
        TypeKind::Applied { base, args, outer: Some(o) }
            if *base == mid
                && args.len() == 1
                && *o == grand_of_other
    ));

    // Unqualified inner inside enclosing class `Outer<T>` -> Some(Outer<T>).
    let outer_tp0 = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer,
            index: 0,
        },
        Nullability::NotNull,
    );
    let outer_of_t = applied(
        db,
        outer,
        vec![TypeArg::Invariant(outer_tp0)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of(db, view, inner, None, Some(outer)),
        Some(outer_of_t)
    );

    // Unqualified inner inside subclass `Sub extends Outer<Val>` -> Some(Outer<Val>).
    let from_sub = enclosing_type_of(db, view, inner, None, Some(sub)).expect("from Sub");
    assert!(matches!(
        from_sub.kind(db),
        TypeKind::Applied { base, args, .. }
            if *base == outer
                && args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base: v, .. } if *v == tid("Val")))
    ));

    // Unqualified inner with `lexical = None` -> erased enclosing `Outer`.
    assert_eq!(
        enclosing_type_of(db, view, inner, None, None),
        Some(bare(db, outer))
    );

    // `lexical == Some(tid)` self-subclass case (JLS 8.1.3):
    // `Inverse extends AbstractBidi<V, K>` inside `AbstractBidi<K, V>` has enclosing
    // instance `AbstractBidi<K, V>`, NOT `AbstractBidi<V, K>`.
    let bidi_k = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bidi,
            index: 0,
        },
        Nullability::NotNull,
    );
    let bidi_v = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bidi,
            index: 1,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of(db, view, inverse, None, Some(inverse)),
        Some(applied(
            db,
            bidi,
            vec![TypeArg::Invariant(bidi_k), TypeArg::Invariant(bidi_v)],
            None,
            Nullability::NotNull,
        ))
    );
}

#[test]
fn enclosing_type_of_ref_handles_written_qualifiers_packages_and_raw_generic_inner() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Val {}\n\
         class Outer<T> {\n\
             class Inner {}\n\
             class GenInner<U> {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let val_tid = resolve_type_id(db, "p", "Val").unwrap();
    let outer_tid = resolve_type_id(db, "p", "Outer").unwrap();
    let inner_tid = declared_nested_type_id(db, outer_tid, "Inner").unwrap();
    let gen_inner_tid = declared_nested_type_id(db, outer_tid, "GenInner").unwrap();

    let resolve = |r: &TypeRef| resolve_type_ref_with_owner(db, &fim, r, Some(outer_tid));

    // Written parameterized qualifier `Outer<Val>.Inner`.
    let param_qual_ref = TypeRef::Named {
        qualifier: Box::new([Name::new("Outer")]),
        name: Name::new("Inner"),
        type_args: Box::default(),
        qualifier_args: Box::new([Box::new([TypeRef::named([], Name::new("Val"))])]),
        nullable: Nullability::Unknown,
    };
    let outer_from_param = enclosing_type_of_ref(
        db,
        view,
        inner_tid,
        &param_qual_ref,
        Some(outer_tid),
        &resolve,
    )
    .expect("Outer<Val>");
    assert!(matches!(
        outer_from_param.kind(db),
        TypeKind::Applied { base, args, .. }
            if *base == outer_tid
                && args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base: v, .. } if *v == val_tid))
    ));

    // Written raw qualifier `Outer.Inner` -> erased Outer.
    let raw_qual_ref = TypeRef::named([Name::new("Outer")], Name::new("Inner"));
    assert_eq!(
        enclosing_type_of_ref(
            db,
            view,
            inner_tid,
            &raw_qual_ref,
            Some(outer_tid),
            &resolve
        ),
        Some(bare(db, outer_tid))
    );

    // Package qualifier `p.Outer` -> None (Outer is top-level; qualifier is a package).
    let pkg_ref = TypeRef::named([Name::new("p")], Name::new("Outer"));
    assert_eq!(
        enclosing_type_of_ref(db, view, outer_tid, &pkg_ref, None, &resolve),
        None
    );

    // Unqualified raw generic inner `GenInner` inside `Outer<T>` (JLS 4.8) -> erased `Outer`.
    let raw_gen_inner_ref = TypeRef::named([], Name::new("GenInner"));
    assert_eq!(
        enclosing_type_of_ref(
            db,
            view,
            gen_inner_tid,
            &raw_gen_inner_ref,
            Some(outer_tid),
            &resolve,
        ),
        Some(bare(db, outer_tid))
    );

    // Unqualified parameterized generic inner `GenInner<Val>` inside `Outer<T>` -> `Outer<T>`.
    let param_gen_inner_ref = named_ref(
        &[],
        "GenInner",
        vec![TypeRef::named([], Name::new("Val"))],
        Nullability::Unknown,
    );
    let outer_tp0 = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer_tid,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of_ref(
            db,
            view,
            gen_inner_tid,
            &param_gen_inner_ref,
            Some(outer_tid),
            &resolve,
        ),
        Some(applied(
            db,
            outer_tid,
            vec![TypeArg::Invariant(outer_tp0)],
            None,
            Nullability::NotNull,
        ))
    );
}

#[test]
fn substitute_enclosing_and_type_args_as_types_cover_multi_level_and_variances() {
    let (mut db, _) = TestDb::single_java(
        "class A {}\n\
         class B {}\n\
         class Box<X, Y, Z> {}\n\
         class Grand<G> {\n\
             class Outer<O> {\n\
                 class Inner<I> {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();

    let a = bare(db, resolve_type_id(db, "", "A").unwrap());
    let b = bare(db, resolve_type_id(db, "", "B").unwrap());
    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let grand = resolve_type_id(db, "", "Grand").unwrap();
    let outer = declared_nested_type_id(db, grand, "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();

    // type_args_as_types: Invariant & Covariant unwrap; Contravariant & Star keep TypeParam.
    let converted = type_args_as_types(
        db,
        box_tid,
        &[
            TypeArg::Invariant(a),
            TypeArg::Covariant(b),
            TypeArg::Contravariant(a),
            TypeArg::Star,
        ],
    );
    assert_eq!(
        converted,
        vec![
            a,
            b,
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: box_tid,
                    index: 2,
                },
                Nullability::NotNull,
            ),
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: box_tid,
                    index: 3,
                },
                Nullability::NotNull,
            ),
        ]
    );

    // substitute_enclosing across two levels: Grand<A>.Outer<B>, leaving Inner's I untouched.
    let tp_g = Type::new(
        db,
        TypeKind::TypeParam {
            owner: grand,
            index: 0,
        },
        Nullability::NotNull,
    );
    let tp_o = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer,
            index: 0,
        },
        Nullability::NotNull,
    );
    let tp_i = Type::new(
        db,
        TypeKind::TypeParam {
            owner: inner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let member_ty = applied(
        db,
        box_tid,
        vec![
            TypeArg::Invariant(tp_g),
            TypeArg::Invariant(tp_o),
            TypeArg::Invariant(tp_i),
        ],
        None,
        Nullability::NotNull,
    );

    // `outer: None` returns unchanged.
    assert_eq!(substitute_enclosing(db, None, member_ty), member_ty);

    // Non-applied outer stops cleanly and leaves type unchanged.
    assert_eq!(
        substitute_enclosing(db, Some(Type::new_error(db)), member_ty),
        member_ty
    );

    // Two-level outer substitutes G -> A and O -> B, preserving I.
    let grand_of_a = applied(
        db,
        grand,
        vec![TypeArg::Invariant(a)],
        None,
        Nullability::NotNull,
    );
    let outer_of_b = applied(
        db,
        outer,
        vec![TypeArg::Invariant(b)],
        Some(grand_of_a),
        Nullability::NotNull,
    );
    assert_eq!(
        substitute_enclosing(db, Some(outer_of_b), member_ty),
        applied(
            db,
            box_tid,
            vec![
                TypeArg::Invariant(a),
                TypeArg::Invariant(b),
                TypeArg::Invariant(tp_i),
            ],
            None,
            Nullability::NotNull,
        )
    );

    // Raw outer level (empty args) skips that level while still walking past it if grandparent has args.
    let raw_outer_with_grand = applied(
        db,
        outer,
        Vec::new(),
        Some(grand_of_a),
        Nullability::NotNull,
    );
    assert_eq!(
        substitute_enclosing(db, Some(raw_outer_with_grand), member_ty),
        applied(
            db,
            box_tid,
            vec![
                TypeArg::Invariant(a),
                TypeArg::Invariant(tp_o),
                TypeArg::Invariant(tp_i),
            ],
            None,
            Nullability::NotNull,
        )
    );
}

#[test]
fn enclosing_type_of_and_ref_handle_deep_nesting_local_lexical_and_annotations() {
    let (mut db, sf) = TestDb::single_java(
        "class Val {}\n\
         class Other {}\n\
         class Grand<A> {\n\
             class Mid<B> {\n\
                 class Leaf {}\n\
                 void m() {\n\
                     class Local {}\n\
                 }\n\
             }\n\
         }\n\
         class Outer<T> {\n\
             class Inner {}\n\
             class GenInner<U> {}\n\
         }\n\
         class RawSub extends Outer {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);

    let val = bare(db, resolve_type_id(db, "", "Val").unwrap());
    let other = bare(db, resolve_type_id(db, "", "Other").unwrap());
    let grand = resolve_type_id(db, "", "Grand").unwrap();
    let mid = declared_nested_type_id(db, grand, "Mid").unwrap();
    let leaf = declared_nested_type_id(db, mid, "Leaf").unwrap();
    let outer = resolve_type_id(db, "", "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();
    let gen_inner = declared_nested_type_id(db, outer, "GenInner").unwrap();
    let raw_sub = resolve_type_id(db, "", "RawSub").unwrap();

    // Doubly-nested qualifier `Grand<Val>.Mid<Other>` -> preserved on `Leaf`.
    let grand_val = applied(
        db,
        grand,
        vec![TypeArg::Invariant(val)],
        None,
        Nullability::NotNull,
    );
    let mid_other = applied(
        db,
        mid,
        vec![TypeArg::Invariant(other)],
        Some(grand_val),
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of(db, view, leaf, Some(mid_other), None),
        Some(mid_other)
    );

    // Raw grandparent `Grand.Mid<Other>` -> erased enclosing chain `Grand.Mid`.
    let mid_of_raw_grand = applied(
        db,
        mid,
        vec![TypeArg::Invariant(other)],
        Some(bare(db, grand)),
        Nullability::NotNull,
    );
    let erased_mid = applied(
        db,
        mid,
        Vec::new(),
        Some(bare(db, grand)),
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of(db, view, leaf, Some(mid_of_raw_grand), None),
        Some(erased_mid)
    );

    // Unqualified `Leaf` from inside a local class declared in `Mid.m()` walks up to `Grand<A>.Mid<B>`.
    let (func, bwsm) = file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            (!bwsm.body.local_classes.is_empty()).then_some((f, bwsm))
        })
        .expect("Mid.m");
    let local_tid = local_class_type_id(db, &bwsm.body, func, 0).unwrap();
    let grand_a = applied(
        db,
        grand,
        vec![TypeArg::Invariant(Type::new(
            db,
            TypeKind::TypeParam {
                owner: grand,
                index: 0,
            },
            Nullability::NotNull,
        ))],
        None,
        Nullability::NotNull,
    );
    let mid_b = applied(
        db,
        mid,
        vec![TypeArg::Invariant(Type::new(
            db,
            TypeKind::TypeParam {
                owner: mid,
                index: 0,
            },
            Nullability::NotNull,
        ))],
        Some(grand_a),
        Nullability::NotNull,
    );
    assert_eq!(
        enclosing_type_of(db, view, leaf, None, Some(local_tid)),
        Some(mid_b)
    );

    // Unqualified `Inner` inside `RawSub extends Outer` -> erased `Outer`.
    assert_eq!(
        enclosing_type_of(db, view, inner, None, Some(raw_sub)),
        Some(bare(db, outer))
    );

    // Annotated raw generic inner `@Ann GenInner` still triggers raw erasure in `enclosing_type_of_ref`.
    let ann = Annotation {
        name: Name::new("Ann"),
        qualifier: None,
        arguments: Box::new([]),
        use_site: None,
    };
    let ann_raw_gen = TypeRef::Annotated {
        annotations: Box::new([ann]),
        outward: 0,
        inner: Box::new(TypeRef::named([], Name::new("GenInner"))),
    };
    let resolve = |r: &TypeRef| resolve_type_ref_with_owner(db, &fim, r, Some(outer));
    assert_eq!(
        enclosing_type_of_ref(db, view, gen_inner, &ann_raw_gen, Some(outer), &resolve),
        Some(bare(db, outer))
    );
}

#[test]
fn substitute_enclosing_preserves_nullability_and_rewrites_compound_types() {
    let (mut db, _) = TestDb::single_java(
        "class Val {}\n\
         class Outer<T> {}\n",
    );
    db.seal_workspace();
    let db = db.db();

    let val_tid = resolve_type_id(db, "", "Val").unwrap();
    let val_nn = bare(db, val_tid);
    let val_nullable = applied(db, val_tid, Vec::new(), None, Nullability::Nullable);
    let outer = resolve_type_id(db, "", "Outer").unwrap();
    let outer_of_val = applied(
        db,
        outer,
        vec![TypeArg::Invariant(val_nn)],
        None,
        Nullability::NotNull,
    );

    let tp_nullable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer,
            index: 0,
        },
        Nullability::Nullable,
    );
    let tp_nn = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer,
            index: 0,
        },
        Nullability::NotNull,
    );

    // Function & Array & Intersection containing `T?` and `T`.
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(tp_nn),
            params: Box::new([Type::new(
                db,
                TypeKind::Array(tp_nullable),
                Nullability::NotNull,
            )]),
            ret: tp_nullable,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        substitute_enclosing(db, Some(outer_of_val), fn_ty),
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(val_nn),
                params: Box::new([Type::new(
                    db,
                    TypeKind::Array(val_nullable),
                    Nullability::NotNull,
                )]),
                ret: val_nullable,
                suspend: false,
            },
            Nullability::NotNull,
        )
    );

    // Empty `type_args_as_types` yields an empty vector.
    assert!(type_args_as_types(db, outer, &[]).is_empty());
}
