// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ---------------------------------------------------------------------------
// as_sub
// ---------------------------------------------------------------------------

#[test]
fn as_sub_solves_forward_nested_unused_rigid_conflicting_raw_and_inner_enclosing() {
    let (test_db, primary) = jdk_db(&[
        "class TaggedList<T, Tag> extends java.util.ArrayList<T> {}",
        "interface Pair<A, B> {} class SamePair<T> implements Pair<T, T> {}",
        "interface Box<T> {} class BoxList<T> implements Box<java.util.List<T>> {}",
        "class ArrBox<T> implements Box<T[]> {}",
        "class CovBox<T> implements Box<java.util.List<? extends T>> {}",
        "class ContraBox<T> implements Box<java.util.List<? super T>> {}",
        "class RawList implements java.util.List {}",
        "class Outer<T> { class Inner extends Box<T> {} class InnerExtra<U> extends Box<T> {} static class StaticInner<U> extends Box<U> {} }",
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
    let arr_box_id = lookup(db, "", "ArrBox");
    let cov_box_id = lookup(db, "", "CovBox");
    let contra_box_id = lookup(db, "", "ContraBox");
    let raw_list_id = lookup(db, "", "RawList");
    let outer_id = lookup(db, "", "Outer");
    let inner_id = nested(db, view, outer_id, "Inner");
    let inner_extra_id = nested(db, view, outer_id, "InnerExtra");
    let static_inner_id = nested(db, view, outer_id, "StaticInner");

    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_raw = applied(db, list_id, &[]);

    assert_eq!(
        as_sub(
            db,
            view,
            Type::new_primitive(db, PrimitiveType::Int),
            array_list_id
        ),
        None
    );
    assert_eq!(as_sub(db, view, array(db, string), array_list_id), None);
    assert_eq!(as_sub(db, view, list_str, list_id), Some(list_str));
    assert_eq!(
        as_sub(db, view, list_str, lookup(db, "java.lang", "String")),
        None
    );

    // Simple forwarding: List<String> -> ArrayList<String>.
    assert_eq!(
        as_sub(db, view, list_str, array_list_id),
        Some(applied(db, array_list_id, &[TypeArg::Invariant(string)]))
    );

    // Unused type param becomes `?`.
    assert_eq!(
        as_sub(db, view, list_str, tagged_id),
        Some(applied(
            db,
            tagged_id,
            &[TypeArg::Invariant(string), TypeArg::Star]
        ))
    );

    // Unused type param already mentioned in `from` stays rigid instead of becoming `?`.
    let tag_param = tparam(db, tagged_id, 1);
    let list_of_tag = applied(db, list_id, &[TypeArg::Invariant(tag_param)]);
    assert_eq!(
        as_sub(db, view, list_of_tag, tagged_id),
        Some(applied(
            db,
            tagged_id,
            &[TypeArg::Invariant(tag_param), TypeArg::Invariant(tag_param)],
        ))
    );

    // Repeated parameter: matching succeeds, conflicting returns None.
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
    assert_eq!(
        as_sub(db, view, pair_ss, same_pair_id),
        Some(applied(db, same_pair_id, &[TypeArg::Invariant(string)]))
    );
    assert_eq!(as_sub(db, view, pair_si, same_pair_id), None);

    // Nested generic and wildcard arguments solved via `adapt`.
    let box_list_str = applied(db, box_id, &[TypeArg::Invariant(list_str)]);
    assert_eq!(
        as_sub(db, view, box_list_str, box_list_id),
        Some(applied(db, box_list_id, &[TypeArg::Invariant(string)]))
    );
    let box_arr_str = applied(db, box_id, &[TypeArg::Invariant(array(db, string))]);
    assert_eq!(
        as_sub(db, view, box_arr_str, arr_box_id),
        Some(applied(db, arr_box_id, &[TypeArg::Invariant(string)]))
    );
    let list_ext_str = applied(db, list_id, &[TypeArg::Covariant(string)]);
    let list_sup_str = applied(db, list_id, &[TypeArg::Contravariant(string)]);
    assert_eq!(
        as_sub(
            db,
            view,
            applied(db, box_id, &[TypeArg::Invariant(list_ext_str)]),
            cov_box_id
        ),
        Some(applied(db, cov_box_id, &[TypeArg::Star]))
    );
    assert_eq!(
        as_sub(
            db,
            view,
            applied(db, box_id, &[TypeArg::Invariant(list_sup_str)]),
            contra_box_id
        ),
        Some(applied(db, contra_box_id, &[TypeArg::Star]))
    );

    // Raw supertype clause or raw `from` returns None.
    assert_eq!(as_sub(db, view, list_str, raw_list_id), None);
    assert_eq!(as_sub(db, view, list_raw, array_list_id), None);

    // Non-static inner class solves enclosing class's type parameter into `outer`.
    let box_str = applied(db, box_id, &[TypeArg::Invariant(string)]);
    let outer_str = applied(db, outer_id, &[TypeArg::Invariant(string)]);
    assert_eq!(
        as_sub(db, view, box_str, inner_id),
        Some(applied_outer(db, inner_id, &[], outer_str))
    );
    assert_eq!(
        as_sub(db, view, box_str, inner_extra_id),
        Some(applied_outer(
            db,
            inner_extra_id,
            &[TypeArg::Star],
            outer_str
        ))
    );

    // Static nested class has no enclosing instance (`outer: None`).
    assert_eq!(
        as_sub(db, view, box_str, static_inner_id),
        Some(applied(db, static_inner_id, &[TypeArg::Invariant(string)]))
    );
}

// ---------------------------------------------------------------------------
// is_unconditional_pattern_match
// ---------------------------------------------------------------------------

#[test]
fn unconditional_pattern_match_covers_primitives_boxing_erasure_arrays_and_non_judgeable() {
    let (test_db, primary) = jdk_db(&["class Box<T> {}"]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let cloneable = applied(db, lookup(db, "java.lang", "Cloneable"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let integer_null = applied_null(
        db,
        lookup(db, "java.lang", "Integer"),
        &[],
        Nullability::Nullable,
    );
    let long_box = applied(db, lookup(db, "java.lang", "Long"), &[]);
    let bool_box = applied(db, lookup(db, "java.lang", "Boolean"), &[]);
    let char_box = applied(db, lookup(db, "java.lang", "Character"), &[]);
    let comparable_id = lookup(db, "java.lang", "Comparable");
    let list_id = lookup(db, "java.util", "List");
    let array_list_id = lookup(db, "java.util", "ArrayList");
    let box_id = lookup(db, "", "Box");

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);
    let double_ty = Type::new_primitive(db, PrimitiveType::Double);
    let float_ty = Type::new_primitive(db, PrimitiveType::Float);
    let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
    let char_ty = Type::new_primitive(db, PrimitiveType::Char);

    // Primitive -> primitive delegates to exactness.
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, int_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, long_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, double_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, float_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, long_ty, double_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, bool_ty, bool_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, bool_ty, int_ty),
        Some(false)
    );

    // Primitive -> reference: boxed(p) <: pattern.
    let comp_int = applied(db, comparable_id, &[TypeArg::Invariant(integer)]);
    let comp_str = applied(db, comparable_id, &[TypeArg::Invariant(string)]);
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, integer),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, integer_null),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, number),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, object),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, serializable),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, comp_int),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, comp_str),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, long_box),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, string),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, array(db, int_ty)),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, bool_ty, bool_box),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, bool_ty, number),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, char_ty, char_box),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, char_ty, number),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, Type::java_null_type(db)),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, Type::new_error(db)),
        None
    );

    // Reference / array / type param / captured / null -> primitive is always Some(false).
    let tp = tparam(db, box_id, 0);
    let cap = captured(db, box_id, 0, integer, None, 1);
    for matched_ref in [
        integer,
        object,
        array(db, int_ty),
        tp,
        cap,
        Type::java_null_type(db),
    ] {
        assert_eq!(
            is_unconditional_pattern_match(db, view, matched_ref, int_ty),
            Some(false)
        );
    }

    // Reference -> reference uses erasure subtyping (JLS 14.30.3).
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_int = applied(db, list_id, &[TypeArg::Invariant(integer)]);
    let list_raw = applied(db, list_id, &[]);
    let al_str = applied(db, array_list_id, &[TypeArg::Invariant(string)]);

    assert_eq!(
        is_unconditional_pattern_match(db, view, string, string),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, integer, number),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, number, integer),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, list_str, list_int),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, al_str, list_int),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, list_str, list_raw),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, list_raw, list_str),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, list_str, al_str),
        Some(false)
    );

    // Array -> array supertype (Object, Cloneable, Serializable) is Some(true).
    for arr in [array(db, string), array(db, int_ty)] {
        for sup in [object, cloneable, serializable] {
            assert_eq!(
                is_unconditional_pattern_match(db, view, arr, sup),
                Some(true)
            );
        }
        assert_eq!(is_unconditional_pattern_match(db, view, arr, string), None);
    }
    assert_eq!(
        is_unconditional_pattern_match(db, view, array(db, string), array(db, object)),
        None
    );

    // Non-judgeable / unhandled combinations return None.
    assert_eq!(is_unconditional_pattern_match(db, view, tp, object), None);
    assert_eq!(is_unconditional_pattern_match(db, view, cap, object), None);
    assert_eq!(
        is_unconditional_pattern_match(db, view, Type::java_null_type(db), object),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, Type::new_unit(db), object),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, Type::new_error(db), object),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, object, Type::new_error(db)),
        None
    );

    // Missing wrapper class in workspace causes primitive -> reference to return None.
    let (mut bare_db, bare_file) = TestDb::single_java("class Plain {}");
    bare_db.seal_workspace();
    let bdb = bare_db.db();
    let bview = ClassViewKey::of_file(bdb, bare_file.file_id(bdb));
    let plain = applied(bdb, lookup(bdb, "", "Plain"), &[]);
    assert_eq!(
        is_unconditional_pattern_match(
            bdb,
            bview,
            Type::new_primitive(bdb, PrimitiveType::Int),
            plain
        ),
        None
    );
}

