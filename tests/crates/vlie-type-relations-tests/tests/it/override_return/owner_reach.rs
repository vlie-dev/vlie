// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `ReturnSubstitution`, `owner_reach`, and `owner_enclosing`.

use vlie_declaration_index::{ClassViewKey, classpath_type_id};
use vlie_salsa::TestDb;
use vlie_test_mocks::classpath::{ClassFileBuilder, ClassSpec, install_memory_classpath};
use vlie_type_model::{TypeArg, TypeKind};
use vlie_type_relations::ReturnSubstitution;
use vlie_type_relations::override_return::{owner_enclosing, owner_reach};

use super::{JAVA_LANG_STUBS, class_id, java_workspace, nested_id, tp};

// ============================================================================
// ReturnSubstitution enum contract
// ============================================================================

#[test]
fn return_substitution_variants_are_distinct_and_hashable() {
    use rustc_hash::FxHashSet;

    let all = [
        ReturnSubstitution::Substitutable,
        ReturnSubstitution::Unchecked,
        ReturnSubstitution::Incompatible,
    ];
    let set: FxHashSet<ReturnSubstitution> = all.into_iter().collect();
    assert_eq!(set.len(), 3);
    assert_ne!(
        ReturnSubstitution::Substitutable,
        ReturnSubstitution::Unchecked
    );
    assert_ne!(
        ReturnSubstitution::Unchecked,
        ReturnSubstitution::Incompatible
    );
    assert_ne!(
        ReturnSubstitution::Substitutable,
        ReturnSubstitution::Incompatible
    );
}

// ============================================================================
// owner_reach
// ============================================================================

#[test]
fn owner_reach_same_class_returns_own_type_params() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Plain {}\n\
         class Single<T> {}\n\
         class Triple<A, B extends Number, C extends CharSequence> {}\n\
         interface Marker {}\n\
         enum Color { RED }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let plain = class_id(db, view, "p", "Plain");
    let single = class_id(db, view, "p", "Single");
    let triple = class_id(db, view, "p", "Triple");
    let marker = class_id(db, view, "p", "Marker");
    let color = class_id(db, view, "p", "Color");

    assert_eq!(owner_reach(db, view, plain, plain), Some(Some(vec![])));
    assert_eq!(owner_reach(db, view, marker, marker), Some(Some(vec![])));
    assert_eq!(owner_reach(db, view, color, color), Some(Some(vec![])));
    assert_eq!(
        owner_reach(db, view, single, single),
        Some(Some(vec![tp(db, single, 0)]))
    );
    assert_eq!(
        owner_reach(db, view, triple, triple),
        Some(Some(vec![
            tp(db, triple, 0),
            tp(db, triple, 1),
            tp(db, triple, 2),
        ]))
    );
}

