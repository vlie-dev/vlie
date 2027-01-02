// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn erasure_depth_erases_type_param_and_captured_inside_array() {
    let (test_db, primary) = jdk_db(&[
        "interface Box<X> {}",
        "class ArrayBound<T extends Number, U extends T[]> {}",
        "class MultiArrayBound<T extends Number & java.io.Serializable, U extends T[]> {}",
        "class NestedArrayBound<T extends Number, U extends T[][]> {}",
        "class ChainArrayBound<T extends Number, S extends T, U extends S[]> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let box_id = lookup(db, "", "Box");
    let boxed = |arg| applied(db, box_id, &[arg]);

    let int_arr = array(db, integer);
    let num_arr = array(db, number);
    let str_arr = array(db, string);
    let int_arr2 = array(db, int_arr);
    let str_arr2 = array(db, str_arr);

    // Single-bounded T extends Number, U extends T[]:
    // Relaxing U erases T[] to Number[]; Integer[] <: Number[] must NOT be Never.
    let u_single = tparam(db, lookup(db, "", "ArrayBound"), 1);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(int_arr)),
            boxed(TypeArg::Invariant(u_single))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(num_arr)),
            boxed(TypeArg::Invariant(u_single))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(str_arr)),
            boxed(TypeArg::Invariant(u_single))
        ),
        Castability::Never
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(u_single)),
            boxed(TypeArg::Invariant(int_arr))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(u_single)),
            boxed(TypeArg::Invariant(str_arr))
        ),
        Castability::Never
    );

    // Multi-bounded T extends Number & Serializable, U extends T[].
    let u_multi = tparam(db, lookup(db, "", "MultiArrayBound"), 1);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(int_arr)),
            boxed(TypeArg::Invariant(u_multi))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(str_arr)),
            boxed(TypeArg::Invariant(u_multi))
        ),
        Castability::Never
    );

    // Nested array U extends T[][].
    let u_nested = tparam(db, lookup(db, "", "NestedArrayBound"), 1);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(int_arr2)),
            boxed(TypeArg::Invariant(u_nested))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(str_arr2)),
            boxed(TypeArg::Invariant(u_nested))
        ),
        Castability::Never
    );

    // Chained type parameter S extends T, U extends S[].
    let u_chain = tparam(db, lookup(db, "", "ChainArrayBound"), 2);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(int_arr)),
            boxed(TypeArg::Invariant(u_chain))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(str_arr)),
            boxed(TypeArg::Invariant(u_chain))
        ),
        Castability::Never
    );

    // Captured variable inside Array(CAP): erasing Array(CAP_NUM) produces Number[].
    let cap_num = captured(db, box_id, 0, number, None, 10);
    let cap_arr = captured(db, box_id, 0, array(db, cap_num), None, 11);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(int_arr)),
            boxed(TypeArg::Covariant(cap_arr))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(str_arr)),
            boxed(TypeArg::Covariant(cap_arr))
        ),
        Castability::Never
    );
}

// ---------------------------------------------------------------------------
// castability: type variables, captures, mutual captures, non-judgeable
// ---------------------------------------------------------------------------

