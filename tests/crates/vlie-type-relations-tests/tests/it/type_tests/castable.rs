// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ---------------------------------------------------------------------------
// tests_castable_type
// ---------------------------------------------------------------------------

#[test]
fn tests_castable_type_returns_none_for_non_type_check_expressions() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        class Sample {
            boolean check(Object x) {
                boolean a = x == null;
                boolean b = !(x instanceof String);
                String c = (String) x;
                return a && b && c != null;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);

    let non_tc_ids: Vec<ExprId<'_>> = body
        .exprs
        .iter()
        .filter_map(|(id, expr)| (!matches!(expr, Expr::TypeCheck { .. })).then_some(id))
        .collect();
    assert!(!non_tc_ids.is_empty());

    let expr_types: Vec<_> = non_tc_ids.iter().map(|&id| (id, object)).collect();
    let type_refs: Vec<_> = non_tc_ids
        .iter()
        .map(|&id| (TypeRefSource::TypeCheck { expr: id }, string))
        .collect();
    let types = build_inference(&expr_types, &type_refs, &[]);

    for id in non_tc_ids {
        assert_eq!(tests_castable_type(db, view, &body, &types, id), None);
    }
}

#[test]
fn tests_castable_type_returns_none_when_operand_or_tested_resolution_is_missing() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        class Sample {
            boolean check(Object x) {
                return x instanceof String;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);
    let checks = collect_type_checks(&body);
    assert_eq!(checks.len(), 1);
    let tc = &checks[0];

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);

    let empty = InferenceResult::empty();
    assert_eq!(
        tests_castable_type(db, view, &body, &empty, tc.expr_id),
        None
    );

    let only_operand = build_inference(&[(tc.operand, object)], &[], &[]);
    assert_eq!(
        tests_castable_type(db, view, &body, &only_operand, tc.expr_id),
        None
    );

    let only_tested = build_inference(
        &[],
        &[(TypeRefSource::TypeCheck { expr: tc.expr_id }, string)],
        &[],
    );
    assert_eq!(
        tests_castable_type(db, view, &body, &only_tested, tc.expr_id),
        None
    );

    let wrong_source = build_inference(
        &[(tc.operand, object)],
        &[(TypeRefSource::SuperQualifier { expr: tc.expr_id }, string)],
        &[],
    );
    assert_eq!(
        tests_castable_type(db, view, &body, &wrong_source, tc.expr_id),
        None
    );
}

#[test]
fn tests_castable_type_distinguishes_never_checked_unchecked_and_unknown() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        interface Marker {}
        class Open {}
        final class Closed {}
        class Super {}
        class Sub extends Super {}
        class Box<T> {}
        class Sample {
            boolean check(Object x) {
                return x instanceof String;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);
    let tc = &collect_type_checks(&body)[0];

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let marker = applied(db, lookup(db, "", "Marker"), &[]);
    let open = applied(db, lookup(db, "", "Open"), &[]);
    let closed = applied(db, lookup(db, "", "Closed"), &[]);
    let sup = applied(db, lookup(db, "", "Super"), &[]);
    let sub = applied(db, lookup(db, "", "Sub"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let coll_id = lookup(db, "java.util", "Collection");
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_int = applied(db, list_id, &[TypeArg::Invariant(integer)]);
    let list_star = applied(db, list_id, &[TypeArg::Star]);
    let list_raw = applied(db, list_id, &[]);
    let coll_star = applied(db, coll_id, &[TypeArg::Star]);
    let box_tp = tparam(db, lookup(db, "", "Box"), 0);

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);
    let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
    let str_arr = array(db, string);
    let int_arr = array(db, int_ty);
    let long_arr = array(db, long_ty);
    let list_str_arr = array(db, list_str);

    let eval = |operand_ty: Type<'_>, tested_ty: Type<'_>| -> Option<bool> {
        let types = build_inference(
            &[(tc.operand, operand_ty)],
            &[(TypeRefSource::TypeCheck { expr: tc.expr_id }, tested_ty)],
            &[],
        );
        tests_castable_type(db, view, &body, &types, tc.expr_id)
    };

    // Castability::Never -> Some(false).
    for (op, tested) in [
        (string, integer),
        (closed, marker),
        (marker, closed),
        (list_str, list_int),
        (int_arr, long_arr),
        (str_arr, string),
        (string, str_arr),
        (bool_ty, int_ty),
        (Type::new_unit(db), object),
        (Type::java_null_type(db), int_ty),
    ] {
        assert_eq!(eval(op, tested), Some(false));
    }

    // Castability::Checked -> Some(true).
    for (op, tested) in [
        (object, string),
        (sub, sup),
        (sup, sub),
        (open, marker),
        (object, str_arr),
        (str_arr, object),
        (list_star, coll_star),
        (int_ty, long_ty),
        (int_ty, integer),
        (integer, int_ty),
        (Type::java_null_type(db), string),
    ] {
        assert_eq!(eval(op, tested), Some(true));
    }

    // Castability::Unchecked -> Some(true).
    for (op, tested) in [
        (object, list_str),
        (list_raw, list_str),
        (list_star, list_str),
        (object, list_str_arr),
        (object, box_tp),
    ] {
        assert_eq!(eval(op, tested), Some(true));
    }

    // Castability::Unknown -> None.
    let err = Type::new_error(db);
    let err_cls = applied(
        db,
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("", &["Missing"]),
        ),
        &[],
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([object, marker])),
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
            id: InferVarId::new(1),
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
    for unknown_ty in [err, err_cls, inter, func, ivar, flex] {
        assert_eq!(eval(unknown_ty, object), None);
        assert_eq!(eval(object, unknown_ty), None);
    }
}

#[test]
fn tests_castable_type_works_for_plain_pattern_and_record_pattern_instanceof() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        record Pair(String a, Integer b) {}
        class Sample {
            boolean check(Object x, String y, Object z) {
                boolean p1 = x instanceof String;
                boolean p2 = y instanceof Integer i;
                boolean p3 = z instanceof Pair(String a, Integer b);
                return p1 && p2 && p3;
            }
        }
        "#,
    );
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, fid);
    let body = body_with_type_check(db, sf);
    let checks = collect_type_checks(&body);
    assert_eq!(checks.len(), 3);

    let plain = checks
        .iter()
        .find(|c| c.binding.is_none() && !c.has_pattern)
        .expect("plain instanceof");
    let binding_pat = checks
        .iter()
        .find(|c| c.binding.is_some() && !c.has_pattern)
        .expect("type pattern instanceof");
    let record_pat = checks
        .iter()
        .find(|c| c.has_pattern)
        .expect("record pattern instanceof");

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let pair = applied(db, lookup(db, "", "Pair"), &[]);

    let types = build_inference(
        &[
            (plain.operand, object),
            (binding_pat.operand, string),
            (record_pat.operand, object),
        ],
        &[
            (
                TypeRefSource::TypeCheck {
                    expr: plain.expr_id,
                },
                string,
            ),
            (
                TypeRefSource::TypeCheck {
                    expr: binding_pat.expr_id,
                },
                integer,
            ),
            (
                TypeRefSource::TypeCheck {
                    expr: record_pat.expr_id,
                },
                pair,
            ),
        ],
        &[],
    );

    assert_eq!(
        tests_castable_type(db, view, &body, &types, plain.expr_id),
        Some(true)
    );
    assert_eq!(
        tests_castable_type(db, view, &body, &types, binding_pat.expr_id),
        Some(false)
    );
    assert_eq!(
        tests_castable_type(db, view, &body, &types, record_pat.expr_id),
        Some(true)
    );
}