#[test]
fn owner_reach_direct_parameterized_superclass_and_interface() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface Iface<K, V> {}\n\
         class Base<T> {}\n\
         class ConcreteSub extends Base<String> implements Iface<Integer, Long> {}\n\
         class ForwardSub<X> extends Base<X> implements Iface<X, String> {}\n\
         class SwappedSub<A, B> implements Iface<B, A> {}\n\
         class PlainBase {}\n\
         class PlainSub extends PlainBase {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let iface = class_id(db, view, "p", "Iface");
    let base = class_id(db, view, "p", "Base");
    let concrete = class_id(db, view, "p", "ConcreteSub");
    let forward = class_id(db, view, "p", "ForwardSub");
    let swapped = class_id(db, view, "p", "SwappedSub");
    let plain_base = class_id(db, view, "p", "PlainBase");
    let plain_sub = class_id(db, view, "p", "PlainSub");
    let string = class_id(db, view, "java.lang", "String");
    let integer = class_id(db, view, "java.lang", "Integer");
    let long_cls = class_id(db, view, "java.lang", "Long");

    // ConcreteSub -> Base<String>
    let concrete_base = owner_reach(db, view, concrete, base)
        .expect("reaches Base")
        .expect("parameterized");
    assert_eq!(concrete_base.len(), 1);
    assert!(matches!(
        concrete_base[0].kind(db),
        TypeKind::Applied { base: b, args, .. } if *b == string && args.is_empty()
    ));

    // ConcreteSub -> Iface<Integer, Long>
    let concrete_iface = owner_reach(db, view, concrete, iface)
        .expect("reaches Iface")
        .expect("parameterized");
    assert_eq!(concrete_iface.len(), 2);
    assert!(matches!(
        concrete_iface[0].kind(db),
        TypeKind::Applied { base: b, .. } if *b == integer
    ));
    assert!(matches!(
        concrete_iface[1].kind(db),
        TypeKind::Applied { base: b, .. } if *b == long_cls
    ));

    // ForwardSub<X> -> Base<X>, Iface<X, String>
    let forward_base = owner_reach(db, view, forward, base)
        .expect("reaches Base")
        .expect("parameterized");
    assert_eq!(forward_base.len(), 1);
    assert!(matches!(
        forward_base[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == forward
    ));

    let forward_iface = owner_reach(db, view, forward, iface)
        .expect("reaches Iface")
        .expect("parameterized");
    assert_eq!(forward_iface.len(), 2);
    assert!(matches!(
        forward_iface[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == forward
    ));
    assert!(matches!(
        forward_iface[1].kind(db),
        TypeKind::Applied { base: b, .. } if *b == string
    ));

    // SwappedSub<A, B> -> Iface<B, A>
    let swapped_iface = owner_reach(db, view, swapped, iface)
        .expect("reaches Iface")
        .expect("parameterized");
    assert_eq!(swapped_iface.len(), 2);
    assert!(matches!(
        swapped_iface[0].kind(db),
        TypeKind::TypeParam { owner, index: 1 } if *owner == swapped
    ));
    assert!(matches!(
        swapped_iface[1].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == swapped
    ));

    // Non-generic inheritance yields Some(Some([]))
    assert_eq!(
        owner_reach(db, view, plain_sub, plain_base),
        Some(Some(vec![]))
    );
}

#[test]
fn owner_reach_multi_hop_and_diamond_hierarchies() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Box<E> {}\n\
         class Pair<F, S> {}\n\
         interface Root<R> {}\n\
         interface Left<L> extends Root<Box<L>> {}\n\
         interface Right<W> extends Root<Box<W>> {}\n\
         class Level1<A> implements Left<A> {}\n\
         class Level2<B> extends Level1<Pair<B, String>> implements Right<Pair<B, String>> {}\n\
         class Leaf extends Level2<Integer> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let box_id = class_id(db, view, "p", "Box");
    let pair_id = class_id(db, view, "p", "Pair");
    let root_id = class_id(db, view, "p", "Root");
    let left_id = class_id(db, view, "p", "Left");
    let level1_id = class_id(db, view, "p", "Level1");
    let level2_id = class_id(db, view, "p", "Level2");
    let leaf_id = class_id(db, view, "p", "Leaf");
    let string_id = class_id(db, view, "java.lang", "String");
    let integer_id = class_id(db, view, "java.lang", "Integer");

    // Level2<B> -> Root<Box<Pair<B, String>>>
    let l2_root = owner_reach(db, view, level2_id, root_id)
        .expect("Level2 reaches Root")
        .expect("parameterized");
    assert_eq!(l2_root.len(), 1);
    let TypeKind::Applied {
        base: b0, args: a0, ..
    } = l2_root[0].kind(db)
    else {
        panic!(
            "expected Box<Pair<B, String>>, got {:?}",
            l2_root[0].kind(db)
        );
    };
    assert_eq!(*b0, box_id);
    let inner_pair = a0[0].inner().expect("Box arg");
    let TypeKind::Applied {
        base: b1, args: a1, ..
    } = inner_pair.kind(db)
    else {
        panic!("expected Pair<B, String>, got {:?}", inner_pair.kind(db));
    };
    assert_eq!(*b1, pair_id);
    assert!(matches!(
        a1[0].inner().expect("Pair.0").kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == level2_id
    ));
    assert!(matches!(
        a1[1].inner().expect("Pair.1").kind(db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));

    // Leaf -> Level1<Pair<Integer, String>> -> Left<Pair<Integer, String>> -> Root<Box<Pair<Integer, String>>>
    let leaf_l1 = owner_reach(db, view, leaf_id, level1_id)
        .expect("Leaf reaches Level1")
        .expect("parameterized");
    assert!(matches!(
        leaf_l1[0].kind(db),
        TypeKind::Applied { base, .. } if *base == pair_id
    ));

    let leaf_left = owner_reach(db, view, leaf_id, left_id)
        .expect("Leaf reaches Left")
        .expect("parameterized");
    assert_eq!(leaf_left, leaf_l1);

    let leaf_root = owner_reach(db, view, leaf_id, root_id)
        .expect("Leaf reaches Root")
        .expect("parameterized");
    let TypeKind::Applied {
        base: rb, args: ra, ..
    } = leaf_root[0].kind(db)
    else {
        panic!("expected Box");
    };
    assert_eq!(*rb, box_id);
    let TypeKind::Applied {
        base: pb, args: pa, ..
    } = ra[0].inner().expect("Box arg").kind(db)
    else {
        panic!("expected Pair");
    };
    assert_eq!(*pb, pair_id);
    assert!(matches!(
        pa[0].inner().expect("Pair.0").kind(db),
        TypeKind::Applied { base, .. } if *base == integer_id
    ));
    assert!(matches!(
        pa[1].inner().expect("Pair.1").kind(db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));
}

#[test]
fn owner_reach_raw_supertype_direct_and_transitive() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface TopIface<T> {}\n\
         class Top<T> implements TopIface<T> {}\n\
         class Mid<U> extends Top<U> {}\n\
         class RawSub extends Top {}\n\
         class GenRawSub<X> extends Mid {}\n\
         class RawIfaceSub implements TopIface {}\n\
         class LeafUnderRaw extends GenRawSub<String> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let top_iface = class_id(db, view, "p", "TopIface");
    let top = class_id(db, view, "p", "Top");
    let mid = class_id(db, view, "p", "Mid");
    let raw_sub = class_id(db, view, "p", "RawSub");
    let gen_raw_sub = class_id(db, view, "p", "GenRawSub");
    let raw_iface_sub = class_id(db, view, "p", "RawIfaceSub");
    let leaf_under_raw = class_id(db, view, "p", "LeafUnderRaw");

    // Direct raw superclass and inherited interface through it are both raw: Some(None).
    assert_eq!(owner_reach(db, view, raw_sub, top), Some(None));
    assert_eq!(owner_reach(db, view, raw_sub, top_iface), Some(None));

    // Generic subclass extending raw Mid reaches Mid, Top, and TopIface raw.
    assert_eq!(owner_reach(db, view, gen_raw_sub, mid), Some(None));
    assert_eq!(owner_reach(db, view, gen_raw_sub, top), Some(None));
    assert_eq!(owner_reach(db, view, gen_raw_sub, top_iface), Some(None));

    // Direct raw interface.
    assert_eq!(owner_reach(db, view, raw_iface_sub, top_iface), Some(None));

    // Parameterized subclass of GenRawSub reaches GenRawSub parameterized, but Mid/Top raw!
    let leaf_gen = owner_reach(db, view, leaf_under_raw, gen_raw_sub)
        .expect("reaches GenRawSub")
        .expect("parameterized");
    assert_eq!(leaf_gen.len(), 1);
    assert_eq!(owner_reach(db, view, leaf_under_raw, mid), Some(None));
    assert_eq!(owner_reach(db, view, leaf_under_raw, top), Some(None));
}

#[test]
fn owner_reach_unrelated_and_reverse_direction_returns_none() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface I<T> {}\n\
         class Base<T> {}\n\
         class Sub extends Base<String> implements I<Integer> {}\n\
         class Unrelated<T> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let iface = class_id(db, view, "p", "I");
    let base = class_id(db, view, "p", "Base");
    let sub = class_id(db, view, "p", "Sub");
    let unrelated = class_id(db, view, "p", "Unrelated");

    // Unrelated types.
    assert_eq!(owner_reach(db, view, sub, unrelated), None);
    assert_eq!(owner_reach(db, view, unrelated, base), None);
    assert_eq!(owner_reach(db, view, base, iface), None);

    // Reverse direction (superclass cannot reach subclass).
    assert_eq!(owner_reach(db, view, base, sub), None);
    assert_eq!(owner_reach(db, view, iface, sub), None);
}

#[test]
fn owner_reach_wildcard_supertype_args() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Box<E> {}\n\
         class Holder<T> {}\n\
         class SubWildCov extends Holder<Box<? extends Number>> {}\n\
         class SubWildContra extends Holder<Box<? super Integer>> {}\n\
         class SubWildStar extends Holder<Box<?>> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let box_id = class_id(db, view, "p", "Box");
    let holder_id = class_id(db, view, "p", "Holder");
    let sub_cov = class_id(db, view, "p", "SubWildCov");
    let sub_contra = class_id(db, view, "p", "SubWildContra");
    let sub_star = class_id(db, view, "p", "SubWildStar");
    let number_id = class_id(db, view, "java.lang", "Number");
    let integer_id = class_id(db, view, "java.lang", "Integer");

    let cov_args = owner_reach(db, view, sub_cov, holder_id)
        .expect("reaches Holder")
        .expect("parameterized");
    assert_eq!(cov_args.len(), 1);
    let TypeKind::Applied { base, args, .. } = cov_args[0].kind(db) else {
        panic!("expected Box<? extends Number>");
    };
    assert_eq!(*base, box_id);
    assert!(matches!(
        &args[0],
        TypeArg::Covariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == number_id)
    ));

    let contra_args = owner_reach(db, view, sub_contra, holder_id)
        .expect("reaches Holder")
        .expect("parameterized");
    let TypeKind::Applied { base, args, .. } = contra_args[0].kind(db) else {
        panic!("expected Box<? super Integer>");
    };
    assert_eq!(*base, box_id);
    assert!(matches!(
        &args[0],
        TypeArg::Contravariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == integer_id)
    ));

    let star_args = owner_reach(db, view, sub_star, holder_id)
        .expect("reaches Holder")
        .expect("parameterized");
    let TypeKind::Applied { base, args, .. } = star_args[0].kind(db) else {
        panic!("expected Box<?>");
    };
    assert_eq!(*base, box_id);
    assert!(matches!(&args[0], TypeArg::Star));
}

