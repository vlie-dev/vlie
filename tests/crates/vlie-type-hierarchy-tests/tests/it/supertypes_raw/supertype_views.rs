// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for supertype_view across source, local, anonymous, bytecode, and Kotlin builtin hierarchies.

use super::*;

#[test]
fn supertype_view_covers_single_hop_multi_hop_raw_unrelated_and_cycles() {
    let (mut db, sf) = TestDb::single_java(
        "class One {}\n\
         class Two {}\n\
         class Unrelated {}\n\
         interface Top<A, B> {}\n\
         class Mid<X, Y> implements Top<Y, X> {}\n\
         class Leaf<P, Q> extends Mid<Q, P> {}\n\
         class Concrete extends Mid<One, Two> {}\n\
         class RawDirect extends Mid {}\n\
         class SubOfRaw extends RawDirect {}\n\
         class Cyc1 extends Cyc2 {}\n\
         class Cyc2 extends Cyc1 {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let tid = |name| resolve_type_id(db, "", name).unwrap();
    let one = bare(db, tid("One"));
    let two = bare(db, tid("Two"));
    let top = tid("Top");
    let mid = tid("Mid");
    let leaf = tid("Leaf");
    let concrete = tid("Concrete");
    let raw_direct = tid("RawDirect");
    let sub_of_raw = tid("SubOfRaw");
    let unrelated = tid("Unrelated");
    let cyc1 = tid("Cyc1");

    // Single-hop concrete: Concrete extends Mid<One, Two>.
    let concrete_to_mid = supertype_view(db, view, concrete, &[], mid).expect("Concrete -> Mid");
    assert!(matches!(
        concrete_to_mid,
        SupertypeView::Args(ref args)
            if args.len() == 2
                && matches!(&args[0], TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == tid("One")))
                && matches!(&args[1], TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == tid("Two")))
    ));

    // Multi-hop concrete: Concrete -> Mid<One, Two> -> Top<Two, One>.
    let concrete_to_top = supertype_view(db, view, concrete, &[], top).expect("Concrete -> Top");
    assert!(matches!(
        concrete_to_top,
        SupertypeView::Args(ref args)
            if args.len() == 2
                && matches!(&args[0], TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == tid("Two")))
                && matches!(&args[1], TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == tid("One")))
    ));

    // Multi-hop with double swap: Leaf<One, Two> -> Mid<Two, One> -> Top<One, Two>.
    let leaf_args = [TypeArg::Invariant(one), TypeArg::Invariant(two)];
    assert_eq!(
        supertype_view(db, view, leaf, &leaf_args, mid),
        Some(SupertypeView::Args(Box::new([
            TypeArg::Invariant(two),
            TypeArg::Invariant(one),
        ])))
    );
    assert_eq!(
        supertype_view(db, view, leaf, &leaf_args, top),
        Some(SupertypeView::Args(Box::new([
            TypeArg::Invariant(one),
            TypeArg::Invariant(two),
        ])))
    );

    // Direct raw clause and multi-hop through raw intermediate.
    assert_eq!(
        supertype_view(db, view, raw_direct, &[], mid),
        Some(SupertypeView::Raw)
    );
    assert_eq!(
        supertype_view(db, view, raw_direct, &[], top),
        Some(SupertypeView::Raw)
    );
    assert_eq!(
        supertype_view(db, view, sub_of_raw, &[], top),
        Some(SupertypeView::Raw)
    );

    // Unrelated target and non-cyclic self target return None.
    assert_eq!(supertype_view(db, view, leaf, &leaf_args, unrelated), None);
    assert_eq!(supertype_view(db, view, leaf, &leaf_args, leaf), None);

    // Cyclic hierarchy terminates cleanly when target is absent.
    assert_eq!(supertype_view(db, view, cyc1, &[], unrelated), None);

    // DeclOrigin::Error returns None.
    let err_tid = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["Ghost"]));
    assert_eq!(supertype_view(db, view, err_tid, &[], top), None);
}

