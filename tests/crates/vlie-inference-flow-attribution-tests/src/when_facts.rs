// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, Pat, TypeRefSource, WhenCase};
use vlie_inference_context::context::{CallContractNarrowings, UnstableSmartcast};
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_attribution::when_facts::{of_entry, record_writes};
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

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
            "fun f(b: Boolean?, x: String?, y: String?) {{ \
             when(b) {{ {condition} -> {{}}; else -> {{}} }} }}"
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
        let y = local(&ctx, "y");
        ctx.call_contract_narrowings.insert(
            subject,
            CallContractNarrowings {
                on_true: vec![(y.clone(), Narrowing::NotNull)],
                on_false: vec![(y.clone(), Narrowing::Null)],
                ..CallContractNarrowings::default()
            },
        );
        let (contract_match, contract_fail) = if expected {
            ((y.clone(), Narrowing::NotNull), (y, Narrowing::Null))
        } else {
            ((y.clone(), Narrowing::Null), (y, Narrowing::NotNull))
        };
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert!(facts.matched.contains(&matches), "{condition}");
        assert!(facts.failed.contains(&fails), "{condition}");
        assert!(facts.matched.contains(&contract_match), "{condition}");
        assert!(facts.failed.contains(&contract_fail), "{condition}");
        record(&mut ctx, subject, bool_nullable);
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert!(facts.matched.contains(&contract_match), "{condition}");
        assert!(!facts.failed.contains(&contract_fail), "{condition}");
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
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: String?, y: String?) = when(x) { null -> 1; else -> 2 }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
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
    assert_eq!(
        facts.matched,
        [(y.clone(), Narrowing::Null), (x.clone(), Narrowing::Null)]
    );
    assert_eq!(
        facts.failed,
        [(x, Narrowing::NotNull), (y, Narrowing::NotNull)]
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, otherwise);
    assert!(facts.matched.is_empty());
    assert!(facts.failed.is_empty());
}

#[test]
fn non_null_subject_narrows_nullable_value_even_without_equal_type_facts() {
    for (subject_text, setup, item, name) in
        [("1", "", 0, "Int"), ("a", "open class Open\n", 1, "Open")]
    {
        let source = if item == 0 {
            "fun f(x: Int?) = when(1) { x -> 1; else -> 2 }".to_owned()
        } else {
            format!("{setup}fun f(a: Open, x: Open?) = when(a) {{ x -> 1; else -> 2 }}")
        };
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, item);
        let when = ctx.bwsm.body.body_expr.expect("when");
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[when]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        let Pat::Literal(value) = ctx.bwsm.body.pats[pat] else {
            panic!("value");
        };
        let package = if item == 0 { "kotlin" } else { "" };
        let nullable = named(&ctx, package, name, Nullability::Nullable);
        let nonnull = named(&ctx, package, name, Nullability::NotNull);
        record(&mut ctx, subject, nonnull);
        record(&mut ctx, value, nullable);
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert_eq!(
            facts.matched,
            [(local(&ctx, "x"), Narrowing::NotNull)],
            "{subject_text}"
        );
        assert!(facts.failed.is_empty(), "{subject_text}");
    }
}

#[test]
fn when_membership_test_and_subjectless_else_supply_no_equality_facts() {
    for source in [
        "fun f(x: Int?) = when(x) { in 1..4 -> 1; else -> 2 }",
        "fun f(x: Int?) = when { else -> 2 }",
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let when = ctx.bwsm.body.body_expr.expect("when");
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[when]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        assert!(facts.matched.is_empty(), "{source}");
        assert!(facts.failed.is_empty(), "{source}");
    }
}