#[test]
fn type_variable_bounds_intersections_and_variable_to_variable() {
    let (test_db, primary) = jdk_db(&[
        "interface Box<X> {} interface Marker {}",
        "class Vars<T, U extends Number, V extends U, S extends String, \
         M extends Number & java.io.Serializable, B extends Number & Box<Integer>, \
         Bad extends MissingBound> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let marker = applied(db, lookup(db, "", "Marker"), &[]);
    let box_id = lookup(db, "", "Box");
    let box_str = applied(db, box_id, &[TypeArg::Invariant(string)]);
    let vars_id = lookup(db, "", "Vars");

    let t = tparam(db, vars_id, 0);
    let u = tparam(db, vars_id, 1);
    let v = tparam(db, vars_id, 2);
    let s = tparam(db, vars_id, 3);
    let m = tparam(db, vars_id, 4);
    let b = tparam(db, vars_id, 5);
    let bad = tparam(db, vars_id, 6);

    // Unbounded T.
    assert_eq!(castability(db, view, t, string), Castability::Checked);
    assert_eq!(castability(db, view, string, t), Castability::Unchecked);
    assert_eq!(castability(db, view, t, object), Castability::Checked);
    assert_eq!(castability(db, view, object, t), Castability::Unchecked);
    assert_eq!(
        castability(db, view, array(db, string), t),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, object, array(db, t)),
        Castability::Unchecked
    );

    // Bounded U extends Number.
    assert_eq!(castability(db, view, u, number), Castability::Checked);
    assert_eq!(castability(db, view, u, integer), Castability::Checked);
    assert_eq!(castability(db, view, u, string), Castability::Never);
    assert_eq!(castability(db, view, u, marker), Castability::Checked);
    assert_eq!(castability(db, view, number, u), Castability::Unchecked);
    assert_eq!(castability(db, view, integer, u), Castability::Unchecked);
    assert_eq!(castability(db, view, string, u), Castability::Never);

    // Final-bounded S extends String.
    assert_eq!(castability(db, view, s, marker), Castability::Never);
    assert_eq!(castability(db, view, marker, s), Castability::Never);
    assert_eq!(castability(db, view, s, serializable), Castability::Checked);

    // Multi-bounded intersections.
    assert_eq!(castability(db, view, m, object), Castability::Checked);
    assert_eq!(castability(db, view, m, integer), Castability::Checked);
    assert_eq!(castability(db, view, m, string), Castability::Never);
    assert_eq!(castability(db, view, object, m), Castability::Unchecked);
    assert_eq!(castability(db, view, string, m), Castability::Never);
    assert_eq!(castability(db, view, b, box_str), Castability::Never);
    assert_eq!(castability(db, view, box_str, b), Castability::Never);

    // Variable-to-variable casts.
    assert_eq!(castability(db, view, t, t), Castability::Checked);
    assert_eq!(castability(db, view, v, u), Castability::Checked);
    assert_eq!(castability(db, view, u, v), Castability::Unchecked);
    assert_eq!(castability(db, view, u, s), Castability::Never);
    assert_eq!(castability(db, view, s, u), Castability::Never);
    assert_eq!(castability(db, view, t, u), Castability::Unchecked);
    assert_eq!(castability(db, view, u, t), Castability::Unchecked);

    // Chained variable inside Box<V> relaxes V -> U -> Number.
    let box_v = applied(db, box_id, &[TypeArg::Invariant(v)]);
    let box_int = applied(db, box_id, &[TypeArg::Invariant(integer)]);
    assert_eq!(
        castability(db, view, box_int, box_v),
        Castability::Unchecked
    );
    assert_eq!(castability(db, view, box_str, box_v), Castability::Never);

    // Unresolved bound returns Unknown.
    assert_eq!(castability(db, view, bad, object), Castability::Unknown);
    assert_eq!(castability(db, view, object, bad), Castability::Unknown);
}

#[test]
fn captured_types_wildcard_rewriting_and_mutual_captures() {
    let (test_db, primary) = jdk_db(&["interface Box<X> {}"]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let box_id = lookup(db, "", "Box");
    let boxed = |arg| applied(db, box_id, &[arg]);

    let cap_ext_num = captured(db, box_id, 0, number, None, 1);
    let cap_ext_obj = captured(db, box_id, 0, object, None, 2);
    let cap_sup_int = captured(db, box_id, 0, object, Some(integer), 3);
    let cap_sup_num = captured(db, box_id, 0, object, Some(number), 4);

    // Top-level captured variable casts.
    assert_eq!(
        castability(db, view, cap_ext_num, integer),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, cap_ext_num, string),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, integer, cap_ext_num),
        Castability::Unchecked
    );
    assert_eq!(
        castability(db, view, string, cap_ext_num),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, cap_ext_num, cap_ext_num),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, cap_ext_num, cap_ext_obj),
        Castability::Unchecked
    );

    // Captures in type-argument position are rewritten via `as_wildcard`.
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_ext_num)),
            boxed(TypeArg::Invariant(string))
        ),
        Castability::Never
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_ext_num)),
            boxed(TypeArg::Invariant(integer))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_sup_int)),
            boxed(TypeArg::Invariant(number))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_sup_num)),
            boxed(TypeArg::Invariant(integer))
        ),
        Castability::Never
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_ext_obj)),
            boxed(TypeArg::Invariant(string))
        ),
        Castability::Unchecked
    );

    // Nested capture-of-capture lower-bound chains.
    let cap_lower_chain = captured(db, box_id, 0, object, Some(cap_sup_int), 5);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_lower_chain)),
            boxed(TypeArg::Invariant(number))
        ),
        Castability::Unchecked
    );
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_lower_chain)),
            boxed(TypeArg::Invariant(string))
        ),
        Castability::Never
    );

    // Lower bound pointing to a capture with no lower bound widens to `?`.
    let cap_lower_to_upper = captured(db, box_id, 0, object, Some(cap_ext_num), 6);
    assert_eq!(
        castability(
            db,
            view,
            boxed(TypeArg::Invariant(cap_lower_to_upper)),
            boxed(TypeArg::Invariant(string))
        ),
        Castability::Unchecked
    );

    // Mutually bounded captures terminate cleanly under `as_wildcard_within` / `rewrite_captures`.
    let (mdb, mfile) = mutual_db();
    let mutual = MutualCaptures::at(mdb.db(), mfile, CaptureSite::Expression(1));
    let shape_star = mutual.applied("Shape", [TypeArg::Star, TypeArg::Star]);
    let show_caps = mutual.applied(
        "Show",
        [TypeArg::Invariant(mutual.s), TypeArg::Invariant(mutual.p)],
    );
    let show_stars = mutual.applied("Show", [TypeArg::Star, TypeArg::Star]);
    let box_cap_s = mutual.applied("Box", [TypeArg::Invariant(mutual.s)]);
    let box_ext_shape = mutual.applied("Box", [TypeArg::Covariant(shape_star)]);

    assert_eq!(
        castability(mdb.db(), mutual.view, mutual.s, shape_star),
        Castability::Checked
    );
    assert_eq!(
        castability(mdb.db(), mutual.view, show_caps, show_stars),
        Castability::Checked
    );
    assert_eq!(
        castability(mdb.db(), mutual.view, box_cap_s, box_ext_shape),
        Castability::Checked
    );
}

