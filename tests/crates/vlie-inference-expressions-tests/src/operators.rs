// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Arithmetic, comparison, indexing, assignment and operator attribution.

use super::support::{call, class, class_id, expr, int_literal, java, kinds, kt};
use rowan::{TextRange, TextSize};
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{BinaryOp, Expr, FunctionLoc};
use vlie_inference_context::context::Expected;
use vlie_inference_context::{InferenceContext, Step};
use vlie_inference_expressions as expressions;
use vlie_inference_type_attribution::operator_lookup_result::Miss;
use vlie_salsa::TestDb;
use vlie_test_mocks::inference::{PretypedWalk, body_context};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

#[test]
fn assignment_names_pair_every_arithmetic_convention() {
    for (symbol, assign_name, value_name) in [
        ("+=", "plusAssign", "plus"),
        ("-=", "minusAssign", "minus"),
        ("*=", "timesAssign", "times"),
        ("/=", "divAssign", "div"),
        ("%=", "remAssign", "rem"),
    ] {
        for (name, body, expected) in [
            (
                assign_name,
                "{}",
                vlie_hir_queries::CompoundAssignOperator::Assign,
            ),
            (
                value_name,
                ": C = this",
                vlie_hir_queries::CompoundAssignOperator::Value,
            ),
        ] {
            let source = format!(
                "fun f(y: C) {{ var x = y; x {symbol} y }}; class C {{ operator fun {name}(value: C) {body} }}"
            );
            kt(&source, |mut ctx| {
                let id = expr(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
                let Expr::CompoundAssign { target, value, op } = ctx.bwsm.body.exprs[id] else {
                    panic!("compound assignment")
                };
                let ty = class(&ctx, "", "C");
                ctx.in_progress.record_expr(target, InferTy::Resolved(ty));
                ctx.in_progress.record_expr(value, InferTy::Resolved(ty));
                expressions::assign_operator::record_kotlin_compound_assignment::<PretypedWalk>(
                    &mut ctx, id, target, value, op, false,
                );
                assert_eq!(ctx.compound_assign_operators.get(&id), Some(&expected));
                let (owner, member) = ctx.operator_resolutions[&id];
                assert_eq!(owner, class_id(&ctx, "", "C"));
                assert_eq!(
                    ctx.type_decl(owner)
                        .member(ctx.db, member)
                        .expect("operator")
                        .name
                        .as_str(),
                    name
                );
            });
        }
    }
}

#[test]
fn assignment_names_exclude_non_arithmetic_operators() {
    kt("fun f() { var x = 1; x += 2 }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
        let Expr::CompoundAssign { target, value, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("compound assignment")
        };
        let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        ctx.in_progress.record_expr(target, int.clone());
        ctx.in_progress.record_expr(value, int);
        for op in [
            BinaryOp::And,
            BinaryOp::Or,
            BinaryOp::BitAnd,
            BinaryOp::BitOr,
            BinaryOp::Xor,
            BinaryOp::Shl,
            BinaryOp::Shr,
            BinaryOp::UShr,
            BinaryOp::Eq,
            BinaryOp::Ne,
            BinaryOp::RefEq,
            BinaryOp::RefNe,
            BinaryOp::Lt,
            BinaryOp::Gt,
            BinaryOp::Le,
            BinaryOp::Ge,
            BinaryOp::In,
            BinaryOp::NotIn,
        ] {
            assert!(
                expressions::assign_operator::record_kotlin_compound_assignment::<PretypedWalk>(
                    &mut ctx, id, target, value, op, false
                )
                .is_none()
            );
            assert!(!ctx.compound_assign_operators.contains_key(&id));
            assert!(ctx.in_progress.diagnostics.is_empty());
        }
    });
}

