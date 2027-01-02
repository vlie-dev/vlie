// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_hir_queries::{Expr, HirNode, flow::FlowPoint};
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type};

use crate::fixture::{binding, context, expr, local, named, record};

mod equality_cases;

#[test]
fn null_tests_record_polarity_for_either_operand() {
    for (condition, equal) in [
        ("x == null", true),
        ("null == x", true),
        ("x != null", false),
        ("null !== x", false),
        ("!(x == null)", false),
    ] {
        let source = format!("fun f(x: String?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let ctx = context(db, sf, 0);
        let root = ctx.bwsm.body.body_expr.expect("condition");
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, root, |_| None);
        let target = local(&ctx, "x");
        let (null, non_null) = if equal { (yes, no) } else { (no, yes) };
        assert_eq!(null, [(target.clone(), Narrowing::Null)], "{condition}");
        assert_eq!(non_null, [(target, Narrowing::NotNull)], "{condition}");
    }
}

#[test]
fn conjunction_and_disjunction_keep_only_the_facts_of_the_reached_outcome() {
    for (condition, then_facts, else_facts) in [
        (
            "x != null && y != null",
            vec![("x", Narrowing::NotNull), ("y", Narrowing::NotNull)],
            vec![],
        ),
        (
            "x == null || y == null",
            vec![],
            vec![("x", Narrowing::NotNull), ("y", Narrowing::NotNull)],
        ),
        (
            "x != null || false",
            vec![("x", Narrowing::NotNull)],
            vec![("x", Narrowing::Null)],
        ),
        (
            "true && x != null",
            vec![("x", Narrowing::NotNull)],
            vec![("x", Narrowing::Null)],
        ),
        ("true || x != null", vec![], vec![]),
        ("false && x != null", vec![], vec![]),
    ] {
        let source = format!("fun f(x: String?, y: String?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let ctx = context(db, sf, 0);
        let expected = |facts: Vec<_>| {
            facts
                .into_iter()
                .map(|(name, narrowing)| (local(&ctx, name), narrowing))
                .collect::<Vec<_>>()
        };
        let (yes, no) =
            extract_narrowings::<InferenceWalk>(&ctx, ctx.bwsm.body.body_expr.unwrap(), |_| None);
        assert_eq!(yes, expected(then_facts), "true: {condition}");
        assert_eq!(no, expected(else_facts), "false: {condition}");
    }
}

#[test]
fn diverging_right_operand_keeps_only_the_short_circuit_outcome() {
    for (condition, short_circuits_true) in [
        ("x != null || error(\"missing\")", true),
        ("x == null && error(\"missing\")", false),
    ] {
        let source = format!("fun f(x: String?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let root = ctx.bwsm.body.body_expr.expect("condition");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[root] else {
            panic!("condition");
        };
        ctx.refinements
            .record_point(FlowPoint::Exit(HirNode::Expr(lhs)));
        ctx.refinements.end_normal_flow();
        ctx.refinements
            .record_point(FlowPoint::Exit(HirNode::Expr(rhs)));
        assert!(
            ctx.refinements.right_ends_normal_flow(lhs, rhs),
            "{condition}"
        );
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, root, |_| None);
        let (reached, diverging) = if short_circuits_true {
            (yes, no)
        } else {
            (no, yes)
        };
        assert_eq!(
            reached,
            [(local(&ctx, "x"), Narrowing::NotNull)],
            "{condition}"
        );
        assert!(diverging.is_empty(), "{condition}");
    }
}