#[test]
fn non_judgeable_types_and_depth_caps_return_unknown() {
    let (test_db, primary) = jdk_db(&[
        "class Outer<T> { class Inner {} }",
        "class SelfRec<T extends SelfRec<T>> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let outer_id = lookup(db, "", "Outer");
    let inner_id = nested(db, view, outer_id, "Inner");

    let err = Type::new_error(db);
    let err_cls = error_class(db, "", "UnknownClass");
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([object, string])),
        Nullability::NotNull,
    );
    let func = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([string]),
            ret: object,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let ivar = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(7),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: string,
            upper: object,
        },
        Nullability::NotNull,
    );
    let int_lit = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(42),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let list_err = applied(db, list_id, &[TypeArg::Invariant(err)]);
    let err_outer_inner = applied_outer(db, inner_id, &[], err_cls);
    let err_arr = array(db, err);
    let err_cap = captured(db, outer_id, 0, err, None, 1);

    for non_judgeable in [
        err,
        err_cls,
        inter,
        func,
        ivar,
        flex,
        int_lit,
        list_err,
        err_outer_inner,
        err_arr,
        err_cap,
    ] {
        assert_eq!(
            castability(db, view, non_judgeable, object),
            Castability::Unknown
        );
        assert_eq!(
            castability(db, view, object, non_judgeable),
            Castability::Unknown
        );
    }

    // Deeply nested arrays exceeding MAX_DEPTH return Unknown when distinct, Checked when same.
    let mut deep_str = string;
    let mut deep_obj = object;
    for _ in 0..12 {
        deep_str = array(db, deep_str);
        deep_obj = array(db, deep_obj);
    }
    assert_eq!(
        castability(db, view, deep_str, deep_obj),
        Castability::Unknown
    );
    assert_eq!(
        castability(db, view, deep_str, deep_str),
        Castability::Checked
    );

    // F-bounded type parameter terminates cleanly.
    let rec_tp = tparam(db, lookup(db, "", "SelfRec"), 0);
    assert_eq!(castability(db, view, rec_tp, string), Castability::Never);
    assert_eq!(castability(db, view, rec_tp, object), Castability::Checked);
}
