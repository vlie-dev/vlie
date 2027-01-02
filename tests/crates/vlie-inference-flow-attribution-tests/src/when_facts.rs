// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, Pat, TypeRefSource, WhenCase};
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_flow_attribution::when_facts::{of_entry, record_writes};
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type};

use crate::fixture::{binding, context, expr, local, named, record};

#[test]
fn when_null_subject_populates_matched_null_narrowing() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: String?) { when (null) { x -> {}; else -> {} } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let x = local(&ctx, "x");
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert_eq!(facts.matched, [(x.clone(), Narrowing::Null)]);
    assert_eq!(facts.failed, [(x, Narrowing::NotNull)]);
}

#[test]
fn subjectful_null_and_type_tests_prove_opposite_outcomes() {
    for (condition, expect_type, negated) in [
        ("null", false, false),
        ("is C", true, false),
        ("!is C", true, true),
    ] {
        let source = format!(
            "class C\nfun f(x: Any?) {{ when(x) {{ {condition} -> {{}}; else -> {{}} }} }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[when]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        let x = local(&ctx, "x");
        let ty = named(&ctx, "", "C", Nullability::NotNull);
        let any = named(&ctx, "kotlin", "Any", Nullability::Nullable);
        record(&mut ctx, subject, any);
        if expect_type {
            ctx.in_progress
                .type_ref_resolutions
                .insert(TypeRefSource::Pattern { pat }, ty);
        }
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        if expect_type {
            let (yes, no) = if negated {
                (facts.failed, facts.matched)
            } else {
                (facts.matched, facts.failed)
            };
            assert!(
                yes.contains(&(x.clone(), Narrowing::IsType(ty))),
                "{condition}"
            );
            assert!(
                yes.contains(&(x.clone(), Narrowing::NotNull)),
                "{condition}"
            );
            assert_eq!(no, [(x, Narrowing::IsNotType(ty))], "{condition}");
        } else {
            assert_eq!(facts.matched, [(x.clone(), Narrowing::Null)]);
            assert_eq!(facts.failed, [(x, Narrowing::NotNull)]);
        }
    }
}

#[test]
fn subjectless_when_combines_failed_conditions_and_intersects_matched_conditions() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(x: String?, y: String?) { when { x == null, y == null -> {}; else -> {} } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    assert!(matches!(ctx.bwsm.body.pats[pat], Pat::Or(_)));
    let facts = InferenceWalk::with_narrowings_of(
        |ctx, condition| {
            let Expr::BinaryOp { lhs, .. } = ctx.bwsm.body.exprs[condition] else {
                panic!("comparison");
            };
            let target = vlie_inference_flow_facts::NarrowTarget::Local(
                ctx.resolve_local(lhs).expect("local read"),
            );
            (
                vec![(target.clone(), Narrowing::Null)],
                vec![(target, Narrowing::NotNull)],
            )
        },
        || of_entry::<InferenceWalk>(&mut ctx, when, subject, pat),
    );
    assert!(facts.matched.is_empty());
    assert_eq!(
        facts.failed,
        [
            (local(&ctx, "x"), Narrowing::NotNull),
            (local(&ctx, "y"), Narrowing::NotNull)
        ]
    );
}

#[test]
fn boolean_subject_activates_contract_or_local_implication_only_for_known_outcome() {
    for (condition, expected) in [("true", true), ("false", false)] {
        let source = format!(
            "fun f(b: Boolean?, x: String?) {{ when(b) {{ {condition} -> {{}}; else -> {{}} }} }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[when]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        let x = local(&ctx, "x");
        let b = binding(&ctx, "b");
        let positive = (x.clone(), Narrowing::NotNull);
        let negative = (x.clone(), Narrowing::Null);
        ctx.refinements.record_implications(
            b,
            VariableImplications {
                on_true: vec![positive.clone()],
                on_false: vec![negative.clone()],
                ..VariableImplications::default()
            },
        );
        let bool_nullable = named(&ctx, "kotlin", "Boolean", Nullability::Nullable);
        record(&mut ctx, subject, bool_nullable);
        let (matches, fails) = if expected {
            (positive, negative)
        } else {
            (negative, positive)
        };
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert!(facts.matched.contains(&matches));
        assert!(!facts.failed.contains(&fails));
        record(
            &mut ctx,
            subject,
            Type::new_primitive(db, PrimitiveType::Boolean),
        );
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert!(facts.matched.contains(&matches));
        assert!(facts.failed.contains(&fails));
        assert!(facts.failed.contains(&(
            local(&ctx, "b"),
            Narrowing::NotEqualTo(WhenCase::Boolean(expected))
        )));
        ctx.call_contract_narrowings.insert(
            subject,
            CallContractNarrowings {
                on_true: vec![(x.clone(), Narrowing::NotNull)],
                on_false: vec![(x, Narrowing::Null)],
                ..CallContractNarrowings::default()
            },
        );
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert!(facts.matched.contains(&matches));
        assert!(facts.failed.contains(&fails));
    }
}

#[test]
fn condition_writes_are_recorded_for_following_entries() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(p: String?) { var x = p; when(x) { run { x = null; null } -> {}; else -> {} } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match { arms, .. } = &ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    let first = arms[0].pat;
    let fallback = arms[1].pat;
    record_writes(&mut ctx, when, fallback, None);
    assert!(!ctx.condition_writes.contains_key(&when));
    record_writes(&mut ctx, when, first, None);
    assert!(
        ctx.condition_writes
            .get(&when)
            .expect("writes")
            .contains(&local(&ctx, "x"))
    );
}

#[test]
fn later_when_entries_respect_writes_in_previous_condition_or_guard_by_compiler_version() {
    use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};

    for (compiler, keeps_subject) in [
        (KotlinCompilerVersion::new(2, 1, 20), true),
        (KotlinCompilerVersion::new(2, 2, 0), false),
    ] {
        for (first, guarded) in [
            ("run { x = null; null } -> {}", false),
            ("is C if run { x = null; true } -> {}", true),
        ] {
            let source = format!(
                "class C\nfun f(p: C?) {{ var x = p; when(x) {{ {first}; null -> {{}}; else -> {{}} }} }}"
            );
            let (mut fixture, sf) = TestDb::single_kotlin(&source);
            fixture.seal_workspace();
            let versions = vlie_salsa::LanguageVersions::new(
                fixture.db(),
                Default::default(),
                TargetVersions {
                    kotlin: KotlinVersion::V2_1,
                    kotlin_compiler: Some(compiler),
                    ..Default::default()
                },
            );
            fixture.db_mut().set_language_versions(versions);
            let mut ctx = context(fixture.db(), sf, 1);
            let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
            let Expr::Match {
                scrutinee, arms, ..
            } = &ctx.bwsm.body.exprs[when]
            else {
                panic!("when");
            };
            let subject = *scrutinee;
            let (first, guard) = (arms[0].pat, arms[0].guard);
            let second = arms[1].pat;
            assert_eq!(guard.is_some(), guarded);
            let x = local(&ctx, "x");
            let before = of_entry::<InferenceWalk>(&mut ctx, when, subject, second);
            assert_eq!(before.matched, [(x.clone(), Narrowing::Null)]);
            assert_eq!(before.failed, [(x.clone(), Narrowing::NotNull)]);
            record_writes(&mut ctx, when, first, guard);
            assert!(
                ctx.condition_writes
                    .get(&when)
                    .expect("writes")
                    .contains(&x)
            );
            let after = of_entry::<InferenceWalk>(&mut ctx, when, subject, second);
            assert_eq!(
                after.matched,
                keeps_subject
                    .then_some((x.clone(), Narrowing::Null))
                    .into_iter()
                    .collect::<Vec<_>>(),
                "{compiler:?}: {guarded}"
            );
            assert_eq!(
                after.failed,
                keeps_subject
                    .then_some((x, Narrowing::NotNull))
                    .into_iter()
                    .collect::<Vec<_>>(),
                "{compiler:?}: {guarded}"
            );
        }
    }
}

#[test]
fn null_subject_transfers_the_value_call_contract_on_matched_and_failed_paths() {
    let source = "fun probe(): String? = null\nfun f(x: String?, y: String?) { when(null) { probe() -> {}; else -> {} } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let Pat::Literal(probe) = ctx.bwsm.body.pats[pat] else {
        panic!("value condition");
    };
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        probe,
        CallContractNarrowings {
            on_null: vec![(x.clone(), Narrowing::Null)],
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert_eq!(facts.matched, [(x, Narrowing::Null)]);
    assert_eq!(facts.failed, [(y, Narrowing::NotNull)]);
}

#[test]
fn when_boolean_expression_without_stored_implications_extracts_its_condition() {
    use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;

    for (literal, positive) in [("true", true), ("false", false)] {
        let source = format!("fun f(x: String?) = when(x != null) {{ {literal} -> 1; else -> 2 }}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = ctx.bwsm.body.body_expr.expect("when");
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[id]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        record(
            &mut ctx,
            subject,
            Type::new_primitive(db, PrimitiveType::Boolean),
        );
        let facts = InferenceWalk::with_narrowings_of(
            |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
            || of_entry::<InferenceWalk>(&mut ctx, id, subject, pat),
        );
        let x = local(&ctx, "x");
        let (yes, no) = if positive {
            (facts.matched, facts.failed)
        } else {
            (facts.failed, facts.matched)
        };
        assert_eq!(yes, [(x.clone(), Narrowing::NotNull)]);
        assert_eq!(no, [(x, Narrowing::Null)]);
    }
}

#[test]
fn when_null_condition_transfers_local_implications_and_else_adds_no_facts() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(x: String?, y: String?) = when(x) { null -> 1; else -> 2 }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match { scrutinee, arms, .. } = &ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    let subject = *scrutinee;
    let (null, otherwise) = (arms[0].pat, arms[1].pat);
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let id = binding(&ctx, "x");
    ctx.refinements.record_implications(
        id,
        VariableImplications {
            on_null: vec![(y.clone(), Narrowing::Null)],
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, null);
    assert_eq!(facts.matched, [(y.clone(), Narrowing::Null), (x.clone(), Narrowing::Null)]);
    assert_eq!(facts.failed, [(x, Narrowing::NotNull), (y, Narrowing::NotNull)]);
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, otherwise);
    assert!(facts.matched.is_empty());
    assert!(facts.failed.is_empty());
}