#[test]
fn owner_reach_inner_class_parameterized_vs_raw_enclosing() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Outer<T> {\n\
             class Inner<U> {}\n\
             class PlainInner {}\n\
             static class StaticNested<S> {}\n\
         }\n\
         class ParamSubInner extends Outer<String>.Inner<Integer> {}\n\
         class ParamSubPlainInner extends Outer<String>.PlainInner {}\n\
         class RawSubPlainInner extends Outer.PlainInner {}\n\
         class SubStatic extends Outer.StaticNested<Long> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let outer = class_id(db, view, "p", "Outer");
    let inner = nested_id(db, view, outer, "Inner");
    let plain_inner = nested_id(db, view, outer, "PlainInner");
    let static_nested = nested_id(db, view, outer, "StaticNested");
    let param_sub_inner = class_id(db, view, "p", "ParamSubInner");
    let param_sub_plain = class_id(db, view, "p", "ParamSubPlainInner");
    let raw_sub_plain = class_id(db, view, "p", "RawSubPlainInner");
    let sub_static = class_id(db, view, "p", "SubStatic");
    let integer_id = class_id(db, view, "java.lang", "Integer");
    let long_id = class_id(db, view, "java.lang", "Long");

    // Outer<String>.Inner<Integer>: Inner's own arg is Integer.
    let args = owner_reach(db, view, param_sub_inner, inner)
        .expect("reaches Inner")
        .expect("parameterized");
    assert_eq!(args.len(), 1);
    assert!(matches!(
        args[0].kind(db),
        TypeKind::Applied { base, .. } if *base == integer_id
    ));

    // Outer<String>.PlainInner: not raw, PlainInner has 0 own type params.
    assert_eq!(
        owner_reach(db, view, param_sub_plain, plain_inner),
        Some(Some(vec![]))
    );

    // Outer.PlainInner: raw enclosing makes it raw -> Some(None).
    assert_eq!(
        owner_reach(db, view, raw_sub_plain, plain_inner),
        Some(None)
    );

    // Static nested class ignores outer's generic params.
    let static_args = owner_reach(db, view, sub_static, static_nested)
        .expect("reaches StaticNested")
        .expect("parameterized");
    assert_eq!(static_args.len(), 1);
    assert!(matches!(
        static_args[0].kind(db),
        TypeKind::Applied { base, .. } if *base == long_id
    ));
}

