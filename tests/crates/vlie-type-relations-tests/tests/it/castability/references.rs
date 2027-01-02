// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn null_to_reference_and_reference_to_null() {
    let (test_db, primary) = jdk_db(&["class Box<T> {}"]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let list_str = applied(
        db,
        lookup(db, "java.util", "List"),
        &[TypeArg::Invariant(string)],
    );
    let str_arr = array(db, string);
    let int_arr = array(db, Type::new_primitive(db, PrimitiveType::Int));
    let box_id = lookup(db, "", "Box");
    let tp = tparam(db, box_id, 0);
    let cap = captured(db, box_id, 0, object, None, 1);

    for null_ty in [
        Type::java_null_type(db),
        Type::null_type(db),
        Type::new_never(db, Nullability::NotNull),
    ] {
        for target in [object, string, list_str, str_arr, int_arr, tp, cap, null_ty] {
            assert_eq!(castability(db, view, null_ty, target), Castability::Checked);
        }
        assert_eq!(
            castability(db, view, null_ty, Type::new_error(db)),
            Castability::Unknown
        );
    }

    assert_eq!(
        castability(db, view, object, Type::java_null_type(db)),
        Castability::Unknown
    );
    assert_eq!(
        castability(db, view, str_arr, Type::null_type(db)),
        Castability::Unknown
    );
}

// ---------------------------------------------------------------------------
// castability: class-to-class, final classes, records, sealed, interfaces
// ---------------------------------------------------------------------------

