// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_hir_queries::{BinaryOp, Expr, WhenCase};
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_context::refinements::collect_assigned_targets;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::inference::context_for_function;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::fixture::{binding, context, expr, local, named, record};

#[test]
fn non_saturating_literals_keep_both_type_test_outcomes() {
    for condition in [
        "true && x is C",
        "x is C && true",
        "false || x is C",
        "x is C || false",
    ] {
        let source = format!("class C\nfun f(x: Any?) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let ctx = context(fixture.db(), sf, 1);
        let ty = named(&ctx, "", "C", Nullability::NotNull);
        let id = ctx.bwsm.body.body_expr.expect("condition");
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| Some(ty));
        let x = local(&ctx, "x");
        assert_eq!(yes, [(x.clone(), Narrowing::IsType(ty))], "{condition}");
        assert_eq!(no, [(x, Narrowing::IsNotType(ty))], "{condition}");
    }
}

#[test]
fn saturating_left_literal_does_not_invalidate_facts_with_skipped_rhs_writes() {
    for (literal, op) in [("false", "&&"), ("true", "||")] {
        let source = format!(
            "fun f(p: String?) {{ var x = p; \
             x != null && !({literal} {op} run {{ x = null; true }}) }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let ctx = context(fixture.db(), sf, 0);
        let condition = expr(&ctx, |e| {
            matches!(e, Expr::BinaryOp { op: BinaryOp::And, lhs, .. }
                if matches!(ctx.bwsm.body.exprs[*lhs], Expr::BinaryOp { op: BinaryOp::Ne, .. }))
        });
        let x = local(&ctx, "x");
        assert!(
            collect_assigned_targets(&ctx, condition).contains(&x),
            "{source}"
        );
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
        assert_eq!(yes, [(x, Narrowing::NotNull)], "{source}");
        assert!(no.is_empty(), "{source}");
    }
}

#[test]
fn kotlin_25_type_parameter_equality_requires_a_non_null_bound() {
    for (version, bound, proves) in [
        (KotlinVersion::V2_4, "", true),
        (KotlinVersion::V2_5, "", false),
        (KotlinVersion::V2_5, " : Any", true),
        (KotlinVersion::V2_5, " : Any?", false),
    ] {
        let source = format!(
            "open class Open\nclass Generic<T{bound}> {{ fun f(x: Open?, value: T) = x == value }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.add_kotlin("package kotlin\nopen class Any");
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
        let tree = vlie_item_tree::queries::item_tree(db, sf);
        let func = vlie_hir_queries::file_functions(db, sf)
            .into_iter()
            .find(|func| {
                func.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "f")
            })
            .expect("generic member body");
        let mut ctx = context_for_function(db, sf, func);
        let condition = ctx.bwsm.body.body_expr.expect("comparison");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[condition] else {
            panic!("comparison");
        };
        let generic = named(&ctx, "", "Generic", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = generic.kind(db) else {
            panic!("generic class");
        };
        let parameter = Type::new(
            db,
            TypeKind::TypeParam {
                owner: *owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        record(&mut ctx, rhs, parameter);
        let ty = named(&ctx, "", "Open", Nullability::Nullable);
        record(&mut ctx, lhs, ty);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
        let expected = proves
            .then_some((local(&ctx, "x"), Narrowing::NotNull))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected, "{version:?}, {bound}");
        assert!(no.is_empty(), "{version:?}, {bound}");
    }
}

#[test]
fn null_equality_rhs_write_discards_only_facts_of_reassigned_places() {
    for (operator, equal_when_true) in [("==", true), ("!==", false)] {
        let source = format!(
            "fun probe(a: String?, b: String?): String? = null\n\
             fun f(p: String?, z: String?) {{ var y = p; val x = probe(y, z); \
             x {operator} run {{ y = null; null }} }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let condition = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[condition] else {
            panic!("comparison");
        };
        let null = named(&ctx, "kotlin", "Nothing", Nullability::Nullable);
        record(&mut ctx, rhs, null);
        let x = local(&ctx, "x");
        let y = local(&ctx, "y");
        let z = local(&ctx, "z");
        ctx.refinements.record_implications(
            binding(&ctx, "x"),
            VariableImplications {
                on_null: vec![(y.clone(), Narrowing::Null), (z.clone(), Narrowing::Null)],
                on_not_null: vec![
                    (y.clone(), Narrowing::NotNull),
                    (z.clone(), Narrowing::NotNull),
                ],
                ..Default::default()
            },
        );
        assert_eq!(
            collect_assigned_targets(&ctx, rhs)
                .into_iter()
                .collect::<Vec<_>>(),
            [y]
        );
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
        let (equal, unequal) = if equal_when_true {
            (yes, no)
        } else {
            (no, yes)
        };
        assert_eq!(
            equal,
            [(z.clone(), Narrowing::Null), (x.clone(), Narrowing::Null)],
            "{operator}"
        );
        assert_eq!(
            unequal,
            [(x, Narrowing::NotNull), (z, Narrowing::NotNull)],
            "{operator}"
        );
    }
}

#[test]
fn non_null_equality_rhs_write_discards_reassigned_place_and_its_qualifications() {
    let source = "open class C\nclass Holder(val value: C?)\n\
        fun f(p: Holder?, y: String?, a: C) { var x = p; val saved = x?.value; \
        saved == run { x = null; a } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 2);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::Eq,
                ..
            }
        )
    });
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[condition] else {
        panic!("comparison");
    };
    let nullable = named(&ctx, "", "C", Nullability::Nullable);
    let nonnull = named(&ctx, "", "C", Nullability::NotNull);
    record(&mut ctx, lhs, nullable);
    record(&mut ctx, rhs, nonnull);
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let property = vlie_inference_flow_facts::NarrowTarget::qualified(x.clone(), ["value".into()]);
    ctx.refinements.record_implications(
        binding(&ctx, "saved"),
        VariableImplications {
            on_not_null: vec![
                (x.clone(), Narrowing::NotNull),
                (property, Narrowing::NotNull),
                (y.clone(), Narrowing::NotNull),
            ],
            ..Default::default()
        },
    );
    assert!(collect_assigned_targets(&ctx, rhs).contains(&x));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert_eq!(
        yes,
        [
            (local(&ctx, "saved"), Narrowing::NotNull),
            (y, Narrowing::NotNull)
        ]
    );
    assert!(no.is_empty());
}