#[test]
fn owner_reach_bytecode_and_kotlin_hierarchies() {
    let mut tdb = TestDb::new();
    let _reader = install_memory_classpath(
        tdb.db_mut(),
        &[
            (
                "lib/Base",
                ClassFileBuilder::build(
                    &ClassSpec::new("lib/Base").sig("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
                ),
            ),
            (
                "lib/ParamSub",
                ClassFileBuilder::build(
                    &ClassSpec::new("lib/ParamSub")
                        .super_class("lib/Base")
                        .sig("Llib/Base<Ljava/lang/String;>;"),
                ),
            ),
            (
                "lib/RawSub",
                ClassFileBuilder::build(&ClassSpec::new("lib/RawSub").super_class("lib/Base")),
            ),
        ],
    );
    tdb.add_java(JAVA_LANG_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         open class KBase<T>\n\
         class KSub : KBase<String>()\n\
         class KForward<X> : KBase<X>()\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);

    let lib_base = classpath_type_id(db, "lib", "Base").expect("lib.Base");
    let lib_param = classpath_type_id(db, "lib", "ParamSub").expect("lib.ParamSub");
    let lib_raw = classpath_type_id(db, "lib", "RawSub").expect("lib.RawSub");

    let param_args = owner_reach(db, view, lib_param, lib_base)
        .expect("ParamSub reaches Base")
        .expect("parameterized");
    assert_eq!(param_args.len(), 1);
    assert_eq!(owner_reach(db, view, lib_raw, lib_base), Some(None));
    assert_eq!(owner_reach(db, view, lib_base, lib_param), None);

    let k_base = class_id(db, view, "k", "KBase");
    let k_sub = class_id(db, view, "k", "KSub");
    let k_forward = class_id(db, view, "k", "KForward");

    let k_sub_args = owner_reach(db, view, k_sub, k_base)
        .expect("KSub reaches KBase")
        .expect("parameterized");
    assert_eq!(k_sub_args.len(), 1);
    let k_fwd_args = owner_reach(db, view, k_forward, k_base)
        .expect("KForward reaches KBase")
        .expect("parameterized");
    assert_eq!(k_fwd_args.len(), 1);
    assert!(matches!(
        k_fwd_args[0].kind(db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == k_forward
    ));
}

// ============================================================================
// owner_enclosing
// ============================================================================

#[test]
fn owner_enclosing_same_class_and_non_inner_return_none() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Base<T> {}\n\
         class Sub extends Base<String> {}\n\
         class PlainOuter { class PlainInner {} }\n\
         class SubPlainInner extends PlainOuter.PlainInner {}\n\
         class GenOuter<T> { static class StaticNested {} }\n\
         class SubStatic extends GenOuter.StaticNested {}\n\
         class Unrelated {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let base = class_id(db, view, "p", "Base");
    let sub = class_id(db, view, "p", "Sub");
    let plain_outer = class_id(db, view, "p", "PlainOuter");
    let plain_inner = nested_id(db, view, plain_outer, "PlainInner");
    let sub_plain_inner = class_id(db, view, "p", "SubPlainInner");
    let gen_outer = class_id(db, view, "p", "GenOuter");
    let static_nested = nested_id(db, view, gen_outer, "StaticNested");
    let sub_static = class_id(db, view, "p", "SubStatic");
    let unrelated = class_id(db, view, "p", "Unrelated");

    // owner == class is always None.
    assert_eq!(owner_enclosing(db, view, base, base), None);
    assert_eq!(owner_enclosing(db, view, plain_inner, plain_inner), None);
    // Top-level supertype has no enclosing type.
    assert_eq!(owner_enclosing(db, view, sub, base), None);
    // Non-generic outer's inner class has outer == None.
    assert_eq!(
        owner_enclosing(db, view, sub_plain_inner, plain_inner),
        None
    );
    // Static nested class of a generic outer has no enclosing instance.
    assert_eq!(owner_enclosing(db, view, sub_static, static_nested), None);
    // Unrelated classes return None.
    assert_eq!(owner_enclosing(db, view, unrelated, plain_inner), None);
    assert_eq!(owner_enclosing(db, view, sub, unrelated), None);
}

#[test]
fn owner_enclosing_inner_class_via_parameterized_enclosing_subclass() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Standard<R, C, V> {\n\
             class Row {}\n\
         }\n\
         class Tree<R, C, V> extends Standard<R, C, V> {\n\
             class TreeRow extends Row {}\n\
         }\n\
         class ConcreteTable extends Standard<String, Integer, Long> {\n\
             class ConcreteRow extends Row {}\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let standard = class_id(db, view, "p", "Standard");
    let row = nested_id(db, view, standard, "Row");
    let tree = class_id(db, view, "p", "Tree");
    let tree_row = nested_id(db, view, tree, "TreeRow");
    let concrete_table = class_id(db, view, "p", "ConcreteTable");
    let concrete_row = nested_id(db, view, concrete_table, "ConcreteRow");
    let string_id = class_id(db, view, "java.lang", "String");
    let integer_id = class_id(db, view, "java.lang", "Integer");
    let long_id = class_id(db, view, "java.lang", "Long");

    // Tree.TreeRow reaches Standard.Row with outer Standard<Tree::R, Tree::C, Tree::V>.
    let tree_outer =
        owner_enclosing(db, view, tree_row, row).expect("TreeRow has Standard<R, C, V> outer");
    let TypeKind::Applied { base, args, outer } = tree_outer.kind(db) else {
        panic!("expected Applied Standard<R, C, V>");
    };
    assert_eq!(*base, standard);
    assert!(outer.is_none());
    assert_eq!(args.len(), 3);
    for idx in 0..3u16 {
        assert!(matches!(
            args[idx as usize].inner().expect("arg").kind(db),
            TypeKind::TypeParam { owner, index } if *owner == tree && *index == idx
        ));
    }

    // ConcreteTable.ConcreteRow reaches Standard.Row with outer Standard<String, Integer, Long>.
    let concrete_outer = owner_enclosing(db, view, concrete_row, row)
        .expect("ConcreteRow has Standard<String, Integer, Long> outer");
    let TypeKind::Applied { base, args, .. } = concrete_outer.kind(db) else {
        panic!("expected Applied Standard<String, Integer, Long>");
    };
    assert_eq!(*base, standard);
    assert_eq!(args.len(), 3);
    assert!(matches!(
        args[0].inner().expect("arg 0").kind(db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));
    assert!(matches!(
        args[1].inner().expect("arg 1").kind(db),
        TypeKind::Applied { base, .. } if *base == integer_id
    ));
    assert!(matches!(
        args[2].inner().expect("arg 2").kind(db),
        TypeKind::Applied { base, .. } if *base == long_id
    ));
}

#[test]
fn owner_enclosing_direct_qualified_extends_and_raw_outer() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Outer<T> {\n\
             class Inner {}\n\
         }\n\
         class DirectParam extends Outer<String>.Inner {}\n\
         class DirectRaw extends Outer.Inner {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let outer = class_id(db, view, "p", "Outer");
    let inner = nested_id(db, view, outer, "Inner");
    let direct_param = class_id(db, view, "p", "DirectParam");
    let direct_raw = class_id(db, view, "p", "DirectRaw");
    let string_id = class_id(db, view, "java.lang", "String");

    let param_outer =
        owner_enclosing(db, view, direct_param, inner).expect("DirectParam has Outer<String>");
    let TypeKind::Applied { base, args, .. } = param_outer.kind(db) else {
        panic!("expected Applied Outer<String>");
    };
    assert_eq!(*base, outer);
    assert_eq!(args.len(), 1);
    assert!(matches!(
        args[0].inner().expect("arg").kind(db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));

    // Raw enclosing still returns the erased outer Outer.
    let raw_outer = owner_enclosing(db, view, direct_raw, inner).expect("DirectRaw has raw Outer");
    let TypeKind::Applied { base, args, .. } = raw_outer.kind(db) else {
        panic!("expected Applied raw Outer");
    };
    assert_eq!(*base, outer);
    assert!(args.is_empty());
}

#[test]
fn owner_enclosing_kotlin_inner_class_inheritance() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_LANG_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         open class Outer<T> {\n\
             open inner class Inner\n\
             open class Nested\n\
         }\n\
         class Sub : Outer<String>() {\n\
             inner class SubInner : Inner()\n\
             class SubNested : Outer.Nested()\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);

    let outer = class_id(db, view, "k", "Outer");
    let inner = nested_id(db, view, outer, "Inner");
    let nested = nested_id(db, view, outer, "Nested");
    let sub = class_id(db, view, "k", "Sub");
    let sub_inner = nested_id(db, view, sub, "SubInner");
    let sub_nested = nested_id(db, view, sub, "SubNested");

    let enc = owner_enclosing(db, view, sub_inner, inner).expect("SubInner reaches Outer<String>");
    let TypeKind::Applied { base, args, .. } = enc.kind(db) else {
        panic!("expected Applied Outer<String>");
    };
    assert_eq!(*base, outer);
    assert_eq!(args.len(), 1);

    // Non-inner nested class has no enclosing instance.
    assert_eq!(owner_enclosing(db, view, sub_nested, nested), None);
}