#[test]
fn type_tests_record_both_polarities_and_java_only_records_pattern_variable() {
    for (source, negated) in [
        ("fun f(x: Any) = x is String", false),
        ("fun f(x: Any) = x !is String", true),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let ctx = context(db, sf, 0);
        for ty in [
            named(&ctx, "kotlin", "String", Nullability::NotNull),
            named(&ctx, "java.lang", "Object", Nullability::Nullable),
        ] {
            let (yes, no) =
                extract_narrowings::<InferenceWalk>(&ctx, ctx.bwsm.body.body_expr.unwrap(), |_| {
                    Some(ty)
                });
            let (included, excluded) = if negated { (no, yes) } else { (yes, no) };
            let x = local(&ctx, "x");
            assert_eq!(
                included,
                [(x.clone(), Narrowing::IsType(ty))],
                "{source}, {ty:?}"
            );
            assert_eq!(
                excluded,
                [(x, Narrowing::IsNotType(ty))],
                "{source}, {ty:?}"
            );
        }
    }
    let (mut fixture, sf) =
        TestDb::single_java("class A { boolean f(Object x) { return x instanceof String s; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::TypeCheck { .. }));
    let ty = named(&ctx, "java.lang", "String", Nullability::NotNull);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| Some(ty));
    assert_eq!(yes, [(local(&ctx, "s"), Narrowing::IsType(ty))]);
    assert_eq!(no, [(local(&ctx, "s"), Narrowing::IsNotType(ty))]);
}

#[test]
fn kotlin_null_only_type_has_same_comparison_subject_as_null_literal() {
    for (condition, null_on_rhs) in [("x == y", true), ("y == x", false)] {
        let source = format!("fun f(x: String?, y: Nothing?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let id = ctx.bwsm.body.body_expr.unwrap();
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert!(yes.is_empty() && no.is_empty());
        let nothing = named(&ctx, "kotlin", "Nothing", Nullability::Nullable);
        record(&mut ctx, if null_on_rhs { rhs } else { lhs }, nothing);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let x = local(&ctx, "x");
        assert_eq!(yes, [(x.clone(), Narrowing::Null)]);
        assert_eq!(no, [(x, Narrowing::NotNull)]);
    }
}

#[test]
fn boolean_literal_equality_preserves_only_reachable_value_implications() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(b: Boolean?, x: String?) = b == true");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let Expr::BinaryOp { lhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let b = binding(&ctx, "b");
    let x = local(&ctx, "x");
    ctx.refinements.record_implications(
        b,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            on_false: vec![(x.clone(), Narrowing::Null)],
            ..VariableImplications::default()
        },
    );
    let bool_ty = named(&ctx, "kotlin", "Boolean", Nullability::Nullable);
    record(&mut ctx, lhs, bool_ty);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.contains(&(x.clone(), Narrowing::NotNull)));
    assert!(yes.contains(&(local(&ctx, "b"), Narrowing::NotNull)));
    assert!(!no.iter().any(|(target, _)| target == &x));
    record(
        &mut ctx,
        lhs,
        Type::new_primitive(db, PrimitiveType::Boolean),
    );
    let (_, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(no.contains(&(x, Narrowing::Null)));
}

#[test]
fn interpolated_string_is_distinguished_from_a_literal() {
    for (value, typed_equality) in [(r#""abc""#, false), (r#""${1}""#, true)] {
        let source = format!("fun f(x: String?) = x == {value}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = ctx.bwsm.body.body_expr.unwrap();
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let string = named(&ctx, "kotlin", "String", Nullability::NotNull);
        let nullable = string.with_top_nullability(db, Nullability::Nullable);
        record(&mut ctx, lhs, nullable);
        record(&mut ctx, rhs, string);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let x = local(&ctx, "x");
        assert!(yes.contains(&(x.clone(), Narrowing::NotNull)));
        assert_eq!(
            yes.contains(&(x, Narrowing::IsType(string))),
            typed_equality,
            "{source}"
        );
        assert!(no.is_empty());
    }
}

#[test]
fn typealias_nullable_nothing_comparison_narrows_subject() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("typealias N = Nothing?\nfun f(x: Any?, n: N) = x != n");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let imports = vlie_name_resolution::import_map::file_import_map(db, sf);
    let alias_nullable_nothing = vlie_type_hierarchy::type_resolve::resolve_type_ref_impl(
        db,
        &imports,
        &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("N")),
    );
    assert!(vlie_inference_flow_facts::is_null_only_type(
        db,
        alias_nullable_nothing
    ));
    for (nullability, null_only) in [(Nullability::Nullable, true), (Nullability::NotNull, false)] {
        let nothing = Type::new(db, vlie_type_model::TypeKind::Never, nullability);
        assert_eq!(
            vlie_inference_flow_facts::is_null_only_type(db, nothing),
            null_only
        );
    }
    let root = ctx.bwsm.body.body_expr.unwrap();
    let Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[root] else {
        panic!("comparison");
    };
    record(&mut ctx, rhs, alias_nullable_nothing);
    let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, root, |_| None);
    let x = local(&ctx, "x");
    assert!(positive.contains(&(x.clone(), Narrowing::NotNull)));
    assert!(negative.contains(&(x, Narrowing::Null)));
}