#[test]
fn when_comparison_uses_unstable_operand_declared_type_before_extracting_facts() {
    let source = "open class Open\nclass C(var p: Open?)\n\
        fun f(x: Open?, c: C) = when(x) { c.p -> 1; else -> 2 }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let Pat::Literal(value) = ctx.bwsm.body.pats[pat] else {
        panic!("value");
    };
    let declared = named(&ctx, "", "Open", Nullability::Nullable);
    record(&mut ctx, subject, declared);
    record(
        &mut ctx,
        value,
        declared.with_top_nullability(db, Nullability::NotNull),
    );
    ctx.in_progress.unstable_smartcasts.insert(
        value,
        UnstableSmartcast {
            declared,
            report: Diagnostic::with_args(
                DiagnosticKind::KMutablePropertySmartcastImpossible,
                ctx.expr_diagnostic_range(value),
                ["Open".into(), "p".into()],
            ),
        },
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert!(facts.matched.is_empty());
    assert!(facts.failed.is_empty());
    assert_eq!(ctx.expr_ty(value), InferTy::Resolved(declared));
    assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&value));
}

#[test]
fn nullable_type_test_and_non_place_subject_do_not_prove_non_null_source() {
    for (subject_text, is_place) in [("x", true), ("make()", false)] {
        let source = format!(
            "class C\nfun make(): Any? = null\n\
             fun f(x: Any?) = when({subject_text}) {{ is C? -> 1; else -> 2 }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 2);
        let when = ctx.bwsm.body.body_expr.expect("when");
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[when]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        let c = named(&ctx, "", "C", Nullability::Nullable);
        let any = named(&ctx, "kotlin", "Any", Nullability::Nullable);
        record(&mut ctx, subject, any);
        ctx.in_progress
            .type_ref_resolutions
            .insert(TypeRefSource::Pattern { pat }, c);
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        let expected = is_place
            .then_some((local(&ctx, "x"), Narrowing::IsType(c)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(facts.matched, expected, "{subject_text}");
        let expected = is_place
            .then_some((local(&ctx, "x"), Narrowing::IsNotType(c)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(facts.failed, expected, "{subject_text}");
    }
}

#[test]
fn subjectful_or_condition_write_clears_previous_failure_and_matching_subject_facts() {
    let source = "fun f(p: String?) { var x = p; \
        when(x) { null, run { x = null; \"a\" } -> 1; else -> 2 } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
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
    let Pat::Or(conditions) = &ctx.bwsm.body.pats[pat] else {
        panic!("alternative");
    };
    let first = conditions[0];
    let Pat::Literal(second) = ctx.bwsm.body.pats[conditions[1]] else {
        panic!("value");
    };
    let nullable = named(&ctx, "kotlin", "String", Nullability::Nullable);
    record(&mut ctx, subject, nullable);
    record(
        &mut ctx,
        second,
        nullable.with_top_nullability(db, Nullability::NotNull),
    );
    let x = local(&ctx, "x");
    let before = of_entry::<InferenceWalk>(&mut ctx, when, subject, first);
    assert_eq!(before.failed, [(x, Narrowing::NotNull)]);
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert!(facts.matched.is_empty());
    assert!(facts.failed.is_empty());
}

#[test]
fn null_condition_on_call_transfers_matching_and_failed_contract_outcomes() {
    let source = "fun probe(): String? = null\n\
        fun f(x: String?, y: String?) = when(probe()) { null -> 1; else -> 2 }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        subject,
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
fn equality_condition_transfers_final_subject_type_to_value() {
    let source = "class C\nfun f(c: C, value: Any) = when(c) { value -> 1; else -> 2 }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.add_kotlin("package kotlin\nopen class Any");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let Pat::Literal(value) = ctx.bwsm.body.pats[pat] else {
        panic!("condition");
    };
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
    record(&mut ctx, subject, class);
    record(&mut ctx, value, any);
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert_eq!(
        facts.matched,
        [(local(&ctx, "value"), Narrowing::IsType(class))]
    );
    assert!(facts.failed.is_empty());
}

#[test]
fn null_subject_transfers_local_value_implications_on_both_paths() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: String?, y: String?) = when(null) { x -> 1; else -> 2 }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let x_binding = binding(&ctx, "x");
    ctx.refinements.record_implications(
        x_binding,
        VariableImplications {
            on_null: vec![(y.clone(), Narrowing::Null)],
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            ..Default::default()
        },
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert_eq!(
        facts.matched,
        [(y.clone(), Narrowing::Null), (x.clone(), Narrowing::Null)]
    );
    assert_eq!(
        facts.failed,
        [(x, Narrowing::NotNull), (y, Narrowing::NotNull)]
    );
}

#[test]
fn previous_entry_write_does_not_inhibit_refining_a_freshly_read_condition_value() {
    let source = "fun f(p: String?) { var x = p; when(null) { \
        run { x = null; \"a\" } -> 1; x -> 2; else -> 3 } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let (first, second) = (arms[0].pat, arms[1].pat);
    let x = local(&ctx, "x");
    record_writes(&mut ctx, when, first, None);
    assert!(
        ctx.condition_writes
            .get(&when)
            .expect("first condition write")
            .contains(&x)
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, second);
    assert_eq!(facts.matched, [(x.clone(), Narrowing::Null)]);
    assert_eq!(facts.failed, [(x, Narrowing::NotNull)]);
}

#[test]
fn subjectless_alternative_write_retires_earlier_failed_facts_only_for_written_places() {
    let source = "fun f(p: String?, y: String?) { var x = p; when { \
        x == null || y == null, run { x = null; false } -> 1; else -> 2 } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let Pat::Or(conditions) = &ctx.bwsm.body.pats[pat] else {
        panic!("alternative");
    };
    let first = conditions[0];
    let facts = InferenceWalk::with_narrowings_of(
        |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
        || of_entry::<InferenceWalk>(&mut ctx, when, subject, first),
    );
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    assert!(facts.matched.is_empty());
    assert_eq!(
        facts.failed,
        [
            (x.clone(), Narrowing::NotNull),
            (y.clone(), Narrowing::NotNull)
        ]
    );
    let facts = InferenceWalk::with_narrowings_of(
        |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
        || of_entry::<InferenceWalk>(&mut ctx, when, subject, pat),
    );
    assert!(facts.matched.is_empty());
    assert_eq!(facts.failed, [(y, Narrowing::NotNull)]);
}

#[test]
fn unrecorded_when_type_test_resolves_written_type_and_retains_null_implications() {
    for (condition, negated) in [("is C", false), ("!is C", true)] {
        let source =
            format!("class C\nfun f(x: Any?, y: Any?) = when(x) {{ {condition} -> 1; else -> 2 }}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let when = ctx.bwsm.body.body_expr.expect("when");
        let Expr::Match {
            scrutinee, arms, ..
        } = &ctx.bwsm.body.exprs[when]
        else {
            panic!("when");
        };
        let subject = *scrutinee;
        let pat = arms[0].pat;
        let any = named(&ctx, "kotlin", "Any", Nullability::Nullable);
        record(&mut ctx, subject, any);
        let class = named(&ctx, "", "C", Nullability::NotNull);
        let x = local(&ctx, "x");
        let y = local(&ctx, "y");
        let x_binding = binding(&ctx, "x");
        ctx.refinements.record_implications(
            x_binding,
            VariableImplications {
                on_not_null: vec![(y.clone(), Narrowing::NotNull)],
                ..Default::default()
            },
        );
        assert!(
            !ctx.in_progress
                .type_ref_resolutions
                .contains_key(&TypeRefSource::Pattern { pat })
        );
        let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
        let (success, failure) = if negated {
            (facts.failed, facts.matched)
        } else {
            (facts.matched, facts.failed)
        };
        assert_eq!(
            success,
            [
                (x.clone(), Narrowing::IsType(class)),
                (x.clone(), Narrowing::NotNull),
                (y, Narrowing::NotNull)
            ],
            "{condition}"
        );
        assert_eq!(failure, [(x, Narrowing::IsNotType(class))], "{condition}");
    }
}

#[test]
fn matching_non_null_value_proves_subject_contract_without_a_subject_place() {
    let source = "fun probe(): String? = null\n\
        fun f(x: String?) = when(probe()) { \"yes\" -> 1; else -> 2 }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match {
        scrutinee, arms, ..
    } = &ctx.bwsm.body.exprs[when]
    else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let x = local(&ctx, "x");
    ctx.call_contract_narrowings.insert(
        subject,
        CallContractNarrowings {
            on_not_null: vec![(x.clone(), Narrowing::NotNull)],
            on_null: vec![(x.clone(), Narrowing::Null)],
            ..Default::default()
        },
    );
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert_eq!(facts.matched, [(x, Narrowing::NotNull)]);
    assert!(facts.failed.is_empty());
}

#[test]
fn residual_later_alternative_of_same_entry_cannot_refine_written_subject() {
    let source = "fun f(p: String?) { var x = p; when(x) { run { x = null; \"a\" }, null -> 1; else -> 2 } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let versions = vlie_salsa::LanguageVersions::new(fixture.db(), Default::default(), TargetVersions { kotlin_compiler: Some(KotlinCompilerVersion::new(2, 4, 0)), ..Default::default() });
    fixture.db_mut().set_language_versions(versions);
    let mut ctx = context(fixture.db(), sf, 0);
    let when = expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let Expr::Match { scrutinee, arms, .. } = &ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let Pat::Or(conditions) = &ctx.bwsm.body.pats[pat] else {
        panic!("alternatives");
    };
    let first = conditions[0];
    let second = conditions[1];
    let Pat::Literal(value) = ctx.bwsm.body.pats[first] else {
        panic!("value");
    };
    let string = named(&ctx, "kotlin", "String", Nullability::NotNull);
    let nullable = string.or_null(ctx.db);
    record(&mut ctx, subject, nullable);
    record(&mut ctx, value, string);
    let x = local(&ctx, "x");
    let alone = of_entry::<InferenceWalk>(&mut ctx, when, subject, second);
    assert_eq!(alone.matched, [(x.clone(), Narrowing::Null)]);
    assert_eq!(alone.failed, [(x, Narrowing::NotNull)]);
    let combined = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert!(combined.matched.is_empty());
    assert!(combined.failed.is_empty());
}

#[test]
fn residual_nullable_boolean_fallback_does_not_prove_opposite_outcome() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: String?, b: Boolean?) = when(b) { false -> 1; else -> 2 }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match { scrutinee, arms, .. } = &ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let boolean = named(&ctx, "kotlin", "Boolean", Nullability::Nullable);
    record(&mut ctx, subject, boolean);
    assert!(ctx.refinements.implications_for(&local(&ctx, "b")).is_none());
    let facts = InferenceWalk::with_narrowings_of(
        |ctx, _| (vec![(local(ctx, "x"), Narrowing::NotNull)], vec![(local(ctx, "x"), Narrowing::Null)]),
        || of_entry::<InferenceWalk>(&mut ctx, when, subject, pat),
    );
    assert!(facts.matched.contains(&(local(&ctx, "x"), Narrowing::Null)));
    assert!(!facts.failed.iter().any(|(place, _)| *place == local(&ctx, "x")));
    assert!(facts.matched.contains(&(local(&ctx, "b"), Narrowing::NotNull)));
    assert!(facts.failed.contains(&(local(&ctx, "b"), Narrowing::NotEqualTo(WhenCase::Boolean(false)))));
}

#[test]
fn residual_non_boolean_condition_does_not_transfer_stored_boolean_implications() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(b: Any?, x: String?) = when(b) { \"text\" -> 1; else -> 2 }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let when = ctx.bwsm.body.body_expr.expect("when");
    let Expr::Match { scrutinee, arms, .. } = &ctx.bwsm.body.exprs[when] else {
        panic!("when");
    };
    let subject = *scrutinee;
    let pat = arms[0].pat;
    let b = binding(&ctx, "b");
    let x = local(&ctx, "x");
    ctx.refinements.record_implications(b, VariableImplications {
        on_true: vec![(x.clone(), Narrowing::NotNull)],
        on_false: vec![(x.clone(), Narrowing::Null)],
        ..Default::default()
    });
    let facts = of_entry::<InferenceWalk>(&mut ctx, when, subject, pat);
    assert!(facts.matched.contains(&(local(&ctx, "b"), Narrowing::NotNull)));
    assert!(facts.matched.iter().chain(&facts.failed).all(|(place, _)| *place != x));
}
