// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_flow_attribution::refinements_facts::{
    elvis_non_null_facts, non_null_facts, type_facts,
};
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::Nullability;

use crate::fixture::{binding, context, expr, local, named, record};

#[test]
fn a_non_null_local_carries_transitive_implications_once_through_cycles() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: String?, b: String?, c: String?) = a");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let a = local(&ctx, "a");
    let b = local(&ctx, "b");
    let c = local(&ctx, "c");
    let string = named(&ctx, "kotlin", "String", Nullability::NotNull);
    for (name, facts) in [
        ("a", vec![(b.clone(), Narrowing::NotNull)]),
        ("b", vec![(c.clone(), Narrowing::IsType(string))]),
        ("c", vec![(a.clone(), Narrowing::NotNull)]),
    ] {
        let binding = binding(&ctx, name);
        ctx.refinements.record_implications(
            binding,
            VariableImplications {
                on_not_null: facts,
                ..VariableImplications::default()
            },
        );
    }
    let root = ctx.bwsm.body.body_expr.unwrap();
    assert_eq!(
        non_null_facts::<InferenceWalk>(&ctx, root),
        [
            (a, Narrowing::NotNull),
            (b, Narrowing::NotNull),
            (c, Narrowing::IsType(string))
        ]
    );
}

#[test]
fn only_non_null_type_test_activates_local_and_call_implications() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: Any?, b: String?, c: String?) = a");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let a = local(&ctx, "a");
    let b = local(&ctx, "b");
    let c = local(&ctx, "c");
    let binding = binding(&ctx, "a");
    ctx.refinements.record_implications(
        binding,
        VariableImplications {
            on_not_null: vec![(b.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    let root = ctx.bwsm.body.body_expr.unwrap();
    ctx.call_contract_narrowings.insert(
        root,
        CallContractNarrowings {
            on_not_null: vec![(c.clone(), Narrowing::NotNull)],
            ..CallContractNarrowings::default()
        },
    );
    let string = named(&ctx, "kotlin", "String", Nullability::NotNull);
    let nullable = named(&ctx, "kotlin", "String", Nullability::Nullable);
    assert_eq!(
        type_facts::<InferenceWalk>(&ctx, root, nullable),
        [(a.clone(), Narrowing::IsType(nullable))]
    );
    assert_eq!(
        type_facts::<InferenceWalk>(&ctx, root, string),
        [
            (a, Narrowing::IsType(string)),
            (b, Narrowing::NotNull),
            (c, Narrowing::NotNull)
        ]
    );
}

#[test]
fn a_non_null_safe_cast_proves_the_original_place_has_the_target_type() {
    let (mut fixture, sf) = TestDb::single_kotlin("class C\nfun f(x: Any?) = x as? C");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let cast = expr(&ctx, |e| matches!(e, Expr::Cast { safe: true, .. }));
    let x = local(&ctx, "x");
    let nullable = named(&ctx, "", "C", Nullability::Nullable);
    let cast_type = named(&ctx, "", "C", Nullability::NotNull);
    record(&mut ctx, cast, nullable);
    let facts = non_null_facts::<InferenceWalk>(&ctx, cast);
    assert_eq!(
        facts,
        [
            (x.clone(), Narrowing::IsType(cast_type)),
            (x, Narrowing::NotNull)
        ]
    );
    assert_eq!(elvis_non_null_facts::<InferenceWalk>(&ctx, cast), facts);
    // The failed resolution cannot assert a target type for the operand.
    record(&mut ctx, cast, vlie_type_model::Type::new_error(db));
    assert_eq!(
        non_null_facts::<InferenceWalk>(&ctx, cast),
        [(local(&ctx, "x"), Narrowing::NotNull)]
    );
}

#[test]
fn a_diverging_elvis_preserves_the_original_safe_cast_before_selectors() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "class S(val n: String?)\nfun f(x: Any?) = (x as? S)?.n ?: return null",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let cast = expr(&ctx, |e| matches!(e, Expr::Cast { safe: true, .. }));
    let chain = expr(&ctx, |e| matches!(e, Expr::SafeCall { .. }));
    let nullable = named(&ctx, "", "S", Nullability::Nullable);
    let nonnull = named(&ctx, "", "S", Nullability::NotNull);
    record(&mut ctx, cast, nullable);
    let facts = elvis_non_null_facts::<InferenceWalk>(&ctx, chain);
    assert!(facts.contains(&(local(&ctx, "x"), Narrowing::IsType(nonnull))));
    assert!(facts.contains(&(local(&ctx, "x"), Narrowing::NotNull)));
}

#[test]
fn safe_call_non_null_result_combines_proven_selector_state_and_contract_effects() {
    let source = "class C(val p: String?)\nfun f(x: C?, y: String?, z: String?) = x?.p";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let safe_call = ctx.bwsm.body.body_expr.expect("safe call");
    let Expr::SafeCall { call: selector, .. } = ctx.bwsm.body.exprs[safe_call] else {
        panic!("safe call");
    };
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let z = local(&ctx, "z");
    ctx.refinements.defer_continuation();
    ctx.refinements.narrow_target(&x, Narrowing::NotNull);
    ctx.refinements.join_safe_call(safe_call);
    assert!(!ctx.refinements.has_narrowing(&x));
    ctx.call_contract_narrowings.insert(
        safe_call,
        CallContractNarrowings {
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    ctx.call_contract_narrowings.insert(
        selector,
        CallContractNarrowings {
            on_not_null: vec![(z.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    let facts = non_null_facts::<InferenceWalk>(&ctx, safe_call);
    assert_eq!(
        facts,
        [
            (y.clone(), Narrowing::NotNull),
            (x.clone(), Narrowing::NotNull),
            (z.clone(), Narrowing::NotNull),
        ]
    );
    let nullable = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let selected = vlie_inference_flow_facts::NarrowTarget::qualified(x.clone(), ["p".into()]);
    assert_eq!(
        type_facts::<InferenceWalk>(&ctx, safe_call, nullable),
        [(selected.clone(), Narrowing::IsType(nullable))]
    );
    let nonnull = nullable.with_top_nullability(db, Nullability::NotNull);
    let mut expected = facts;
    expected.push((selected, Narrowing::IsType(nonnull)));
    assert_eq!(
        type_facts::<InferenceWalk>(&ctx, safe_call, nonnull),
        expected
    );
    for place in [&x, &y, &z] {
        assert!(!ctx.refinements.has_narrowing(place));
    }
}

#[test]
fn nested_safe_cast_backtracks_to_original_place_without_using_unresolved_cast_target() {
    let source = "class C\nclass D\nfun f(x: Any?) = (x as? C) as? D";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let outer = ctx.bwsm.body.body_expr.expect("outer cast");
    let Expr::Cast {
        expr: inner,
        safe: true,
        ..
    } = ctx.bwsm.body.exprs[outer]
    else {
        panic!("outer safe cast");
    };
    assert!(matches!(
        ctx.bwsm.body.exprs[inner],
        Expr::Cast { safe: true, .. }
    ));
    let c = named(&ctx, "", "C", Nullability::Nullable);
    let d = named(&ctx, "", "D", Nullability::Nullable);
    record(&mut ctx, inner, c);
    record(&mut ctx, outer, d);
    let x = local(&ctx, "x");
    // Casting the result cannot establish that the original place has D;
    // the directly applied safe cast still proves C and non-nullness.
    let expected = [
        (
            x.clone(),
            Narrowing::IsType(c.with_top_nullability(db, Nullability::NotNull)),
        ),
        (x.clone(), Narrowing::NotNull),
    ];
    assert_eq!(non_null_facts::<InferenceWalk>(&ctx, outer), expected);
    record(&mut ctx, outer, vlie_type_model::Type::new_error(db));
    assert_eq!(non_null_facts::<InferenceWalk>(&ctx, outer), expected);
    record(&mut ctx, inner, vlie_type_model::Type::new_error(db));
    assert_eq!(
        non_null_facts::<InferenceWalk>(&ctx, outer),
        [(x, Narrowing::NotNull)]
    );
}

#[test]
fn elvis_through_outer_cast_preserves_original_receiver_facts_once() {
    let source = "class C(val p: Any?)\nfun f(x: Any?) = ((x as? C)?.p as? String) ?: return null";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let chain = expr(&ctx, |e| matches!(e, Expr::SafeCall { .. }));
    let Expr::SafeCall {
        receiver: inner, ..
    } = ctx.bwsm.body.exprs[chain]
    else {
        panic!("safe call");
    };
    let outer = expr(
        &ctx,
        |e| matches!(e, Expr::Cast { expr, safe: true, .. } if *expr == chain),
    );
    let c = named(&ctx, "", "C", Nullability::NotNull);
    let string = named(&ctx, "kotlin", "String", Nullability::Nullable);
    record(
        &mut ctx,
        inner,
        c.with_top_nullability(db, Nullability::Nullable),
    );
    record(&mut ctx, outer, string);
    let x = local(&ctx, "x");
    ctx.refinements.defer_continuation();
    ctx.refinements.narrow_target(&x, Narrowing::NotNull);
    ctx.refinements.join_safe_call(chain);
    let original_type = (x.clone(), Narrowing::IsType(c));
    assert!(!non_null_facts::<InferenceWalk>(&ctx, outer).contains(&original_type));
    let facts = elvis_non_null_facts::<InferenceWalk>(&ctx, outer);
    for wanted in [(x.clone(), Narrowing::IsType(c)), (x, Narrowing::NotNull)] {
        assert_eq!(facts.iter().filter(|fact| **fact == wanted).count(), 1);
    }
}

#[test]
fn safe_cast_to_modeled_builtin_keeps_its_type_but_missing_user_class_does_not() {
    for (package, name, resolves) in [("kotlin", "String", true), ("", "Missing", false)] {
        let source = format!("fun f(x: Any?) = x as? {name}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let cast = ctx.bwsm.body.body_expr.expect("cast");
        let ty = named(&ctx, package, name, Nullability::Nullable);
        record(&mut ctx, cast, ty);
        let x = local(&ctx, "x");
        let mut expected = Vec::new();
        if resolves {
            expected.push((
                x.clone(),
                Narrowing::IsType(ty.with_top_nullability(db, Nullability::NotNull)),
            ));
        }
        expected.push((x, Narrowing::NotNull));
        assert_eq!(
            non_null_facts::<InferenceWalk>(&ctx, cast),
            expected,
            "{name}"
        );
    }
}

#[test]
fn implication_diamond_deduplicates_and_does_not_follow_nullable_type_facts() {
    let source = "fun f(a: String?, b: String?, c: String?, d: String?, e: String?) = a";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let a = local(&ctx, "a");
    let b = local(&ctx, "b");
    let c = local(&ctx, "c");
    let d = local(&ctx, "d");
    let e = local(&ctx, "e");
    let nullable = named(&ctx, "kotlin", "String", Nullability::Nullable);
    for (name, facts) in [
        (
            "a",
            vec![
                (b.clone(), Narrowing::NotNull),
                (c.clone(), Narrowing::NotNull),
            ],
        ),
        ("b", vec![(d.clone(), Narrowing::NotNull)]),
        ("c", vec![(d.clone(), Narrowing::NotNull)]),
        ("d", vec![(e.clone(), Narrowing::IsType(nullable))]),
        ("e", vec![(a.clone(), Narrowing::Null)]),
    ] {
        let id = binding(&ctx, name);
        ctx.refinements.record_implications(
            id,
            VariableImplications {
                on_not_null: facts,
                ..Default::default()
            },
        );
    }
    let root = ctx.bwsm.body.body_expr.expect("local read");
    assert_eq!(
        non_null_facts::<InferenceWalk>(&ctx, root),
        [
            (a, Narrowing::NotNull),
            (b, Narrowing::NotNull),
            (c, Narrowing::NotNull),
            (d, Narrowing::NotNull),
            (e, Narrowing::IsType(nullable)),
        ]
    );
}

#[test]
fn elvis_without_cast_uses_only_recorded_safe_call_result_and_call_contracts() {
    let source = "class C(val p: String?)\nfun f(x: C?, y: String?) = x?.p ?: return null";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let chain = expr(&ctx, |e| matches!(e, Expr::SafeCall { .. }));
    let Expr::SafeCall { call: selector, .. } = ctx.bwsm.body.exprs[chain] else {
        panic!("safe call");
    };
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        selector,
        CallContractNarrowings {
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    assert_eq!(
        elvis_non_null_facts::<InferenceWalk>(&ctx, chain),
        [(y, Narrowing::NotNull)]
    );
}

#[test]
fn non_place_call_proves_contract_facts_only_for_non_null_outcome() {
    let source = "fun f(x: String?, y: String?) = read()";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        call,
        CallContractNarrowings {
            on_not_null: vec![(x.clone(), Narrowing::NotNull)],
            on_null: vec![(y.clone(), Narrowing::Null)],
            ..Default::default()
        },
    );
    let nullable = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let nonnull = nullable.with_top_nullability(ctx.db, Nullability::NotNull);
    let expected = [(x.clone(), Narrowing::NotNull)];
    assert_eq!(non_null_facts::<InferenceWalk>(&ctx, call), expected);
    assert_eq!(type_facts::<InferenceWalk>(&ctx, call, nonnull), expected);
    assert!(type_facts::<InferenceWalk>(&ctx, call, nullable).is_empty());
    assert_eq!(elvis_non_null_facts::<InferenceWalk>(&ctx, call), expected);
    assert!(!ctx.refinements.has_narrowing(&x));
    assert!(!ctx.refinements.has_narrowing(&y));
}

#[test]
fn safe_cast_to_nullable_target_proves_only_non_null_target_on_success() {
    let source = "class C\nfun f(x: Any?, y: String?) = x as? C?";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let cast = ctx.bwsm.body.body_expr.expect("cast");
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let ty = named(&ctx, "", "C", Nullability::Nullable);
    let x_binding = binding(&ctx, "x");
    ctx.refinements.record_implications(
        x_binding,
        VariableImplications {
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    record(&mut ctx, cast, ty);
    assert_eq!(
        non_null_facts::<InferenceWalk>(&ctx, cast),
        [
            (
                x.clone(),
                Narrowing::IsType(ty.with_top_nullability(ctx.db, Nullability::NotNull))
            ),
            (x.clone(), Narrowing::NotNull),
            (y.clone(), Narrowing::NotNull),
        ]
    );
    assert!(!ctx.refinements.has_narrowing(&x));
    assert!(!ctx.refinements.has_narrowing(&y));
}

#[test]
fn residual_pending_implication_revisited_through_another_edge_is_expanded_once() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: String?, b: String?, c: String?, d: String?) = a");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let a = local(&ctx, "a");
    let b = local(&ctx, "b");
    let c = local(&ctx, "c");
    let d = local(&ctx, "d");
    for (name, facts) in [
        ("a", vec![(b.clone(), Narrowing::NotNull), (c.clone(), Narrowing::NotNull)]),
        ("c", vec![(b.clone(), Narrowing::NotNull)]),
        ("b", vec![(d.clone(), Narrowing::NotNull)]),
        ("d", vec![(a.clone(), Narrowing::NotNull)]),
    ] {
        let id = binding(&ctx, name);
        ctx.refinements.record_implications(id, VariableImplications {
            on_not_null: facts,
            ..Default::default()
        });
    }
    let root = ctx.bwsm.body.body_expr.expect("local read");
    assert_eq!(non_null_facts::<InferenceWalk>(&ctx, root), [
        (a, Narrowing::NotNull), (b, Narrowing::NotNull),
        (c, Narrowing::NotNull), (d, Narrowing::NotNull),
    ]);
}