#[test]
fn true_or_rhs_does_not_leak_rhs_negative_narrowings() {
    for source in [
        "fun f(x: Any) = true || x is String",
        "fun f(x: Any) = false && x is String",
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let ctx = context(db, sf, 0);
        let ty = named(&ctx, "kotlin", "String", Nullability::NotNull);
        let (yes, no) =
            extract_narrowings::<InferenceWalk>(&ctx, ctx.bwsm.body.body_expr.unwrap(), |_| {
                Some(ty)
            });
        assert!(yes.is_empty(), "{source}: leaked positive {yes:?}");
        assert!(no.is_empty(), "{source}: leaked negative {no:?}");
    }
}

#[test]
fn nullable_boolean_elvis_activates_only_the_nonfallback_outcome() {
    for (fallback, positive_holds) in [(false, true), (true, false)] {
        let source = format!("fun f(b: Boolean?, x: String?) = b ?: {fallback}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = ctx.bwsm.body.body_expr.expect("elvis condition");
        let Expr::Elvis { expr: lhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("elvis");
        };
        let b = binding(&ctx, "b");
        let x = local(&ctx, "x");
        let b_target = local(&ctx, "b");
        ctx.refinements.record_implications(
            b,
            VariableImplications {
                on_true: vec![(x.clone(), Narrowing::NotNull)],
                on_false: vec![(x.clone(), Narrowing::Null)],
                ..Default::default()
            },
        );
        let ty = named(&ctx, "kotlin", "Boolean", Nullability::Nullable);
        record(&mut ctx, lhs, ty);
        let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let (proved, unknown) = if positive_holds {
            (positive, negative)
        } else {
            (negative, positive)
        };
        let expected = if positive_holds {
            Narrowing::NotNull
        } else {
            Narrowing::Null
        };
        assert_eq!(
            proved,
            [(x.clone(), expected), (b_target, Narrowing::NotNull)]
        );
        assert!(unknown.is_empty());
        record(
            &mut ctx,
            lhs,
            Type::new_primitive(db, PrimitiveType::Boolean),
        );
        let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert_eq!(positive, [(x.clone(), Narrowing::NotNull)]);
        assert_eq!(negative, [(x, Narrowing::Null)]);
    }
}

#[test]
fn boolean_non_null_assertion_proves_the_place_on_both_outcomes() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(b: Boolean?) = b!!");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), sf, 0);
    let id = ctx.bwsm.body.body_expr.expect("condition");
    assert!(matches!(ctx.bwsm.body.exprs[id], Expr::NotNullAssert(_)));
    let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert_eq!(positive, [(local(&ctx, "b"), Narrowing::NotNull)]);
    assert_eq!(negative, positive);
}

#[test]
fn equality_nonnull_fact_from_platform_value_depends_on_kotlin_language_version() {
    for (version, nonnull) in [(KotlinVersion::V2_4, true), (KotlinVersion::V2_5, false)] {
        let (mut fixture, sf) = TestDb::single_kotlin("open class C\nfun f(x: C?, y: C) = x == y");
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin: version,
                ..Default::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let id = ctx.bwsm.body.body_expr.expect("comparison");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let nullable = named(&ctx, "", "C", Nullability::Nullable);
        let platform = named(&ctx, "", "C", Nullability::Unknown);
        record(&mut ctx, lhs, nullable);
        record(&mut ctx, rhs, platform);
        let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let x = local(&ctx, "x");
        assert_eq!(
            positive.contains(&(x, Narrowing::NotNull)),
            nonnull,
            "{version:?}"
        );
        assert!(negative.is_empty());
    }
}