#[test]
fn class_to_class_inheritance_and_unrelated_classes() {
    let (test_db, primary) = jdk_db(&[
        "class Animal {} class Mammal extends Animal {} class Dog extends Mammal {} class Cat extends Mammal {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let animal = applied(db, lookup(db, "", "Animal"), &[]);
    let animal_null = applied_null(db, lookup(db, "", "Animal"), &[], Nullability::Nullable);
    let mammal = applied(db, lookup(db, "", "Mammal"), &[]);
    let dog = applied(db, lookup(db, "", "Dog"), &[]);
    let cat = applied(db, lookup(db, "", "Cat"), &[]);

    assert_eq!(castability(db, view, animal, animal), Castability::Checked);
    assert_eq!(
        castability(db, view, animal, animal_null),
        Castability::Checked
    );
    assert_eq!(castability(db, view, dog, mammal), Castability::Checked);
    assert_eq!(castability(db, view, dog, animal), Castability::Checked);
    assert_eq!(castability(db, view, dog, object), Castability::Checked);
    assert_eq!(castability(db, view, object, dog), Castability::Checked);
    assert_eq!(castability(db, view, animal, dog), Castability::Checked);
    assert_eq!(castability(db, view, mammal, dog), Castability::Checked);
    assert_eq!(castability(db, view, dog, cat), Castability::Never);
    assert_eq!(castability(db, view, cat, dog), Castability::Never);
}

#[test]
fn final_class_record_and_sealed_subclass_interface_castability() {
    let (test_db, primary) = jdk_db(&[
        "interface Marker {} interface Other {} interface Tag<T> {}",
        "class Open {} class OpenGen<T> {}",
        "final class Closed implements Marker {}",
        "final class ClosedGen<T> implements Tag<T> {}",
        "record Point(int x, int y) implements Marker {}",
        "record PlainRec(int x) {}",
        "sealed class Shape permits Circle {} final class Circle extends Shape {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let marker = applied(db, lookup(db, "", "Marker"), &[]);
    let other = applied(db, lookup(db, "", "Other"), &[]);
    let tag_id = lookup(db, "", "Tag");
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let tag_str = applied(db, tag_id, &[TypeArg::Invariant(string)]);
    let tag_star = applied(db, tag_id, &[TypeArg::Star]);
    let tag_raw = applied(db, tag_id, &[]);

    let open = applied(db, lookup(db, "", "Open"), &[]);
    let open_gen_str = applied(db, lookup(db, "", "OpenGen"), &[TypeArg::Invariant(string)]);
    let closed = applied(db, lookup(db, "", "Closed"), &[]);
    let closed_gen_id = lookup(db, "", "ClosedGen");
    let closed_gen_str = applied(db, closed_gen_id, &[TypeArg::Invariant(string)]);
    let closed_gen_int = applied(db, closed_gen_id, &[TypeArg::Invariant(integer)]);
    let closed_gen_star = applied(db, closed_gen_id, &[TypeArg::Star]);
    let point = applied(db, lookup(db, "", "Point"), &[]);
    let plain_rec = applied(db, lookup(db, "", "PlainRec"), &[]);
    let shape = applied(db, lookup(db, "", "Shape"), &[]);
    let circle = applied(db, lookup(db, "", "Circle"), &[]);

    // Final class implementing Marker vs unimplemented Other.
    assert_eq!(castability(db, view, closed, marker), Castability::Checked);
    assert_eq!(castability(db, view, marker, closed), Castability::Checked);
    assert_eq!(castability(db, view, closed, other), Castability::Never);
    assert_eq!(castability(db, view, other, closed), Castability::Never);
    assert_eq!(castability(db, view, closed, tag_str), Castability::Never);
    assert_eq!(castability(db, view, tag_str, closed), Castability::Never);

    // Final generic class implementing Tag<T>.
    assert_eq!(
        castability(db, view, closed_gen_str, tag_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, tag_str, closed_gen_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, closed_gen_int, tag_str),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, tag_str, closed_gen_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, closed_gen_star, tag_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, tag_star, closed_gen_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, closed_gen_str, other),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, other, closed_gen_str),
        Castability::Never
    );

    // Records are implicitly final.
    assert_eq!(castability(db, view, point, marker), Castability::Checked);
    assert_eq!(castability(db, view, marker, point), Castability::Checked);
    assert_eq!(castability(db, view, point, other), Castability::Never);
    assert_eq!(castability(db, view, other, point), Castability::Never);
    assert_eq!(castability(db, view, plain_rec, marker), Castability::Never);
    assert_eq!(castability(db, view, marker, plain_rec), Castability::Never);

    // Non-final class casts to any interface; unchecked when target is parameterized.
    assert_eq!(castability(db, view, open, other), Castability::Checked);
    assert_eq!(castability(db, view, other, open), Castability::Checked);
    assert_eq!(castability(db, view, open, tag_str), Castability::Unchecked);
    assert_eq!(castability(db, view, open, tag_star), Castability::Checked);
    assert_eq!(castability(db, view, open, tag_raw), Castability::Checked);
    assert_eq!(castability(db, view, tag_str, open), Castability::Checked);
    assert_eq!(
        castability(db, view, tag_str, open_gen_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, open_gen_str, tag_str),
        Castability::Unchecked
    );

    // Sealed class with final permitted subclass.
    assert_eq!(castability(db, view, circle, other), Castability::Never);
    assert_eq!(castability(db, view, other, circle), Castability::Never);
    assert_eq!(castability(db, view, shape, circle), Castability::Checked);
    assert_eq!(castability(db, view, circle, shape), Castability::Checked);
    assert_eq!(castability(db, view, shape, other), Castability::Checked);
}

#[test]
fn interface_to_interface_and_shared_superinterface_side_casts() {
    let (test_db, primary) = jdk_db(&[
        "interface I {} interface J {} interface Box<T> {}",
        "interface StrBox extends Box<String> {} interface IntBox extends Box<Integer> {}",
        "interface StrBox2 extends Box<String> {}",
        "interface MidStr extends StrBox {} interface LeafStr extends MidStr {}",
        "interface MidInt extends IntBox {} interface LeafInt extends MidInt {}",
        "interface GenA<T> extends Box<T> {} interface GenB<U> extends Box<U> {}",
        "interface Diamond extends StrBox, StrBox2 {}",
        "class OpenStrBox implements Box<String> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let i = applied(db, lookup(db, "", "I"), &[]);
    let j = applied(db, lookup(db, "", "J"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let box_str = applied(db, lookup(db, "", "Box"), &[TypeArg::Invariant(string)]);
    let str_box = applied(db, lookup(db, "", "StrBox"), &[]);
    let str_box2 = applied(db, lookup(db, "", "StrBox2"), &[]);
    let int_box = applied(db, lookup(db, "", "IntBox"), &[]);
    let leaf_str = applied(db, lookup(db, "", "LeafStr"), &[]);
    let leaf_int = applied(db, lookup(db, "", "LeafInt"), &[]);
    let gen_a_str = applied(db, lookup(db, "", "GenA"), &[TypeArg::Invariant(string)]);
    let gen_a_star = applied(db, lookup(db, "", "GenA"), &[TypeArg::Star]);
    let gen_b_str = applied(db, lookup(db, "", "GenB"), &[TypeArg::Invariant(string)]);
    let gen_b_int = applied(db, lookup(db, "", "GenB"), &[TypeArg::Invariant(integer)]);
    let gen_b_star = applied(db, lookup(db, "", "GenB"), &[TypeArg::Star]);
    let diamond = applied(db, lookup(db, "", "Diamond"), &[]);
    let open_str_box = applied(db, lookup(db, "", "OpenStrBox"), &[]);

    // Unrelated interfaces.
    assert_eq!(castability(db, view, i, j), Castability::Checked);
    assert_eq!(castability(db, view, i, box_str), Castability::Unchecked);
    assert_eq!(castability(db, view, box_str, i), Castability::Checked);

    // Direct and deep shared superinterfaces with disjoint arguments -> Never.
    assert_eq!(castability(db, view, str_box, int_box), Castability::Never);
    assert_eq!(castability(db, view, int_box, str_box), Castability::Never);
    assert_eq!(
        castability(db, view, leaf_str, leaf_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, leaf_int, leaf_str),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, gen_a_str, gen_b_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, open_str_box, int_box),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_box, open_str_box),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, open_str_box, leaf_int),
        Castability::Never
    );
    assert_eq!(castability(db, view, diamond, int_box), Castability::Never);

    // Compatible shared superinterfaces.
    assert_eq!(
        castability(db, view, str_box, str_box2),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, open_str_box, str_box),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, gen_a_str, gen_b_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, gen_a_star, gen_b_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, gen_a_str, gen_b_star),
        Castability::Checked
    );
}

// ---------------------------------------------------------------------------
// castability: generic disjointness, wildcards, raw types, unbounded bounds
// ---------------------------------------------------------------------------

#[test]
fn generic_invariant_and_wildcard_disjointness() {
    let (test_db, primary) = jdk_db(&[]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let double = applied(db, lookup(db, "java.lang", "Double"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let map_id = lookup(db, "java.util", "Map");

    let list = |arg| applied(db, list_id, &[arg]);
    let list_str = list(TypeArg::Invariant(string));
    let list_int = list(TypeArg::Invariant(integer));
    let list_num = list(TypeArg::Invariant(number));
    let list_ext_num = list(TypeArg::Covariant(number));
    let list_ext_int = list(TypeArg::Covariant(integer));
    let list_ext_str = list(TypeArg::Covariant(string));
    let list_ext_ser = list(TypeArg::Covariant(serializable));
    let list_ext_obj = list(TypeArg::Covariant(object));
    let list_sup_int = list(TypeArg::Contravariant(integer));
    let list_sup_num = list(TypeArg::Contravariant(number));
    let list_sup_str = list(TypeArg::Contravariant(string));
    let list_star = list(TypeArg::Star);

    // Invariant vs Invariant.
    assert_eq!(
        castability(db, view, list_str, list_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_num, list_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_str, list_str),
        Castability::Checked
    );

    // Covariant vs Invariant.
    assert_eq!(
        castability(db, view, list_ext_num, list_str),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_str, list_ext_num),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_ext_num, list_int),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_int, list_ext_num),
        Castability::Checked
    );

    // Covariant vs Covariant.
    assert_eq!(
        castability(db, view, list_ext_str, list_ext_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_ext_num, list_ext_ser),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_ext_int, list_ext_num),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_ext_num, list_ext_int),
        Castability::Unchecked
    );

    // Contravariant vs Invariant.
    assert_eq!(
        castability(db, view, list_sup_int, list_num),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_num, list_sup_int),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_sup_num, list_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_int, list_sup_num),
        Castability::Never
    );

    // Contravariant vs Contravariant: never disjoint (Object satisfies both).
    assert_eq!(
        castability(db, view, list_sup_int, list_sup_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_sup_num, list_sup_int),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_sup_int, list_sup_num),
        Castability::Unchecked
    );

    // Covariant vs Contravariant.
    assert_eq!(
        castability(db, view, list_ext_num, list_sup_int),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_sup_int, list_ext_num),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_ext_int, list_sup_num),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_sup_num, list_ext_int),
        Castability::Never
    );

    // Unbounded wildcards (`?` and `? extends Object`).
    assert_eq!(
        castability(db, view, list_star, list_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_str, list_star),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_str, list_ext_obj),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_ext_obj, list_str),
        Castability::Unchecked
    );

    // Multi-parameter Map disjointness.
    let map_str_int = applied(
        db,
        map_id,
        &[TypeArg::Invariant(string), TypeArg::Invariant(integer)],
    );
    let map_str_dbl = applied(
        db,
        map_id,
        &[TypeArg::Invariant(string), TypeArg::Invariant(double)],
    );
    let map_star_int = applied(db, map_id, &[TypeArg::Star, TypeArg::Invariant(integer)]);
    assert_eq!(
        castability(db, view, map_str_int, map_str_dbl),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, map_star_int, map_str_int),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, map_str_int, map_star_int),
        Castability::Checked
    );
}