#[test]
fn inequality_records_both_polarities_for_a_resolved_singleton_case() {
    for (comparison, equal_when_true, case_rhs) in [
        ("x == Singleton", true, true),
        ("Singleton == x", true, false),
        ("x !== Singleton", false, true),
        ("Singleton != x", false, false),
    ] {
        let source = format!("object Singleton\nfun f(x: Any?) = {comparison}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let id = ctx.bwsm.body.body_expr.expect("comparison");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let case = if case_rhs { rhs } else { lhs };
        let singleton = named(&ctx, "", "Singleton", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = singleton.kind(ctx.db) else {
            panic!("singleton type");
        };
        let owner = *owner;
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert!(
            yes.is_empty() && no.is_empty(),
            "{comparison}: unresolved case"
        );
        ctx.in_progress
            .path_resolutions
            .insert(case, ResolvedName::Type(owner));
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let (equal, unequal) = if equal_when_true {
            (yes, no)
        } else {
            (no, yes)
        };
        assert!(equal.is_empty(), "{comparison}");
        assert_eq!(
            unequal,
            [(
                local(&ctx, "x"),
                Narrowing::NotEqualTo(WhenCase::Class(owner))
            )],
            "{comparison}"
        );
    }
}

#[test]
fn java_boolean_local_reads_ignore_kotlin_implications_and_exclusion_facts() {
    let (mut fixture, sf) =
        TestDb::single_java("class C { boolean f(boolean b, Object x) { return b == true; } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::Eq,
                ..
            }
        )
    });
    let b = binding(&ctx, "b");
    let x = local(&ctx, "x");
    ctx.refinements.record_implications(
        b,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            on_false: vec![(x, Narrowing::Null)],
            ..Default::default()
        },
    );
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert_eq!(yes, [(local(&ctx, "b"), Narrowing::NotNull)]);
    assert!(no.is_empty());
}

#[test]
fn boolean_literal_equality_filters_writes_in_subject_contract_facts() {
    let source = "fun f(p: String?, y: String?) { var x = p; \
        run { x = null; true } == true }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::Eq,
                ..
            }
        )
    });
    let Expr::BinaryOp { lhs, .. } = ctx.bwsm.body.exprs[condition] else {
        panic!("comparison");
    };
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        lhs,
        CallContractNarrowings {
            on_not_null: vec![
                (x.clone(), Narrowing::NotNull),
                (y.clone(), Narrowing::NotNull),
            ],
            ..Default::default()
        },
    );
    assert!(collect_assigned_targets(&ctx, lhs).contains(&x));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert_eq!(yes, [(y, Narrowing::NotNull)]);
    assert!(no.is_empty());
}

