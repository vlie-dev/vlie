// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ---------------------------------------------------------------------------
// tests_unconditional_pattern
// ---------------------------------------------------------------------------

#[test]
fn tests_unconditional_pattern_rejects_plain_negated_record_and_non_type_check() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        record Pair(String a, Integer b) {}
        class Sample {
            boolean check(String x, Pair p) {
                boolean plain = x instanceof String;
                boolean negated = !(x instanceof String s);
                boolean rec = p instanceof Pair(String a, Integer b);
                return plain && negated && rec;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let mut body = body_with_type_check(db, sf);
    let checks = collect_type_checks(&body);
    assert_eq!(checks.len(), 3);

    let plain = checks
        .iter()
        .find(|c| c.binding.is_none() && !c.has_pattern)
        .expect("plain instanceof");
    let with_binding = checks
        .iter()
        .find(|c| c.binding.is_some() && !c.has_pattern)
        .expect("binding instanceof");
    let record_pat = checks
        .iter()
        .find(|c| c.has_pattern)
        .expect("record pattern instanceof");

    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let pair = applied(db, lookup(db, "", "Pair"), &[]);
    let binding_id = with_binding.binding.expect("has binding");
    let binding_expr = with_binding.expr_id;

    let types = build_inference(
        &[
            (plain.operand, string),
            (with_binding.operand, string),
            (record_pat.operand, pair),
        ],
        &[],
        &[(binding_id, string)],
    );

    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &types,
        plain.expr_id
    ));
    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &types,
        record_pat.expr_id
    ));

    let unary_not = body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::UnaryOp { .. }).then_some(id))
        .expect("unary not");
    assert!(!tests_unconditional_pattern(
        db, view, &body, &types, unary_not
    ));

    // Inner `x instanceof String s` (negated: false) is unconditional.
    assert!(!with_binding.negated);
    assert!(tests_unconditional_pattern(
        db,
        view,
        &body,
        &types,
        binding_expr
    ));

    // Flipping `negated` to `true` on the TypeCheck itself makes it return false.
    if let Expr::TypeCheck { negated, .. } = &mut body.exprs[binding_expr] {
        *negated = true;
    }
    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &types,
        binding_expr
    ));

    // Kotlin `x !is String` lowers with `negated: true, binding: None` -> false.
    let (mut kt_db, kt_sf) = TestDb::single_kotlin("fun f(x: Any): Boolean = x !is String");
    kt_db.seal_workspace();
    let kdb = kt_db.db();
    let kview = ClassViewKey::of_file(kdb, kt_sf.file_id(kdb));
    let kbody = body_with_type_check(kdb, kt_sf);
    let ktc = &collect_type_checks(&kbody)[0];
    assert!(ktc.negated);
    assert!(!tests_unconditional_pattern(
        kdb,
        kview,
        &kbody,
        &InferenceResult::empty(),
        ktc.expr_id
    ));
}

#[test]
fn tests_unconditional_pattern_rejects_missing_types_and_non_reference_types() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        class Box<T> {}
        class Sample {
            boolean check(Object x) {
                return x instanceof Object o;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);
    let tc = &collect_type_checks(&body)[0];
    let binding = tc.binding.expect("pattern binding");

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);
    let box_id = lookup(db, "", "Box");
    let tp = tparam(db, box_id, 0);

    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &InferenceResult::empty(),
        tc.expr_id
    ));
    let only_operand = build_inference(&[(tc.operand, object)], &[], &[]);
    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &only_operand,
        tc.expr_id
    ));
    let only_binding = build_inference(&[], &[], &[(binding, object)]);
    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &only_binding,
        tc.expr_id
    ));

    let eval = |op: Type<'_>, pat: Type<'_>| -> bool {
        let types = build_inference(&[(tc.operand, op)], &[], &[(binding, pat)]);
        tests_unconditional_pattern(db, view, &body, &types, tc.expr_id)
    };

    // Primitive on either or both sides -> false.
    assert!(!eval(int_ty, int_ty));
    assert!(!eval(int_ty, long_ty));
    assert!(!eval(int_ty, integer));
    assert!(!eval(int_ty, object));
    assert!(!eval(integer, int_ty));
    assert!(!eval(object, int_ty));

    // Other non-(Applied | Array) kinds -> false.
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([object, integer])),
        Nullability::NotNull,
    );
    let func = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: object,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let ivar = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(3),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let err_cap = captured(db, box_id, 0, Type::new_error(db), None, 1);

    for non_ref in [
        Type::java_null_type(db),
        Type::new_unit(db),
        Type::new_error(db),
        tp,
        inter,
        func,
        ivar,
        err_cap,
    ] {
        assert!(!eval(non_ref, object));
        assert!(!eval(object, non_ref));
    }
}