#[test]
fn raw_types_and_declared_bound_unbounded_wildcards() {
    let (test_db, primary) = jdk_db(&[
        "class Node {} class SubNode extends Node {}",
        "class NodeList<N extends Node> {}",
        "class MultiNode<N extends Node & java.io.Serializable> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let array_list_id = lookup(db, "java.util", "ArrayList");
    let node = applied(db, lookup(db, "", "Node"), &[]);
    let sub_node = applied(db, lookup(db, "", "SubNode"), &[]);
    let node_list_id = lookup(db, "", "NodeList");
    let multi_node_id = lookup(db, "", "MultiNode");

    let list_raw = applied(db, list_id, &[]);
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_star = applied(db, list_id, &[TypeArg::Star]);
    let list_ext_obj = applied(db, list_id, &[TypeArg::Covariant(object)]);
    let al_raw = applied(db, array_list_id, &[]);

    assert_eq!(
        castability(db, view, list_raw, list_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_str, list_raw),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_raw, list_star),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_raw, list_ext_obj),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, al_raw, list_str),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_str, al_raw),
        Castability::Checked
    );

    // `? extends Node` on `NodeList<N extends Node>` covers every argument the parameter admits.
    let nl_raw = applied(db, node_list_id, &[]);
    let nl_ext_node = applied(db, node_list_id, &[TypeArg::Covariant(node)]);
    let nl_ext_sub = applied(db, node_list_id, &[TypeArg::Covariant(sub_node)]);
    assert_eq!(
        castability(db, view, object, nl_ext_node),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, nl_raw, nl_ext_node),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, nl_raw, nl_ext_sub),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, object, nl_ext_sub),
        Castability::Unchecked
    );

    // Multi-bounded parameter: `? extends Serializable` contains every valid `N`.
    let mn_ext_ser = applied(db, multi_node_id, &[TypeArg::Covariant(serializable)]);
    let mn_ext_node = applied(db, multi_node_id, &[TypeArg::Covariant(node)]);
    assert_eq!(
        castability(db, view, object, mn_ext_ser),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, object, mn_ext_node),
        Castability::Checked
    );
}