#[test]
fn both_paths_of_short_circuit_join_retain_only_common_narrowings() {
    for (source, on_true, on_false) in [
        (
            "x != null || x != null",
            vec![("x", Narrowing::NotNull)],
            vec![("x", Narrowing::Null)],
        ),
        (
            "x == null && x == null",
            vec![("x", Narrowing::Null)],
            vec![("x", Narrowing::NotNull)],
        ),
        (
            "x != null || y != null",
            vec![],
            vec![("x", Narrowing::Null), ("y", Narrowing::Null)],
        ),
        (
            "x != null && y != null",
            vec![("x", Narrowing::NotNull), ("y", Narrowing::NotNull)],
            vec![],
        ),
    ] {
        let source = format!("fun f(x: String?, y: String?) = {source}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let ctx = context(fixture.db(), sf, 0);
        let condition = ctx.bwsm.body.body_expr.expect("Boolean condition");
        let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
        for (actual, expected) in [(positive, on_true), (negative, on_false)] {
            let expected = expected
                .into_iter()
                .map(|(name, fact)| (local(&ctx, name), fact))
                .collect::<Vec<_>>();
            // Repeated identical facts on evaluated operands are allowed.
            // Every distinct fact must still match its expected outcome.
            assert!(
                expected.iter().all(|fact| actual.contains(fact)),
                "{source}: {actual:?}"
            );
            assert!(
                actual.iter().all(|fact| expected.contains(fact)),
                "{source}: {actual:?}"
            );
        }
    }
}

#[test]
fn elvis_boolean_drops_non_null_implications_for_places_written_by_lhs() {
    let source = "fun f(a: String?, y: String?) { var x = a; (run { x = null; true } ?: false) }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    let Expr::Elvis { expr: lhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("elvis");
    };
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let ty = named(&ctx, "kotlin", "Boolean", Nullability::Nullable);
    record(&mut ctx, lhs, ty);
    ctx.call_contract_narrowings.insert(
        lhs,
        CallContractNarrowings {
            on_not_null: vec![(x, Narrowing::NotNull), (y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert_eq!(yes, [(y, Narrowing::NotNull)]);
    assert!(no.is_empty());
}

#[test]
fn java_pattern_combinations_follow_definite_match_and_ignore_bindingless_tests() {
    for (op, introduces) in [("&&", true), ("||", false), ("&", true), ("|", false)] {
        let source = format!(
            "class C {{ boolean f(Object x, Object y) {{ \
             return x instanceof C a {op} y instanceof C b; }} }}"
        );
        let (mut fixture, sf) = TestDb::single_java(&source);
        fixture.seal_workspace();
        let ctx = context(fixture.db(), sf, 0);
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let ty = named(&ctx, "", "C", Nullability::Unknown);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let a = local(&ctx, "a");
        let b = local(&ctx, "b");
        if introduces {
            assert_eq!(
                yes,
                [(a, Narrowing::IsType(ty)), (b, Narrowing::IsType(ty))],
                "{op}"
            );
            assert!(no.is_empty(), "{op}");
        } else {
            assert!(yes.is_empty(), "{op}");
            assert_eq!(
                no,
                [(a, Narrowing::IsNotType(ty)), (b, Narrowing::IsNotType(ty))],
                "{op}"
            );
        }
    }
    let (mut fixture, sf) =
        TestDb::single_java("class C { boolean f(Object x) { return x instanceof C; } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::TypeCheck { .. }));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty());
    assert!(no.is_empty());
}

#[test]
fn right_operand_write_invalidates_left_condition_facts() {
    let source = "fun f(p: String?, y: String?) { var x = p; \
        x != null && run { x = null; y != null } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let id = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: vlie_hir_queries::BinaryOp::And,
                ..
            }
        )
    });
    let Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("and");
    };
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        rhs,
        CallContractNarrowings {
            on_true: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert_eq!(yes, [(y, Narrowing::NotNull)]);
    assert!(no.is_empty());
}

#[test]
fn boolean_literal_polarity_handles_reversed_equality_and_inequality() {
    for (condition, equal_outcome, literal_value) in [
        ("false == b", true, false),
        ("b == false", true, false),
        ("b != true", false, true),
        ("true != b", false, true),
    ] {
        let source = format!("fun f(b: Boolean?, x: String?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let root = ctx.bwsm.body.body_expr.expect("comparison");
        let b = binding(&ctx, "b");
        let read = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, _)| (ctx.resolve_local(id) == Some(b)).then_some(id))
            .expect("local read");
        let x = local(&ctx, "x");
        let b_target = local(&ctx, "b");
        ctx.refinements.record_implications(
            b,
            VariableImplications {
                on_true: vec![(x.clone(), Narrowing::NotNull)],
                on_false: vec![(x.clone(), Narrowing::Null)],
                ..Default::default()
            },
        );
        let boolean = named(&ctx, "kotlin", "Boolean", Nullability::Nullable);
        record(&mut ctx, read, boolean);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, root, |_| None);
        let (equal, unequal) = if equal_outcome { (yes, no) } else { (no, yes) };
        let value_fact = if literal_value {
            Narrowing::NotNull
        } else {
            Narrowing::Null
        };
        assert_eq!(
            equal,
            [(b_target.clone(), Narrowing::NotNull), (x, value_fact)],
            "{condition}"
        );
        assert_eq!(
            unequal,
            [(
                b_target,
                Narrowing::NotEqualTo(vlie_hir_queries::WhenCase::Boolean(literal_value))
            )],
            "{condition}"
        );
    }
}