#[test]
fn supertype_view_handles_local_anonymous_and_bytecode_classes() {
    let mut db = TestDb::new();
    install_memory_classpath(
        db.db_mut(),
        &[
            (
                "lib/Base",
                class_bytes_with_signature(
                    "lib/Base",
                    "java/lang/Object",
                    "<T:Ljava/lang/Object;>Ljava/lang/Object;",
                ),
            ),
            (
                "lib/ParamSub",
                class_bytes_with_signature(
                    "lib/ParamSub",
                    "lib/Base",
                    "<U:Ljava/lang/Object;>Llib/Base<TU;>;",
                ),
            ),
            ("lib/RawSub", class_bytes("lib/RawSub", "lib/Base")),
            ("lib/Elem", class_bytes("lib/Elem", "java/lang/Object")),
        ],
    );
    let (sf, file) = db.add_java(
        "class Val {}\n\
         class Parent<T> {}\n\
         class Host {\n\
             void m() {\n\
                 class LocalParam<T> extends Parent<T> {}\n\
                 class LocalRaw extends Parent {}\n\
                 new Parent<Val>() {};\n\
                 new Parent() {};\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let val_tid = resolve_type_id(db, "", "Val").unwrap();
    let val = bare(db, val_tid);
    let parent = resolve_type_id(db, "", "Parent").unwrap();

    let (func, bwsm) = file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            (!bwsm.body.local_classes.is_empty()).then_some((f, bwsm))
        })
        .expect("Host.m");
    let local_param_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "LocalParam")
        .unwrap() as u32;
    let local_raw_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "LocalRaw")
        .unwrap() as u32;
    let local_param = local_class_type_id(db, &bwsm.body, func, local_param_idx).unwrap();
    let local_raw = local_class_type_id(db, &bwsm.body, func, local_raw_idx).unwrap();
    let anon_param = anonymous_class_type_id(db, func, 0);
    let anon_raw = anonymous_class_type_id(db, func, 1);

    assert_eq!(
        supertype_view(db, view, local_param, &[TypeArg::Invariant(val)], parent),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(
            val.with_platform_occurrence(db)
        )])))
    );
    assert_eq!(
        supertype_view(db, view, local_raw, &[], parent),
        Some(SupertypeView::Raw)
    );
    assert!(matches!(
        supertype_view(db, view, anon_param, &[], parent),
        Some(SupertypeView::Args(args))
            if args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == val_tid))
    ));
    assert_eq!(
        supertype_view(db, view, anon_raw, &[], parent),
        Some(SupertypeView::Raw)
    );

    // Bytecode parameterized vs raw supertype clauses.
    let lib_base = classpath_type_id(db, "lib", "Base").unwrap();
    let lib_param_sub = classpath_type_id(db, "lib", "ParamSub").unwrap();
    let lib_raw_sub = classpath_type_id(db, "lib", "RawSub").unwrap();
    let lib_elem = bare(db, classpath_type_id(db, "lib", "Elem").unwrap());

    assert_eq!(
        supertype_view(
            db,
            view,
            lib_param_sub,
            &[TypeArg::Invariant(lib_elem)],
            lib_base,
        ),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(
            lib_elem
        )])))
    );
    assert_eq!(
        supertype_view(db, view, lib_raw_sub, &[], lib_base),
        Some(SupertypeView::Raw)
    );
}