// ---------------------------------------------------------------------------
// pattern_subtype_applicable (JLS 14.11.1.1 / 18.5.5)
// ---------------------------------------------------------------------------

#[test]
fn pattern_subtype_applicable_covers_concrete_wildcards_repeated_params_and_incomplete() {
    let (test_db, primary) = jdk_db(&[
        "interface Box<T> {}",
        "final class StrBox implements Box<String> {}",
        "final class IntBox implements Box<Integer> {}",
        "final class NumBox implements Box<Number> {}",
        "final class RawBox implements Box {}",
        "final class NumSub<T extends Number> implements Box<T> {}",
        "interface Pair<A, B> {}",
        "final class SamePair<T> implements Pair<T, T> {}",
        "final class CovListPair<T> implements Pair<? extends java.util.List<T>, ? extends java.util.List<T>> {}",
        "final class CovArrPair<T> implements Pair<? extends T[], ? extends T[]> {}",
        "final class ContraListPair<T> implements Pair<? super java.util.List<T>, ? super java.util.List<T>> {}",
        "sealed interface Result<T> permits Ok, StrOnly {}",
        "final class Ok<T> implements Result<T> {}",
        "final class StrOnly implements Result<String> {}",
        "class Broken extends MissingBase {}",
        "class OpenUnrelated<T> {} final class FinalUnrelated<T> {}",
        "class BaseClass<T> {} class UnrelatedClass<T> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let box_id = lookup(db, "", "Box");
    let pair_id = lookup(db, "", "Pair");
    let result_id = lookup(db, "", "Result");
    let base_class_id = lookup(db, "", "BaseClass");

    let str_box_id = lookup(db, "", "StrBox");
    let int_box_id = lookup(db, "", "IntBox");
    let num_box_id = lookup(db, "", "NumBox");
    let raw_box_id = lookup(db, "", "RawBox");
    let num_sub_id = lookup(db, "", "NumSub");
    let same_pair_id = lookup(db, "", "SamePair");
    let cov_list_pair_id = lookup(db, "", "CovListPair");
    let cov_arr_pair_id = lookup(db, "", "CovArrPair");
    let contra_list_pair_id = lookup(db, "", "ContraListPair");
    let ok_id = lookup(db, "", "Ok");
    let str_only_id = lookup(db, "", "StrOnly");
    let broken_id = lookup(db, "", "Broken");
    let open_unrelated_id = lookup(db, "", "OpenUnrelated");
    let final_unrelated_id = lookup(db, "", "FinalUnrelated");
    let unrelated_class_id = lookup(db, "", "UnrelatedClass");

    let box_str = applied(db, box_id, &[TypeArg::Invariant(string)]);
    let box_int = applied(db, box_id, &[TypeArg::Invariant(integer)]);
    let box_ext_num = applied(db, box_id, &[TypeArg::Covariant(number)]);
    let box_star = applied(db, box_id, &[TypeArg::Star]);
    let box_raw = applied(db, box_id, &[]);

    // Incomplete or non-Applied selectors return None.
    assert_eq!(
        pattern_subtype_applicable(db, view, Type::new_error(db), str_box_id),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            applied(db, box_id, &[TypeArg::Invariant(Type::new_error(db))]),
            str_box_id,
        ),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, broken_id),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            Type::new_primitive(db, PrimitiveType::Int),
            str_box_id
        ),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, array(db, string), str_box_id),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, Type::java_null_type(db), str_box_id),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, tparam(db, box_id, 0), str_box_id),
        None
    );

    // Raw / non-generic selector returns Some(true).
    assert_eq!(
        pattern_subtype_applicable(db, view, box_raw, str_box_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            applied(db, lookup(db, "java.lang", "Object"), &[]),
            str_box_id
        ),
        Some(true)
    );

    // 0-parameter concrete subtypes.
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, str_box_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, int_box_id),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_ext_num, num_box_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_ext_num, int_box_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_ext_num, str_box_id),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_star, str_box_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, raw_box_id),
        Some(true)
    );

    // Bounded generic subtype NumSub<T extends Number>.
    assert_eq!(
        pattern_subtype_applicable(db, view, box_int, num_sub_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, num_sub_id),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_ext_num, num_sub_id),
        Some(true)
    );

    // Repeated type parameter Pair<A, B> vs SamePair<T> implements Pair<T, T>.
    let pair = |a, b| applied(db, pair_id, &[a, b]);
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Invariant(string), TypeArg::Invariant(string)),
            same_pair_id
        ),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Invariant(string), TypeArg::Invariant(integer)),
            same_pair_id
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Covariant(number), TypeArg::Invariant(integer)),
            same_pair_id
        ),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Covariant(number), TypeArg::Invariant(string)),
            same_pair_id
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Covariant(number), TypeArg::Contravariant(integer)),
            same_pair_id
        ),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Covariant(integer), TypeArg::Contravariant(number)),
            same_pair_id
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Star, TypeArg::Invariant(string)),
            same_pair_id
        ),
        Some(true)
    );

    // Captured selector arguments rewritten via `as_wildcard` during repeated-param checks.
    let cap_num = captured(db, box_id, 0, number, None, 20);
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Invariant(cap_num), TypeArg::Invariant(string)),
            same_pair_id
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Invariant(cap_num), TypeArg::Invariant(integer)),
            same_pair_id
        ),
        Some(true)
    );

    // Nested generic repeated parameter through `Covariant` + `Applied` in `adapt`.
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_int = applied(db, list_id, &[TypeArg::Invariant(integer)]);
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Covariant(list_str), TypeArg::Covariant(list_int)),
            cov_list_pair_id
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(TypeArg::Covariant(list_str), TypeArg::Covariant(list_str)),
            cov_list_pair_id
        ),
        Some(true)
    );

    // Array repeated parameter through `Covariant` + `Array` in `adapt`.
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(
                TypeArg::Covariant(array(db, string)),
                TypeArg::Covariant(array(db, integer))
            ),
            cov_arr_pair_id,
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(
                TypeArg::Covariant(array(db, string)),
                TypeArg::Covariant(array(db, string))
            ),
            cov_arr_pair_id,
        ),
        Some(true)
    );

    // Contravariant repeated parameter through `Contravariant` + `Applied` in `adapt`.
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(
                TypeArg::Contravariant(list_str),
                TypeArg::Contravariant(list_int)
            ),
            contra_list_pair_id,
        ),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            pair(
                TypeArg::Contravariant(list_str),
                TypeArg::Contravariant(list_str)
            ),
            contra_list_pair_id,
        ),
        Some(true)
    );

    // Sealed generic hierarchy dominance/applicability.
    let res_int = applied(db, result_id, &[TypeArg::Invariant(integer)]);
    let res_str = applied(db, result_id, &[TypeArg::Invariant(string)]);
    assert_eq!(
        pattern_subtype_applicable(db, view, res_int, ok_id),
        Some(true)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, res_int, str_only_id),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, res_str, str_only_id),
        Some(true)
    );

    // Unrelated subtypes.
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, final_unrelated_id),
        Some(false)
    );
    assert_eq!(
        pattern_subtype_applicable(db, view, box_str, open_unrelated_id),
        None
    );
    assert_eq!(
        pattern_subtype_applicable(
            db,
            view,
            applied(db, base_class_id, &[TypeArg::Invariant(string)]),
            unrelated_class_id,
        ),
        Some(false)
    );
}