#[test]
fn getter_and_safe_call_selector_transfer_boolean_contract_outcomes() {
    for safe in [false, true] {
        let condition = if safe { "c?.p == true" } else { "c.p" };
        let source = format!("class C(val p: Boolean)\nfun f(c: C?, x: String?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let root = ctx.bwsm.body.body_expr.expect("condition");
        let getter = expr(
            &ctx,
            |e| matches!(e, Expr::FieldAccess { name, .. } if name == "p"),
        );
        let x = local(&ctx, "x");
        ctx.call_contract_narrowings.insert(
            getter,
            CallContractNarrowings {
                on_true: vec![(x.clone(), Narrowing::NotNull)],
                on_false: vec![(x.clone(), Narrowing::Null)],
                ..Default::default()
            },
        );
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, root, |_| None);
        assert_eq!(yes, [(x.clone(), Narrowing::NotNull)], "{condition}");
        let expected = if safe {
            (
                vlie_inference_flow_facts::NarrowTarget::qualified(local(&ctx, "c"), ["p".into()]),
                Narrowing::NotEqualTo(vlie_hir_queries::WhenCase::Boolean(true)),
            )
        } else {
            (x, Narrowing::Null)
        };
        assert_eq!(no, [expected], "{condition}");
    }
}

#[test]
fn kotlin_25_java_constant_proves_non_null_but_platform_field_does_not() {
    for (field, proves) in [("CONST", true), ("mutable", false)] {
        let source = format!("fun f(x: String?) = x == J.{field}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.add_java(
            r#"public class J {
            public static final String CONST = "x";
            public static String mutable;
        }"#,
        );
        fixture.add_java("package java.lang; public final class String {}");
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin: KotlinVersion::V2_5,
                ..Default::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = ctx.bwsm.body.body_expr.expect("comparison");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let nullable = named(&ctx, "kotlin", "String", Nullability::Nullable);
        let platform = nullable.with_top_nullability(db, Nullability::Unknown);
        record(&mut ctx, lhs, nullable);
        record(&mut ctx, rhs, platform);
        assert_eq!(
            vlie_name_resolution::constant::kotlin_constant_value_in(
                db,
                ctx.func,
                &ctx.bwsm,
                ctx.fim(),
                rhs
            )
            .is_some(),
            proves,
            "{field}"
        );
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert_eq!(
            yes.contains(&(local(&ctx, "x"), Narrowing::NotNull)),
            proves,
            "{field}"
        );
        assert!(no.is_empty(), "{field}");
    }
}