#[test]
fn downcast_settled_by_as_sub_and_unsettled_extra_params() {
    let (test_db, primary) = jdk_db(&[
        "class TaggedList<T, Tag> extends java.util.ArrayList<T> {}",
        "interface Pair<A, B> {} class SamePair<T> implements Pair<T, T> {}",
        "interface Box<T> {} class BoxList<T> implements Box<java.util.List<T>> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let array_list_id = lookup(db, "java.util", "ArrayList");
    let tagged_id = lookup(db, "", "TaggedList");
    let pair_id = lookup(db, "", "Pair");
    let same_pair_id = lookup(db, "", "SamePair");
    let box_id = lookup(db, "", "Box");
    let box_list_id = lookup(db, "", "BoxList");

    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let al_str = applied(db, array_list_id, &[TypeArg::Invariant(string)]);
    let al_int = applied(db, array_list_id, &[TypeArg::Invariant(integer)]);

    assert_eq!(
        castability(db, view, list_str, al_str),
        Castability::Checked
    );
    assert_eq!(castability(db, view, list_str, al_int), Castability::Never);

    let tagged_str_star = applied(db, tagged_id, &[TypeArg::Invariant(string), TypeArg::Star]);
    let tagged_str_int = applied(
        db,
        tagged_id,
        &[TypeArg::Invariant(string), TypeArg::Invariant(integer)],
    );
    assert_eq!(
        castability(db, view, list_str, tagged_str_star),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, list_str, tagged_str_int),
        Castability::Unchecked
    );

    let pair_ss = applied(
        db,
        pair_id,
        &[TypeArg::Invariant(string), TypeArg::Invariant(string)],
    );
    let pair_si = applied(
        db,
        pair_id,
        &[TypeArg::Invariant(string), TypeArg::Invariant(integer)],
    );
    let same_pair_str = applied(db, same_pair_id, &[TypeArg::Invariant(string)]);
    assert_eq!(
        castability(db, view, pair_ss, same_pair_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, pair_si, same_pair_str),
        Castability::Never
    );

    let box_list_str = applied(db, box_id, &[TypeArg::Invariant(list_str)]);
    let bl_str = applied(db, box_list_id, &[TypeArg::Invariant(string)]);
    let bl_int = applied(db, box_list_id, &[TypeArg::Invariant(integer)]);
    assert_eq!(
        castability(db, view, box_list_str, bl_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, box_list_str, bl_int),
        Castability::Never
    );
}

// ---------------------------------------------------------------------------
// REGRESSION TEST: as_super preserving `outer` (enclosing generic arguments)
// ---------------------------------------------------------------------------

#[test]
fn as_super_preserves_outer_for_inner_class_disjointness() {
    let (test_db, primary) = jdk_db(&[
        "class Outer<T> { class Inner {} class ParamInner<U> {} }",
        "class SubStr extends Outer<String>.Inner {}",
        "class SubInt extends Outer<Integer>.Inner {}",
        "class SubBoth extends Outer<String>.ParamInner<Integer> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let outer_id = lookup(db, "", "Outer");
    let inner_id = nested(db, view, outer_id, "Inner");
    let param_inner_id = nested(db, view, outer_id, "ParamInner");

    let outer_str = applied(db, outer_id, &[TypeArg::Invariant(string)]);
    let outer_int = applied(db, outer_id, &[TypeArg::Invariant(integer)]);
    let outer_star = applied(db, outer_id, &[TypeArg::Star]);
    let outer_raw = applied(db, outer_id, &[]);

    let outer_str_inner = applied_outer(db, inner_id, &[], outer_str);
    let outer_int_inner = applied_outer(db, inner_id, &[], outer_int);
    let outer_star_inner = applied_outer(db, inner_id, &[], outer_star);
    let outer_raw_inner = applied_outer(db, inner_id, &[], outer_raw);

    let sub_str = applied(db, lookup(db, "", "SubStr"), &[]);
    let sub_int = applied(db, lookup(db, "", "SubInt"), &[]);

    // Disjoint outer arguments must be detected through `as_super` preserving `outer`.
    assert_eq!(
        castability(db, view, sub_str, outer_int_inner),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, outer_int_inner, sub_str),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, sub_int, outer_str_inner),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, outer_str_inner, sub_int),
        Castability::Never
    );

    // Matching outer arguments and wildcard/raw outer arguments.
    assert_eq!(
        castability(db, view, sub_str, outer_str_inner),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, outer_str_inner, sub_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, sub_int, outer_int_inner),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, sub_str, outer_star_inner),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, outer_star_inner, sub_str),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, sub_str, outer_raw_inner),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, outer_raw_inner, sub_str),
        Castability::Checked
    );
    assert_eq!(castability(db, view, sub_str, sub_int), Castability::Never);

    // Both outer and inner parameterized: disjointness in either position is Never.
    let sub_both = applied(db, lookup(db, "", "SubBoth"), &[]);
    let osi_str_int = applied_outer(
        db,
        param_inner_id,
        &[TypeArg::Invariant(integer)],
        outer_str,
    );
    let osi_int_int = applied_outer(
        db,
        param_inner_id,
        &[TypeArg::Invariant(integer)],
        outer_int,
    );
    let osi_str_str = applied_outer(db, param_inner_id, &[TypeArg::Invariant(string)], outer_str);
    let osi_str_star = applied_outer(db, param_inner_id, &[TypeArg::Star], outer_str);
    let osi_star_int = applied_outer(
        db,
        param_inner_id,
        &[TypeArg::Invariant(integer)],
        outer_star,
    );
    let osi_raw = applied_outer(db, param_inner_id, &[], outer_raw);

    assert_eq!(
        castability(db, view, sub_both, osi_str_int),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, osi_str_int, sub_both),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, sub_both, osi_int_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, osi_int_int, sub_both),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, sub_both, osi_str_str),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, osi_str_int, osi_int_int),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, osi_str_star, osi_str_int),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, osi_star_int, osi_str_int),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, osi_raw, osi_str_int),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, osi_str_int, osi_raw),
        Castability::Checked
    );
}