#[test]
fn supertype_view_handles_nested_generic_wrapping_wildcards_arrays_and_kotlin_builtins() {
    let mut db = TestDb::new();
    let (_, jfile) = db.add_java(
        "class Elem {}\n\
         class Box<T> {}\n\
         interface Top<T> {}\n\
         class Mid<U> implements Top<Box<U>> {}\n\
         class Leaf<V> extends Mid<Box<V>> {}\n\
         class CovLeaf<V> implements Top<Box<? extends V>> {}\n\
         class ContraLeaf<V> implements Top<Box<? super V>> {}\n\
         class ArrLeaf<V> implements Top<V[]> {}\n\
         class PrimArrLeaf implements Top<int[]> {}\n",
    );
    let (_, kfile) = db.add_kotlin(
        "package k\n\
         class Tag\n\
         interface KTop<T>\n\
         open class KMid<U> : KTop<U>\n\
         class KLeaf : KMid<Tag>()\n",
    );
    db.seal_workspace();
    let db = db.db();
    let jview = ClassViewKey::of_file(db, jfile);
    let kview = ClassViewKey::of_file(db, kfile);

    let tid = |name| resolve_type_id(db, "", name).unwrap();
    let elem = bare(db, tid("Elem"));
    let box_tid = tid("Box");
    let top = tid("Top");

    // 2-hop nested wrapping: `Leaf<Elem>` -> `Mid<Box<Elem>>` -> `Top<Box<Box<Elem>>>`.
    let leaf_to_top = supertype_view(db, jview, tid("Leaf"), &[TypeArg::Invariant(elem)], top)
        .expect("Leaf -> Top");
    let box_elem = applied(
        db,
        box_tid,
        vec![TypeArg::Invariant(elem)],
        None,
        Nullability::Unknown,
    );
    let box_box_elem = applied(
        db,
        box_tid,
        vec![TypeArg::Invariant(box_elem)],
        None,
        Nullability::Unknown,
    );
    assert_eq!(
        leaf_to_top,
        SupertypeView::Args(Box::new([TypeArg::Invariant(box_box_elem)]))
    );

    // Wildcard wrapping in clauses.
    assert_eq!(
        supertype_view(db, jview, tid("CovLeaf"), &[TypeArg::Invariant(elem)], top),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(
            applied(
                db,
                box_tid,
                vec![TypeArg::Covariant(elem)],
                None,
                Nullability::Unknown,
            )
        )])))
    );
    assert_eq!(
        supertype_view(
            db,
            jview,
            tid("ContraLeaf"),
            &[TypeArg::Invariant(elem)],
            top,
        ),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(
            applied(
                db,
                box_tid,
                vec![TypeArg::Contravariant(elem)],
                None,
                Nullability::Unknown,
            )
        )])))
    );

    // Array clauses.
    assert_eq!(
        supertype_view(db, jview, tid("ArrLeaf"), &[TypeArg::Invariant(elem)], top),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(
            Type::new(db, TypeKind::Array(elem), Nullability::Unknown)
        )])))
    );
    assert_eq!(
        supertype_view(db, jview, tid("PrimArrLeaf"), &[], top),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(
            Type::new(
                db,
                TypeKind::Array(Type::new_primitive(db, PrimitiveType::Int)),
                Nullability::Unknown,
            )
        )])))
    );

    // Kotlin source 2-hop hierarchy.
    let k_tag = resolve_type_id_in_view(db, kview, "k", "Tag").unwrap();
    let k_top = resolve_type_id_in_view(db, kview, "k", "KTop").unwrap();
    let k_leaf = resolve_type_id_in_view(db, kview, "k", "KLeaf").unwrap();
    assert_eq!(
        supertype_view(db, kview, k_leaf, &[], k_top),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(bare(
            db, k_tag
        ))])))
    );

    // Kotlin modeled builtins: `kotlin.Int` -> `kotlin.Comparable<Int>`,
    // `kotlin.collections.List<Tag>` -> `kotlin.collections.Collection<Tag>`.
    let kt_int = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kview, "Int").unwrap();
    let kt_comp =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kview, "Comparable").unwrap();
    let kt_list =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kview, "List").unwrap();
    let kt_coll =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kview, "Collection").unwrap();
    assert!(matches!(
        supertype_view(db, kview, kt_int, &[], kt_comp),
        Some(SupertypeView::Args(args))
            if args.len() == 1
                && matches!(&args[0], TypeArg::Invariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == kt_int))
    ));
    assert_eq!(
        supertype_view(
            db,
            kview,
            kt_list,
            &[TypeArg::Invariant(bare(db, k_tag))],
            kt_coll
        ),
        Some(SupertypeView::Args(Box::new([TypeArg::Invariant(bare(
            db, k_tag
        ))])))
    );
}
