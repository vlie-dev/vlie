// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ---------------------------------------------------------------------------
// tests_non_reifiable_type
// ---------------------------------------------------------------------------

#[test]
fn tests_non_reifiable_type_returns_false_for_non_type_check_and_missing_resolution() {
    let (test_db, sf, _) = java_fixture(
        r#"
        class Sample {
            boolean check(Object x) {
                boolean eq = x == null;
                return eq && (x instanceof String);
            }
        }
        "#,
    );
    let db = test_db.db();
    let body = body_with_type_check(db, sf);
    let tc = &collect_type_checks(&body)[0];

    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let list_str = applied(
        db,
        lookup(db, "java.util", "List"),
        &[TypeArg::Invariant(string)],
    );

    let empty = InferenceResult::empty();
    assert!(!tests_non_reifiable_type(db, &body, &empty, tc.expr_id));

    let wrong_src = build_inference(
        &[],
        &[(TypeRefSource::SuperQualifier { expr: tc.expr_id }, list_str)],
        &[],
    );
    assert!(!tests_non_reifiable_type(db, &body, &wrong_src, tc.expr_id));

    let non_tc_ids: Vec<ExprId<'_>> = body
        .exprs
        .iter()
        .filter_map(|(id, expr)| (!matches!(expr, Expr::TypeCheck { .. })).then_some(id))
        .collect();
    let refs: Vec<_> = non_tc_ids
        .iter()
        .map(|&id| (TypeRefSource::TypeCheck { expr: id }, list_str))
        .collect();
    let types = build_inference(&[], &refs, &[]);
    for id in non_tc_ids {
        assert!(!tests_non_reifiable_type(db, &body, &types, id));
    }
}

#[test]
fn tests_non_reifiable_type_classifies_reifiable_and_non_reifiable_types() {
    let (test_db, sf, fid) = java_fixture(
        r#"
        class Outer<T> { class Inner<U> {} }
        class Holder<T> {}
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
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let integer = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let map_id = lookup(db, "java.util", "Map");
    let outer_id = lookup(db, "", "Outer");
    let inner_id = nested(db, view, outer_id, "Inner");
    let holder_id = lookup(db, "", "Holder");

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);

    let list_raw = applied(db, list_id, &[]);
    let list_star = applied(db, list_id, &[TypeArg::Star]);
    let list_ext_obj = applied(db, list_id, &[TypeArg::Covariant(object)]);
    let map_stars = applied(db, map_id, &[TypeArg::Star, TypeArg::Star]);
    let outer_star_inner_star = applied_outer(
        db,
        inner_id,
        &[TypeArg::Star],
        applied(db, outer_id, &[TypeArg::Star]),
    );
    let outer_raw_inner_raw = applied_outer(db, inner_id, &[], applied(db, outer_id, &[]));

    let eval = |tested: Type<'_>| -> bool {
        let types = build_inference(
            &[],
            &[(TypeRefSource::TypeCheck { expr: tc.expr_id }, tested)],
            &[],
        );
        tests_non_reifiable_type(db, &body, &types, tc.expr_id)
    };

    // Reifiable types -> false.
    for reifiable in [
        string,
        object,
        list_raw,
        list_star,
        list_ext_obj,
        map_stars,
        int_ty,
        bool_ty,
        array(db, int_ty),
        array(db, array(db, int_ty)),
        array(db, string),
        array(db, array(db, string)),
        array(db, list_star),
        array(db, list_raw),
        outer_star_inner_star,
        outer_raw_inner_raw,
        Type::java_null_type(db),
        Type::new_unit(db),
        Type::new_error(db),
    ] {
        assert!(!eval(reifiable), "expected {reifiable:?} to be reifiable");
    }

    // Non-reifiable types -> true.
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let list_ext_num = applied(db, list_id, &[TypeArg::Covariant(number)]);
    let list_sup_int = applied(db, list_id, &[TypeArg::Contravariant(integer)]);
    let map_str_star = applied(db, map_id, &[TypeArg::Invariant(string), TypeArg::Star]);
    let map_star_int = applied(db, map_id, &[TypeArg::Star, TypeArg::Invariant(integer)]);
    let tp = tparam(db, holder_id, 0);
    let cap = captured(db, holder_id, 0, number, None, 1);
    let outer_str_inner_star = applied_outer(
        db,
        inner_id,
        &[TypeArg::Star],
        applied(db, outer_id, &[TypeArg::Invariant(string)]),
    );
    let outer_star_inner_str = applied_outer(
        db,
        inner_id,
        &[TypeArg::Invariant(string)],
        applied(db, outer_id, &[TypeArg::Star]),
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([object, string])),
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
    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: string,
            upper: object,
        },
        Nullability::NotNull,
    );
    let ivar = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(2),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );

    for non_reifiable in [
        list_str,
        list_ext_num,
        list_sup_int,
        map_str_star,
        map_star_int,
        tp,
        cap,
        array(db, list_str),
        array(db, tp),
        array(db, list_ext_num),
        array(db, array(db, list_str)),
        outer_str_inner_star,
        outer_star_inner_str,
        inter,
        func,
        flex,
        ivar,
    ] {
        assert!(
            eval(non_reifiable),
            "expected {non_reifiable:?} to be non-reifiable"
        );
    }
}

#[test]
fn tests_non_reifiable_type_across_multiple_instanceof_forms_in_one_body() {
    let (test_db, sf, _) = java_fixture(
        r#"
        record Box<T>(T value) {}
        class Sample {
            boolean check(Object x) {
                boolean a = x instanceof java.util.List;
                boolean b = x instanceof java.util.List l;
                boolean c = x instanceof Box(String s);
                return a && b && c;
            }
        }
        "#,
    );
    let db = test_db.db();
    let body = body_with_type_check(db, sf);
    let checks = collect_type_checks(&body);
    assert_eq!(checks.len(), 3);

    let plain = checks
        .iter()
        .find(|c| c.binding.is_none() && !c.has_pattern)
        .expect("plain");
    let pat = checks
        .iter()
        .find(|c| c.binding.is_some() && !c.has_pattern)
        .expect("pattern");
    let rec = checks.iter().find(|c| c.has_pattern).expect("record");

    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let list_id = lookup(db, "java.util", "List");
    let box_id = lookup(db, "", "Box");
    let list_star = applied(db, list_id, &[TypeArg::Star]);
    let list_str = applied(db, list_id, &[TypeArg::Invariant(string)]);
    let box_str = applied(db, box_id, &[TypeArg::Invariant(string)]);

    let types = build_inference(
        &[],
        &[
            (
                TypeRefSource::TypeCheck {
                    expr: plain.expr_id,
                },
                list_star,
            ),
            (TypeRefSource::TypeCheck { expr: pat.expr_id }, list_str),
            (TypeRefSource::TypeCheck { expr: rec.expr_id }, box_str),
        ],
        &[],
    );

    assert!(!tests_non_reifiable_type(db, &body, &types, plain.expr_id));
    assert!(tests_non_reifiable_type(db, &body, &types, pat.expr_id));
    assert!(tests_non_reifiable_type(db, &body, &types, rec.expr_id));
}