#[test]
fn tests_unconditional_pattern_accepts_subtype_references_arrays_generics_and_captures() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        class Super {}
        class Sub extends Super {}
        class Box<T> {}
        class Sample {
            boolean check(Object x) {
                return x instanceof Object o;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);
    let tc = &collect_type_checks(&body)[0];
    let binding = tc.binding.expect("pattern binding");

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let cloneable = applied(db, lookup(db, "java.lang", "Cloneable"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let char_seq = applied(db, lookup(db, "java.lang", "CharSequence"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let sup = applied(db, lookup(db, "", "Super"), &[]);
    let sub = applied(db, lookup(db, "", "Sub"), &[]);
    let box_id = lookup(db, "", "Box");
    let list_id = lookup(db, "java.util", "List");
    let coll_id = lookup(db, "java.util", "Collection");
    let array_list_id = lookup(db, "java.util", "ArrayList");

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);

    let eval = |op: Type<'_>, pat: Type<'_>| -> bool {
        let types = build_inference(&[(tc.operand, op)], &[], &[(binding, pat)]);
        tests_unconditional_pattern(db, view, &body, &types, tc.expr_id)
    };

    // Nominal class/interface subtyping.
    assert!(eval(sub, sup));
    assert!(!eval(sup, sub));
    assert!(eval(string, string));
    assert!(eval(string, object));
    assert!(eval(string, char_seq));
    assert!(eval(string, serializable));
    assert!(!eval(object, string));
    assert!(!eval(string, integer));

    // Arrays (covariant reference arrays, primitive arrays, and array supertypes).
    let str_arr = array(db, string);
    let obj_arr = array(db, object);
    let cs_arr = array(db, char_seq);
    let int_obj_arr = array(db, integer);
    let int_prim_arr = array(db, int_ty);
    let long_prim_arr = array(db, long_ty);

    assert!(eval(str_arr, obj_arr));
    assert!(!eval(obj_arr, str_arr));
    assert!(eval(str_arr, cs_arr));
    assert!(!eval(str_arr, int_obj_arr));
    assert!(eval(str_arr, object));
    assert!(eval(str_arr, cloneable));
    assert!(eval(str_arr, serializable));
    assert!(eval(int_prim_arr, object));
    assert!(eval(int_prim_arr, cloneable));
    assert!(eval(int_prim_arr, serializable));
    assert!(eval(int_prim_arr, int_prim_arr));
    assert!(!eval(int_prim_arr, long_prim_arr));

    // Generic parameterizations and raw types.
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_int = applied(db, list_id, &[TypeArg::Invariant(integer)]);
    let list_star = applied(db, list_id, &[TypeArg::Star]);
    let list_raw = applied(db, list_id, &[]);
    let coll_star = applied(db, coll_id, &[TypeArg::Star]);
    let al_str = applied(db, array_list_id, &[TypeArg::Invariant(string)]);

    assert!(eval(list_str, list_star));
    assert!(eval(list_str, coll_star));
    assert!(eval(list_str, list_raw));
    assert!(!eval(list_star, list_str));
    assert!(eval(al_str, list_str));
    assert!(!eval(al_str, list_int));

    // Captured operand: unwraps via `capture_upper_bound`.
    let cap_str = captured(db, box_id, 0, string, None, 1);
    let cap_cs = captured(db, box_id, 0, char_seq, None, 2);
    let cap_sub = captured(db, box_id, 0, sub, None, 3);
    let cap_chain = captured(db, box_id, 0, cap_sub, None, 4);
    let cap_str_arr = captured(db, box_id, 0, str_arr, None, 5);
    let cap_obj_arr = captured(db, box_id, 0, obj_arr, None, 6);

    assert!(eval(cap_str, char_seq));
    assert!(eval(cap_str, string));
    assert!(eval(cap_str, object));
    assert!(!eval(cap_cs, string));
    assert!(eval(cap_chain, sup));
    assert!(eval(cap_chain, sub));
    assert!(eval(cap_str_arr, obj_arr));
    assert!(!eval(cap_obj_arr, str_arr));
}

#[test]
fn tests_unconditional_pattern_evaluates_multiple_patterns_independently_in_one_body() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        class Super {}
        class Sub extends Super {}
        class Sample {
            boolean check(Sub a, Super b) {
                return (a instanceof Super s1) && (b instanceof Sub s2);
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);
    let checks = collect_type_checks(&body);
    assert_eq!(checks.len(), 2);

    let first = &checks[0];
    let second = &checks[1];
    let b1 = first.binding.expect("first binding");
    let b2 = second.binding.expect("second binding");

    let sup = applied(db, lookup(db, "", "Super"), &[]);
    let sub = applied(db, lookup(db, "", "Sub"), &[]);

    let types = build_inference(
        &[(first.operand, sub), (second.operand, sup)],
        &[],
        &[(b1, sup), (b2, sub)],
    );

    assert!(tests_unconditional_pattern(
        db,
        view,
        &body,
        &types,
        first.expr_id
    ));
    assert!(!tests_unconditional_pattern(
        db,
        view,
        &body,
        &types,
        second.expr_id
    ));
}