#[test]
fn unknown_compound_assignment_removes_stale_operator_selection() {
    kt("fun f() { var x = 1; x += 2 }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
        let Expr::CompoundAssign { target, value, op } = ctx.bwsm.body.exprs[id] else {
            panic!("compound assignment")
        };
        ctx.compound_assign_operators
            .insert(id, vlie_hir_queries::CompoundAssignOperator::Assign);
        assert!(
            expressions::assign_operator::record_kotlin_compound_assignment::<PretypedWalk>(
                &mut ctx, id, target, value, op, false
            )
            .is_none()
        );
        assert!(!ctx.compound_assign_operators.contains_key(&id));
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn java_index_returns_array_element_and_rejects_scalar() {
    java("class C { int f(int[] a) { return a[0]; } }", |mut ctx| {
        let access = expr(&ctx, |e| matches!(e, Expr::Index { .. }));
        let Expr::Index { base, index } = ctx.bwsm.body.exprs[access] else {
            panic!("index")
        };
        let element = Type::new_primitive(ctx.db, PrimitiveType::Int);
        let array = Type::new(ctx.db, TypeKind::Array(element), Nullability::NotNull);
        ctx.in_progress.record_expr(base, InferTy::Resolved(array));
        assert_eq!(
            expressions::expression_lookup::infer_index::<PretypedWalk>(
                &mut ctx, access, base, index
            ),
            InferTy::Resolved(element)
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        ctx.in_progress
            .record_expr(base, InferTy::Resolved(element));
        assert_eq!(
            expressions::expression_lookup::infer_index::<PretypedWalk>(
                &mut ctx, access, base, index
            ),
            ctx.error_ty()
        );
        assert_eq!(kinds(&ctx), vec![DiagnosticKind::ArrayRequired]);
    });
}

#[test]
fn java_index_on_poison_type_stays_silent() {
    java("class C { int f(int[] a) { return a[0]; } }", |mut ctx| {
        let access = expr(&ctx, |e| matches!(e, Expr::Index { .. }));
        let Expr::Index { base, index } = ctx.bwsm.body.exprs[access] else {
            panic!("index")
        };
        assert_eq!(
            expressions::expression_lookup::infer_index::<PretypedWalk>(
                &mut ctx, access, base, index
            ),
            ctx.error_ty()
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn indexed_write_rejects_non_index_target() {
    kt("fun f() = 1", |ctx| {
        let id = int_literal(&ctx, 1);
        assert!(
            expressions::operator_attribution::IndexedWrite::of(&ctx, id, id, InferTy::IntLiteral)
                .is_none()
        );
    });
}

fn record_comparison(ctx: &mut InferenceContext<'_>, operator: BinaryOp) {
    let id = expr(
        ctx,
        |e| matches!(e, Expr::BinaryOp { op, .. } if *op == operator),
    );
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison")
    };
    let ty = class(ctx, "", "C");
    ctx.in_progress.record_expr(lhs, InferTy::Resolved(ty));
    ctx.in_progress.record_expr(rhs, InferTy::Resolved(ty));
    expressions::statement_attribution::post_binary_op::<PretypedWalk>(
        ctx,
        &mut Vec::new(),
        id,
        lhs,
        rhs,
        operator,
    );
    assert!(ctx.operator_resolutions.contains_key(&id));
}

#[test]
fn compare_to_returns_int_or_reports_the_operator() {
    for (operator, symbol) in [(BinaryOp::Lt, "<"), (BinaryOp::Ge, ">=")] {
        for (result, expected) in [
            ("Int", vec![]),
            ("Unknown", vec![]),
            (
                "Boolean",
                vec![DiagnosticKind::KCompareToOperatorReturnsInt],
            ),
        ] {
            let source = format!(
                "fun f(a: C, b: C) = a {symbol} b; class C {{ operator fun compareTo(x: C): {result} = TODO() }}"
            );
            kt(&source, |mut ctx| {
                record_comparison(&mut ctx, operator);
                assert_eq!(kinds(&ctx), expected);
                if result == "Boolean" {
                    let start = TextSize::try_from(source.find(symbol).unwrap()).unwrap();
                    let expected_range = TextRange::at(start, TextSize::of(symbol));
                    assert_eq!(ctx.in_progress.diagnostics[0].range, expected_range);
                }
            });
        }
    }
}

#[test]
fn compare_to_java_non_int_reports_missing_modifier_too() {
    let mut fixture = TestDb::new();
    fixture.add_java("public class C { public boolean compareTo(C x) { return false; } }");
    let (_, file) = fixture.add_kotlin("fun f(a: C, b: C) = a < b");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = body_context(
        db,
        FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0),
    );
    record_comparison(&mut ctx, BinaryOp::Lt);
    assert_eq!(
        kinds(&ctx),
        vec![
            DiagnosticKind::KCompareToOperatorReturnsInt,
            DiagnosticKind::KOperatorModifierRequired
        ]
    );
}

#[test]
fn operator_selection_unknown_receiver_does_not_guess_overload() {
    use expressions::operator_overload_selection::{Selection, select};
    kt("fun f() = 1 + 2", |ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let lhs = int_literal(&ctx, 1);
        let call = call(id, "plus");
        let receiver = ctx.error_ty();
        assert!(matches!(
            select::<PretypedWalk>(&ctx, &call, lhs, &receiver),
            Selection::Unknown
        ));
    });
}

#[test]
fn operator_report_distinguishes_unknown_ambiguous_and_empty_range() {
    use expressions::operator_overload_selection::Selection;
    use expressions::operator_report::{Reported, report};
    kt("fun f() = 1 + 2", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let receiver = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        let range = TextRange::new(TextSize::from(1), TextSize::from(2));
        let call = call(id, "plus");
        report::<PretypedWalk>(
            &mut ctx,
            &call,
            &receiver,
            &Selection::Unknown,
            Reported::at(range),
        );
        report::<PretypedWalk>(
            &mut ctx,
            &call,
            &receiver,
            &Selection::Ambiguous,
            Reported::at(TextRange::default()),
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        report::<PretypedWalk>(
            &mut ctx,
            &call,
            &receiver,
            &Selection::Ambiguous,
            Reported::at(range),
        );
        assert_eq!(
            kinds(&ctx),
            vec![DiagnosticKind::KOverloadResolutionAmbiguity]
        );
        assert_eq!(ctx.in_progress.diagnostics[0].range, range);
    });
}

#[test]
fn operator_report_ignores_absent_member_when_receiver_is_poisoned() {
    use expressions::operator_overload_selection::Selection;
    use expressions::operator_report::{Reported, report};
    kt("fun f() = 1 + 2", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let receiver = ctx.error_ty();
        let range = TextRange::new(TextSize::from(1), TextSize::from(2));
        report::<PretypedWalk>(
            &mut ctx,
            &call(id, "plus"),
            &receiver,
            &Selection::Absent(Miss::NotOperator),
            Reported::at(range),
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn contains_callback_schedules_left_operand_against_right_receiver() {
    use vlie_test_mocks::inference::{WalkScript, with_walk_script};
    for (symbol, operator) in [("in", BinaryOp::In), ("!in", BinaryOp::NotIn)] {
        let source = format!(
            "fun f(c: C) = ({{ x -> x }}) {symbol} c; class C {{ operator fun contains(callback: (C) -> C): Boolean = true }}"
        );
        kt(&source, |mut ctx| {
            let id = expr(
                &ctx,
                |e| matches!(e, Expr::BinaryOp { op, .. } if *op == operator),
            );
            let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
                panic!("contains operator")
            };
            assert!(matches!(ctx.bwsm.body.exprs[lhs], Expr::Lambda { .. }));
            let c = class(&ctx, "", "C");
            ctx.in_progress.record_expr(rhs, InferTy::Resolved(c));
            let mut steps = Vec::new();
            with_walk_script(
                WalkScript {
                    operator_candidates: Some(|ctx, expr, name, args, operand, receiver| {
                        expressions::operator_overload_selection::callback_candidates::<PretypedWalk>(
                            ctx, expr, name, args, operand, receiver,
                        )
                    }),
                    ..WalkScript::default()
                },
                || {
                    expressions::operator_attribution::post_receiver::<PretypedWalk>(
                        &mut ctx, &mut steps, id,
                    );
                },
            );
            let target = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: None,
                    params: vec![c].into_boxed_slice(),
                    ret: c,
                    suspend: false,
                },
                Nullability::NotNull,
            );
            assert!(
                matches!(steps.pop(), Some(Step::PushExpected(Expected::Type(InferTy::Resolved(ty)))) if ty == target)
            );
            assert!(matches!(steps.pop(), Some(Step::Eval(operand)) if operand == lhs));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(steps.is_empty());
        });
    }
}

#[test]
fn nullable_int_plus_uses_extension_instead_of_builtin() {
    use vlie_name_resolution::ConventionName;
    for (nullable, use_extension) in [(Nullability::Nullable, true), (Nullability::NotNull, false)]
    {
        kt(
            "fun f(x: Int?, y: Int) = x + y; class C; operator fun Int?.plus(other: Int): C = C()",
            |mut ctx| {
                let id = expr(&ctx, |e| {
                    matches!(
                        e,
                        Expr::BinaryOp {
                            op: BinaryOp::Add,
                            ..
                        }
                    )
                });
                let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
                    panic!("addition")
                };
                let int = ctx.value_type(PrimitiveType::Int);
                let receiver = int.with_top_nullability(ctx.db, nullable);
                ctx.in_progress
                    .record_expr(lhs, InferTy::Resolved(receiver));
                ctx.in_progress.record_expr(rhs, InferTy::Resolved(int));
                let result = expressions::operator_attribution::infer_operator_call::<PretypedWalk>(
                    &mut ctx,
                    id,
                    lhs,
                    ConventionName::Plus,
                    &[rhs],
                );
                if use_extension {
                    assert_eq!(result, Some(InferTy::Resolved(class(&ctx, "", "C"))));
                    assert!(
                        ctx.in_progress
                            .call_resolutions
                            .get(id)
                            .copied()
                            .flatten()
                            .is_some()
                    );
                } else {
                    assert!(result.is_none());
                    assert!(ctx.in_progress.call_resolutions.get(id).is_none());
                }
                assert!(ctx.in_progress.diagnostics.is_empty());
            },
        );
    }
}

#[test]
fn nullable_collection_compound_assignment_considers_value_and_assignment_extensions() {
    use vlie_hir_queries::CompoundAssignOperator;
    use vlie_type_model::TypeArg;
    for (extension, expected) in [
        (
            "operator fun MutableList<C>?.plus(x: C): MutableList<C>? = this",
            CompoundAssignOperator::Value,
        ),
        (
            "operator fun MutableList<C>?.plusAssign(x: C) {}",
            CompoundAssignOperator::Assign,
        ),
    ] {
        let source = format!(
            "fun f(y: C) {{ var x: MutableList<C>? = null; x += y }}; class C; {extension}"
        );
        kt(&source, |mut ctx| {
            let id = expr(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
            let Expr::CompoundAssign { target, value, op } = ctx.bwsm.body.exprs[id] else {
                panic!("compound assignment")
            };
            let c = class(&ctx, "", "C");
            let list = vlie_declaration_index::kotlin_builtin_type_id_in_view(
                ctx.db,
                ctx.view,
                "MutableList",
            )
            .expect("MutableList");
            let ty = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: list,
                    args: vec![TypeArg::Invariant(c)].into_boxed_slice(),
                    outer: None,
                },
                Nullability::Nullable,
            );
            ctx.in_progress.record_expr(target, InferTy::Resolved(ty));
            ctx.in_progress.record_expr(value, InferTy::Resolved(c));
            let stored = expressions::assign_operator::record_kotlin_compound_assignment::<
                PretypedWalk,
            >(&mut ctx, id, target, value, op, false);
            assert_eq!(ctx.compound_assign_operators.get(&id), Some(&expected));
            assert_eq!(
                stored,
                (expected == CompoundAssignOperator::Value).then_some(InferTy::Resolved(ty))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        });
    }
}

#[test]
fn compound_assignment_range_at_eof_is_bounded_by_expression() {
    kt("fun f(x: Int) { var y = x; y +=", |ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
        let range = expressions::operator_attribution::operator_range(&ctx, id);
        let whole = ctx.expr_diagnostic_range(id);
        assert!(whole.contains_range(range));
        assert!(!range.is_empty());
        assert_eq!(u32::from(range.len()), 2);
    });
}

#[test]
fn smart_cast_property_assignment_checks_result_against_written_type() {
    for smart_cast in [true, false] {
        kt(
            "fun f(h: H, x: Sub) { h.value += x }; open class Base; class Sub: Base() { operator fun plus(other: Sub): Base = this }; class H { var value: Base = Sub() }",
            |mut ctx| {
                let id = expr(&ctx, |e| matches!(e, Expr::CompoundAssign { .. }));
                let Expr::CompoundAssign { target, value, op } = ctx.bwsm.body.exprs[id] else {
                    panic!("compound assignment")
                };
                assert!(matches!(
                    ctx.bwsm.body.exprs[target],
                    Expr::FieldAccess { .. }
                ));
                let sub = class(&ctx, "", "Sub");
                let base = class(&ctx, "", "Base");
                ctx.in_progress.record_expr(target, InferTy::Resolved(sub));
                ctx.in_progress.record_expr(value, InferTy::Resolved(sub));
                if smart_cast {
                    ctx.smart_casts.insert(target);
                    ctx.smart_cast_declared_types.insert(target, (base, sub));
                }
                let stored = expressions::assign_operator::record_kotlin_compound_assignment::<
                    PretypedWalk,
                >(&mut ctx, id, target, value, op, false);
                if smart_cast {
                    assert_eq!(stored, Some(InferTy::Resolved(base)));
                    assert_eq!(
                        ctx.compound_assign_operators.get(&id),
                        Some(&vlie_hir_queries::CompoundAssignOperator::Value)
                    );
                    assert!(ctx.in_progress.diagnostics.is_empty());
                } else {
                    assert!(stored.is_none());
                    assert_eq!(kinds(&ctx), vec![DiagnosticKind::KTypeMismatch]);
                }
            },
        );
    }
}