#[test]
fn enum_case_exclusion_is_not_recorded_on_a_place_the_rhs_reassigns() {
    // The field's declared enum member remains known during recovery of
    // an invalid qualifier. The receiver's writes still happen before the
    // comparison is decided.
    let source = "enum class Choice { A, B }\n\
        fun f(p: Choice?) { var x = p; x != run { x = null; Choice.A }.A }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::Ne,
                ..
            }
        )
    });
    let Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[condition] else {
        panic!("comparison");
    };
    assert!(matches!(ctx.bwsm.body.exprs[rhs], Expr::FieldAccess { .. }));
    let ty = named(&ctx, "", "Choice", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = ty.kind(ctx.db) else {
        panic!("enum type");
    };
    let owner = *owner;
    let decl = ctx.type_decl(owner);
    let member_index = decl
        .members(ctx.db)
        .iter()
        .find(|member| member.name.as_str() == "A")
        .expect("enum entry")
        .member_index;
    ctx.in_progress
        .field_resolutions
        .insert(rhs, Some((owner, member_index)));
    let x = local(&ctx, "x");
    let case = WhenCase::Enum(vlie_hir_queries::MemberId::new(owner, member_index));
    assert_eq!(
        vlie_inference_context::when_case::case_in_progress(&ctx, rhs),
        Some(case)
    );
    assert!(collect_assigned_targets(&ctx, rhs).contains(&x));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert!(
        yes.is_empty(),
        "the enum exclusion would apply to the old value of x"
    );
    assert!(no.is_empty());
}

#[test]
fn recovered_missing_right_operand_leaves_a_balanced_condition_result() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: String?) = x != null &&");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), sf, 0);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::And,
                ..
            }
        )
    });
    let Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[condition] else {
        panic!("conjunction");
    };
    assert!(matches!(ctx.bwsm.body.exprs[rhs], Expr::Missing));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert_eq!(yes, [(local(&ctx, "x"), Narrowing::NotNull)]);
    assert!(no.is_empty());
}

#[test]
fn non_saturating_literals_keep_writes_from_the_operand_that_runs() {
    for inner in [
        "true && run { x = null; true }",
        "run { x = null; true } && true",
        "false || run { x = null; true }",
        "run { x = null; true } || false",
    ] {
        let source =
            format!("fun f(p: String?, y: String?) {{ var x = p; x != null && ({inner}) }}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let condition = expr(&ctx, |e| {
            matches!(e, Expr::BinaryOp { op: BinaryOp::And, lhs, .. }
                if matches!(ctx.bwsm.body.exprs[*lhs], Expr::BinaryOp { op: BinaryOp::Ne, .. }))
        });
        let call = expr(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "run"),
        );
        let x = local(&ctx, "x");
        let y = local(&ctx, "y");
        ctx.call_contract_narrowings.insert(
            call,
            CallContractNarrowings {
                on_true: vec![(y.clone(), Narrowing::NotNull)],
                ..Default::default()
            },
        );
        assert!(collect_assigned_targets(&ctx, call).contains(&x), "{inner}");
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
        assert_eq!(yes, [(y, Narrowing::NotNull)], "{inner}");
        assert!(no.is_empty(), "{inner}");
    }
}

#[test]
fn disjunction_write_drops_stale_left_facts_from_the_evaluated_right_path() {
    let source = "fun f(p: String?, y: String?) { var x = p; \
        x != null || run { x = null; y != null } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::Or,
                ..
            }
        )
    });
    let Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[condition] else {
        panic!("disjunction");
    };
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    ctx.call_contract_narrowings.insert(
        rhs,
        CallContractNarrowings {
            on_true: vec![(y.clone(), Narrowing::NotNull)],
            on_false: vec![(y.clone(), Narrowing::Null)],
            ..Default::default()
        },
    );
    assert!(collect_assigned_targets(&ctx, rhs).contains(&x));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert!(yes.is_empty());
    assert_eq!(no, [(y, Narrowing::Null)]);
}

#[test]
fn java_non_literal_reference_comparison_never_uses_kotlin_nullability_proofs() {
    let (mut fixture, sf) =
        TestDb::single_java("class C { boolean f(C x, C y) { return x == y; } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let condition = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: BinaryOp::Eq,
                ..
            }
        )
    });
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[condition] else {
        panic!("comparison");
    };
    let nullable = named(&ctx, "", "C", Nullability::Nullable);
    let nonnull = named(&ctx, "", "C", Nullability::NotNull);
    record(&mut ctx, lhs, nullable);
    record(&mut ctx, rhs, nonnull);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert!(yes.is_empty());
    assert!(no.is_empty());
}

#[test]
fn non_boolean_elvis_fallback_does_not_forward_boolean_implications() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(b: Boolean?, x: String?) = b ?: 1");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let condition = ctx.bwsm.body.body_expr.expect("elvis");
    assert!(matches!(ctx.bwsm.body.exprs[condition], Expr::Elvis { .. }));
    let b = binding(&ctx, "b");
    let x = local(&ctx, "x");
    ctx.refinements.record_implications(
        b,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            on_false: vec![(x, Narrowing::Null)],
            ..Default::default()
        },
    );
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
    assert!(yes.is_empty());
    assert!(no.is_empty());
}