// ---------------------------------------------------------------------------
// castability: arrays and REGRESSION TEST for erasure_depth inside Array(...)
// ---------------------------------------------------------------------------

#[test]
fn array_to_array_and_multidimensional_castability() {
    let (test_db, primary) = jdk_db(&[]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let cloneable = applied(db, lookup(db, "java.lang", "Cloneable"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let char_seq = applied(db, lookup(db, "java.lang", "CharSequence"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let list_id = lookup(db, "java.util", "List");

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);

    let obj_arr = array(db, object);
    let str_arr = array(db, string);
    let cs_arr = array(db, char_seq);
    let int_obj_arr = array(db, integer);
    let int_prim_arr = array(db, int_ty);
    let long_prim_arr = array(db, long_ty);

    let obj_arr2 = array(db, obj_arr);
    let str_arr2 = array(db, str_arr);
    let int_obj_arr2 = array(db, int_obj_arr);
    let int_prim_arr2 = array(db, int_prim_arr);
    let clone_arr = array(db, cloneable);
    let ser_arr = array(db, serializable);

    let list_str_arr = array(db, applied(db, list_id, &[TypeArg::Invariant(string)]));
    let list_int_arr = array(db, applied(db, list_id, &[TypeArg::Invariant(integer)]));
    let list_star_arr = array(db, applied(db, list_id, &[TypeArg::Star]));

    // Reference array covariance & disjointness.
    assert_eq!(
        castability(db, view, str_arr, obj_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, obj_arr, str_arr),
        Castability::Checked
    );
    assert_eq!(castability(db, view, str_arr, cs_arr), Castability::Checked);
    assert_eq!(castability(db, view, cs_arr, str_arr), Castability::Checked);
    assert_eq!(
        castability(db, view, str_arr, int_obj_arr),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_obj_arr, str_arr),
        Castability::Never
    );

    // Primitive arrays.
    assert_eq!(
        castability(db, view, int_prim_arr, int_prim_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, int_prim_arr, long_prim_arr),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_prim_arr, obj_arr),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, obj_arr, int_prim_arr),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_prim_arr, int_obj_arr),
        Castability::Never
    );
    for sup in [object, cloneable, serializable] {
        assert_eq!(
            castability(db, view, int_prim_arr, sup),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, int_prim_arr),
            Castability::Checked
        );
    }
    assert_eq!(
        castability(db, view, int_prim_arr, string),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_prim_arr, number),
        Castability::Never
    );

    // Multi-dimensional arrays.
    assert_eq!(
        castability(db, view, int_prim_arr2, obj_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, obj_arr, int_prim_arr2),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, int_prim_arr2, clone_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, int_prim_arr2, ser_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, int_prim_arr2, str_arr),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, str_arr2, obj_arr2),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, str_arr2, obj_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, str_arr2, int_obj_arr2),
        Castability::Never
    );

    // Generic arrays.
    assert_eq!(
        castability(db, view, list_str_arr, obj_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, obj_arr, list_str_arr),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, list_str_arr, list_int_arr),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, list_star_arr, obj_arr),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, obj_arr, list_star_arr),
        Castability::Checked
    );
}