#[test]
fn equality_retires_old_value_facts_but_narrows_reads_after_the_write() {
    for (value, null_value) in [("null", true), ("other", false)] {
        for read_first in [true, false] {
            let writing_operand = format!("run {{ x = null; {value} }}");
            let operands = if read_first {
                format!("x == {writing_operand}")
            } else {
                format!("{writing_operand} == x")
            };
            let source =
                format!("open class C\nfun f(p: C?, other: C) {{ var x = p; {operands} }}");
            let (mut fixture, sf) = TestDb::single_kotlin(&source);
            fixture.seal_workspace();
            let mut ctx = context(fixture.db(), sf, 1);
            let condition = expr(&ctx, |e| {
                matches!(
                    e,
                    Expr::BinaryOp {
                        op: BinaryOp::Eq,
                        ..
                    }
                )
            });
            let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[condition] else {
                panic!("comparison");
            };
            let (read, write) = if read_first { (lhs, rhs) } else { (rhs, lhs) };
            let nullable = named(&ctx, "", "C", Nullability::Nullable);
            let wrote = if null_value {
                named(&ctx, "kotlin", "Nothing", Nullability::Nullable)
            } else {
                named(&ctx, "", "C", Nullability::NotNull)
            };
            record(&mut ctx, read, nullable);
            record(&mut ctx, write, wrote);
            let x = local(&ctx, "x");
            assert!(
                collect_assigned_targets(&ctx, write).contains(&x),
                "{operands}"
            );
            let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
            let expected = if read_first {
                (vec![], vec![])
            } else if null_value {
                (
                    vec![(x.clone(), Narrowing::Null)],
                    vec![(x, Narrowing::NotNull)],
                )
            } else {
                (vec![(x, Narrowing::NotNull)], vec![])
            };
            assert_eq!((yes, no), expected, "{operands}");
        }
    }
}

#[test]
fn residual_null_comparison_transfers_call_contracts_and_filters_rhs_writes() {
    for (right, writes) in [("null", false), ("run { x = null; null }", true)] {
        let source = format!("fun probe(): String? = null\nfun f(p: String?, y: String?) {{ var x = p; probe() == {right} }}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let condition = expr(&ctx, |e| matches!(e, Expr::BinaryOp { op: BinaryOp::Eq, .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[condition] else {
            panic!("comparison");
        };
        let null = named(&ctx, "kotlin", "Nothing", Nullability::Nullable);
        record(&mut ctx, rhs, null);
        let x = local(&ctx, "x");
        let y = local(&ctx, "y");
        ctx.call_contract_narrowings.insert(lhs, CallContractNarrowings {
            on_null: vec![(x.clone(), Narrowing::Null), (y.clone(), Narrowing::Null)],
            on_not_null: vec![(x.clone(), Narrowing::NotNull), (y.clone(), Narrowing::NotNull)],
            ..Default::default()
        });
        assert_eq!(collect_assigned_targets(&ctx, rhs).contains(&x), writes);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| None);
        let expected = |is_null| {
            let fact = if is_null {
                Narrowing::Null
            } else {
                Narrowing::NotNull
            };
            let mut facts = Vec::new();
            if !writes {
                facts.push((x.clone(), fact.clone()));
            }
            facts.push((y.clone(), fact));
            facts
        };
        assert_eq!(yes, expected(true), "{right}");
        assert_eq!(no, expected(false), "{right}");
    }
}

#[test]
fn residual_two_literal_comparison_produces_no_place_facts() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f() = 1 == 2");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), sf, 0);
    let id = ctx.bwsm.body.body_expr.expect("comparison");
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty());
    assert!(no.is_empty());
}

#[test]
fn residual_non_place_type_check_transfers_only_successful_result_implications() {
    for (operator, negated) in [("is", false), ("!is", true)] {
        let source = format!("class C\nfun probe(): Any? = null\nfun f(x: Any?) = probe() {operator} C");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 2);
        let condition = ctx.bwsm.body.body_expr.expect("type check");
        let Expr::TypeCheck { expr: operand, .. } = ctx.bwsm.body.exprs[condition] else {
            panic!("type check");
        };
        let x = local(&ctx, "x");
        let class = named(&ctx, "", "C", Nullability::NotNull);
        ctx.call_contract_narrowings.insert(operand, CallContractNarrowings {
            on_not_null: vec![(x.clone(), Narrowing::NotNull)],
            ..Default::default()
        });
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, condition, |_| Some(class));
        let (success, failure) = if negated { (no, yes) } else { (yes, no) };
        assert_eq!(success, [(x, Narrowing::NotNull)], "{operator}");
        assert!(failure.is_empty(), "{operator}");
    }
}
