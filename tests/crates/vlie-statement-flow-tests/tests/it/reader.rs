// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_core::FileId;
use vlie_hir_model::{
    Binding, BodyWithSourceMap, CatchClause, Expr, ExprId, FunctionLoc, Literal, LiteralKind,
    MatchArm, Pat, Stmt, StmtId, lower::LoweringCtx,
};
use vlie_hir_queries::flow::FlowSkeleton;
use vlie_salsa::{TestDb, VlieDatabase};
use vlie_statement_flow::{CompletionReader, Liveness, graph_for_body};
use vlie_type_model::constant::Constant;

fn context(db: &VlieDatabase) -> LoweringCtx<'_> {
    LoweringCtx::new(db, FunctionLoc::script(db, FileId::new(1)))
}

fn block<'db>(ctx: &mut LoweringCtx<'db>, stmts: &[StmtId<'db>]) -> ExprId<'db> {
    ctx.alloc_expr(
        Expr::Block {
            stmts: stmts.into(),
            tail: None,
            label: None,
        },
        None,
    )
}

fn statement<'db>(ctx: &mut LoweringCtx<'db>, expr: Expr<'db>) -> StmtId<'db> {
    let expr = ctx.alloc_expr(expr, None);
    ctx.alloc_stmt(Stmt::Expr(expr), None)
}

fn returned<'db>() -> Expr<'db> {
    Expr::Return {
        value: None,
        target: None,
    }
}

fn graph<'db>(body: &BodyWithSourceMap<'db>) -> Arc<FlowSkeleton<'db>> {
    Arc::new(FlowSkeleton::of_body(body, false))
}

#[test]
fn dead_statement_sequence_reports_first_unreachable_and_recovery_resumes() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let ret = statement(&mut ctx, returned());
    let first = statement(&mut ctx, Expr::Missing);
    let second = statement(&mut ctx, Expr::Missing);
    let root = block(&mut ctx, &[ret, first, second]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut strict = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(strict.expr(root, Liveness::Alive), Liveness::Dead);
    assert_eq!(strict.state.reachable, [ret]);
    assert_eq!(strict.state.unreachable, [first]);
    let mut recovering = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    recovering.state.revive_dead_code = true;
    assert_eq!(recovering.expr(root, Liveness::Alive), Liveness::Recovery);
    assert_eq!(recovering.state.reachable, [ret, first, second]);
    assert_eq!(recovering.state.unreachable, [first]);
    assert!(Liveness::Dead.is_dead());
    assert!(!Liveness::Recovery.is_dead());
    assert!(!Liveness::Alive.is_dead());
}

#[test]
fn ordinary_if_does_not_consult_constant_even_if_both_branches_are_abrupt() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let condition = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Bool(true),
        }),
        None,
    );
    let yes = ctx.alloc_expr(returned(), None);
    let no = ctx.alloc_expr(returned(), None);
    let both = ctx.alloc_expr(
        Expr::If {
            condition,
            then_branch: yes,
            else_branch: Some(no),
        },
        None,
    );
    let only = ctx.alloc_expr(
        Expr::If {
            condition,
            then_branch: yes,
            else_branch: None,
        },
        None,
    );
    let first = ctx.alloc_stmt(Stmt::Expr(both), None);
    let second = ctx.alloc_stmt(Stmt::Expr(only), None);
    let root = block(&mut ctx, &[first, second]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| {
        panic!("ordinary if does not fold conditions")
    });
    assert_eq!(reader.expr(both, Liveness::Alive), Liveness::Dead);
    assert_eq!(reader.expr(only, Liveness::Alive), Liveness::Alive);
    assert_eq!(reader.expr(only, Liveness::Recovery), Liveness::Alive);
}

#[test]
fn loop_condition_controls_completion_and_only_reachable_break_exits() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let condition = ctx.alloc_expr(Expr::Missing, None);
    let test = ctx.break_unless(condition);
    let test_stmt = ctx.alloc_stmt(Stmt::Expr(test), None);
    let normal = statement(&mut ctx, Expr::Missing);
    let loop_body = block(&mut ctx, &[test_stmt, normal]);
    let root = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: None,
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    for (constant, expected) in [
        (Some(Constant::Boolean(true)), Liveness::Dead),
        (Some(Constant::Boolean(false)), Liveness::Alive),
        (Some(Constant::Int(1)), Liveness::Alive),
        (None, Liveness::Alive),
    ] {
        let is_false = constant == Some(Constant::Boolean(false));
        let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |expr| {
            assert_eq!(expr, condition);
            constant.clone()
        });
        assert_eq!(reader.expr(root, Liveness::Alive), expected);
        assert!(!reader.breaks_to(root));
        if is_false {
            assert_eq!(reader.state.unreachable, [normal]);
        } else {
            assert_eq!(reader.state.reachable, [normal]);
        }
    }
}

#[test]
fn unconditional_loop_break_is_owned_by_the_enclosing_loop() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let break_expr = ctx.alloc_expr(
        Expr::Break {
            label: None,
            value: None,
        },
        None,
    );
    let stmt = ctx.alloc_stmt(Stmt::Expr(break_expr), None);
    let inner_body = block(&mut ctx, &[stmt]);
    let inner = ctx.alloc_expr(
        Expr::Loop {
            body: inner_body,
            step: None,
            label: None,
        },
        None,
    );
    let outer = ctx.alloc_expr(
        Expr::Loop {
            body: inner,
            step: None,
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(outer));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(outer, Liveness::Alive), Liveness::Dead);
    assert!(reader.breaks_to(inner));
    assert!(!reader.breaks_to(outer));
}

#[test]
fn abrupt_finally_discards_protected_break_but_normal_finally_preserves_it() {
    let db = VlieDatabase::new();
    for abrupt in [false, true] {
        let mut ctx = context(&db);
        let protected = ctx.alloc_expr(
            Expr::Break {
                label: None,
                value: None,
            },
            None,
        );
        let finally = ctx.alloc_expr(if abrupt { returned() } else { Expr::Missing }, None);
        let try_expr = ctx.alloc_expr(
            Expr::Try {
                body: protected,
                catches: Box::new([]),
                finally: Some(finally),
                resource: None,
            },
            None,
        );
        let loop_expr = ctx.alloc_expr(
            Expr::Loop {
                body: try_expr,
                step: None,
                label: None,
            },
            None,
        );
        let body = ctx.finish(Box::new([]), Some(loop_expr));
        let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
        assert_eq!(
            reader.expr(loop_expr, Liveness::Alive),
            if abrupt {
                Liveness::Dead
            } else {
                Liveness::Alive
            }
        );
        assert_eq!(reader.breaks_to(loop_expr), !abrupt);
        assert_eq!(
            reader.state.abrupt_finallies,
            if abrupt { vec![finally] } else { Vec::new() }
        );
    }
}

#[test]
fn catch_region_starts_alive_even_when_try_body_returns() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let protected = ctx.alloc_expr(returned(), None);
    let binding = ctx.alloc_binding(
        Binding {
            name: "ex".into(),
            is_mutable: false,
            annotations: Box::new([]),
        },
        None,
        None,
    );
    let catch = ctx.alloc_expr(Expr::Missing, None);
    let root = ctx.alloc_expr(
        Expr::Try {
            body: protected,
            catches: Box::new([CatchClause {
                binding,
                exception_types: Box::new([]),
                body: catch,
            }]),
            finally: None,
            resource: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
}

#[test]
fn legacy_switch_can_miss_labels_but_enhanced_switch_cannot() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let label_expr = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Int(1),
        }),
        None,
    );
    let label = ctx.alloc_pat(Pat::Literal(label_expr), None);
    let default = ctx.alloc_pat(Pat::Wild, None);
    let abrupt = ctx.alloc_expr(returned(), None);
    for (pat, has_default) in [(label, false), (default, true)] {
        let root = ctx.alloc_expr(
            Expr::Match {
                scrutinee: subject,
                arms: Box::new([MatchArm {
                    pat,
                    guard: None,
                    body: abrupt,
                    falls_through: false,
                }]),
                is_expression: false,
            },
            None,
        );
        let body = BodyWithSourceMap {
            body: vlie_hir_model::Body {
                exprs: ctx.exprs.clone(),
                pats: ctx.pats.clone(),
                body_expr: Some(root),
                ..Default::default()
            },
            source_map: Default::default(),
            scopes: vlie_hir_model::BodyScopes::empty(),
        };
        let mut legacy = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
        assert_eq!(
            legacy.expr(root, Liveness::Alive),
            if has_default {
                Liveness::Dead
            } else {
                Liveness::Alive
            }
        );
        let mut enhanced = CompletionReader::with_graph(&body, graph(&body), &|_| true, |_| None);
        assert_eq!(enhanced.expr(root, Liveness::Alive), Liveness::Dead);
    }
}

#[test]
fn graph_for_body_reuses_query_graph_only_for_original_body() {
    let (mut db, file) = TestDb::single_java("class A { void f() {} }");
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), file)[0];
    let original = vlie_hir_queries::function_body(db.db(), func);
    let memo = vlie_hir_queries::flow::flow_skeleton(db.db(), func);
    assert!(Arc::ptr_eq(
        &graph_for_body(db.db(), func, &original),
        &memo
    ));
    let detached = original.as_ref().clone();
    assert!(!Arc::ptr_eq(
        &graph_for_body(db.db(), func, &detached),
        &memo
    ));
}

#[test]
fn do_while_continue_reaches_the_condition_and_constant_false_completes() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let cond = ctx.alloc_expr(Expr::Missing, None);
    let test = ctx.break_unless(cond);
    let continued = ctx.alloc_expr(Expr::Continue { label: None }, None);
    let root = ctx.alloc_expr(
        Expr::Loop {
            body: continued,
            step: Some(test),
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    for (constant, expected) in [(true, Liveness::Dead), (false, Liveness::Alive)] {
        let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |expr| {
            assert_eq!(expr, cond);
            Some(Constant::Boolean(constant))
        });
        assert_eq!(reader.expr(root, Liveness::Alive), expected);
        assert!(!reader.breaks_to(root));
    }
}

#[test]
fn default_switch_completing_group_falls_through_to_following_group() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let label_expr = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Int(1),
        }),
        None,
    );
    let label = ctx.alloc_pat(Pat::Literal(label_expr), None);
    let default = ctx.alloc_pat(Pat::Wild, None);
    let first_stmt = statement(&mut ctx, Expr::Missing);
    let second_stmt = statement(&mut ctx, returned());
    let first = block(&mut ctx, &[first_stmt]);
    let second = block(&mut ctx, &[second_stmt]);
    let root = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: false,
            arms: Box::new([
                MatchArm {
                    pat: label,
                    guard: None,
                    body: first,
                    falls_through: true,
                },
                MatchArm {
                    pat: default,
                    guard: None,
                    body: second,
                    falls_through: false,
                },
            ]),
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Dead);
    assert_eq!(reader.state.completing_groups, [first]);
    assert_eq!(reader.state.fall_throughs, [second]);
    assert_eq!(reader.state.reachable, [first_stmt, second_stmt]);
}

#[test]
fn labeled_block_recovers_at_its_break_target() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let label = ctx.alloc_label("done".into());
    let jump = statement(
        &mut ctx,
        Expr::Break {
            label: Some(label),
            value: None,
        },
    );
    let after = statement(&mut ctx, Expr::Missing);
    let root = ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([jump, after]),
            tail: None,
            label: Some(label),
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
    assert!(reader.breaks_to(root));
    assert_eq!(reader.state.unreachable, [after]);
}

#[test]
fn switch_initializer_with_expression_arm_restores_alive_after_recovery() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let default = ctx.alloc_pat(Pat::Wild, None);
    let value = ctx.alloc_expr(Expr::Missing, None);
    let switch = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: true,
            arms: Box::new([MatchArm {
                pat: default,
                guard: None,
                body: value,
                falls_through: false,
            }]),
        },
        None,
    );
    let pat = ctx.alloc_pat(Pat::Wild, None);
    let declaration = ctx.alloc_stmt(
        Stmt::Let {
            pat,
            type_ref: None,
            initializer: Some(switch),
            delegate: None,
            is_mutable: false,
        },
        None,
    );
    let root = block(&mut ctx, &[declaration]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    reader.state.revive_dead_code = true;
    assert_eq!(reader.expr(root, Liveness::Recovery), Liveness::Alive);
    assert_eq!(reader.state.reachable, [declaration]);
}

#[test]
fn empty_unreachable_statement_does_not_revive_the_following_statement() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let ret = statement(&mut ctx, returned());
    let empty_expr = ctx.alloc_expr(Expr::Missing, None);
    let empty = ctx.alloc_stmt(
        Stmt::Expr(empty_expr),
        Some(vlie_hir_model::CstPtr::new(
            Default::default(),
            vlie_syntax_kind::SyntaxKind::EMPTY_STMT,
        )),
    );
    let next = statement(&mut ctx, Expr::Missing);
    let root = block(&mut ctx, &[ret, empty, next]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    reader.state.revive_dead_code = true;
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Recovery);
    assert_eq!(reader.state.unreachable, [empty, next]);
    assert_eq!(reader.state.reachable, [ret, next]);
}

#[test]
fn dead_region_cleanup_judgments_do_not_revive_or_publish_breaks() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let ret = statement(&mut ctx, returned());
    let protected = ctx.alloc_expr(Expr::Missing, None);
    let finally = ctx.alloc_expr(
        Expr::Break {
            value: None,
            label: None,
        },
        None,
    );
    let try_stmt = statement(
        &mut ctx,
        Expr::Try {
            body: protected,
            catches: Box::new([]),
            finally: Some(finally),
            resource: None,
        },
    );
    let loop_body = block(&mut ctx, &[ret, try_stmt]);
    let root = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: None,
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    reader.state.walk_dead_code = true;
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Dead);
    assert_eq!(reader.state.reachable, [ret]);
    assert_eq!(reader.state.unreachable, [try_stmt]);
    assert_eq!(reader.state.abrupt_finallies, [finally]);
    assert!(!reader.breaks_to(root));
}

#[test]
fn synchronized_completion_is_the_completion_of_its_body() {
    let db = VlieDatabase::new();
    for abrupt in [false, true] {
        let mut ctx = context(&db);
        let lock = ctx.alloc_expr(Expr::Missing, None);
        let inner = ctx.alloc_expr(
            if abrupt {
                Expr::Throw(lock)
            } else {
                Expr::Missing
            },
            None,
        );
        let root = ctx.alloc_expr(Expr::Synchronized { lock, body: inner }, None);
        let body = ctx.finish(Box::new([]), Some(root));
        let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
        assert_eq!(
            reader.expr(root, Liveness::Alive),
            if abrupt {
                Liveness::Dead
            } else {
                Liveness::Alive
            }
        );
    }
}

#[test]
fn null_label_makes_a_switch_enhanced_without_a_default() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let null = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Null,
        }),
        None,
    );
    let label = ctx.alloc_pat(Pat::Literal(null), None);
    let labels = ctx.alloc_pat(Pat::Or(Box::new([label])), None);
    let ret = ctx.alloc_expr(returned(), None);
    let root = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: false,
            arms: Box::new([MatchArm {
                pat: labels,
                guard: None,
                body: ret,
                falls_through: false,
            }]),
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(
        &body,
        graph(&body),
        &|_| panic!("a written null label already makes the switch enhanced"),
        |_| None,
    );
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Dead);
}

#[test]
fn a_switch_arm_yield_can_recover_but_an_abrupt_finally_discards_it() {
    let db = VlieDatabase::new();
    for abrupt in [false, true] {
        let mut ctx = context(&db);
        let subject = ctx.alloc_expr(Expr::Missing, None);
        let result = ctx.alloc_expr(
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1),
            }),
            None,
        );
        let default = ctx.alloc_pat(Pat::Wild, None);
        let yield_expr = ctx.alloc_expr(Expr::Yield { value: result }, None);
        let finally = ctx.alloc_expr(
            if abrupt {
                Expr::Throw(result)
            } else {
                Expr::Missing
            },
            None,
        );
        let protected = statement(
            &mut ctx,
            Expr::Try {
                body: yield_expr,
                catches: Box::new([]),
                finally: Some(finally),
                resource: None,
            },
        );
        let rule = block(&mut ctx, &[protected]);
        let switch = ctx.alloc_expr(
            Expr::Match {
                scrutinee: subject,
                is_expression: true,
                arms: Box::new([MatchArm {
                    pat: default,
                    body: rule,
                    guard: None,
                    falls_through: false,
                }]),
            },
            None,
        );
        let pat = ctx.alloc_pat(Pat::Wild, None);
        let declaration = ctx.alloc_stmt(
            Stmt::Let {
                pat,
                type_ref: None,
                initializer: Some(switch),
                delegate: None,
                is_mutable: false,
            },
            None,
        );
        let root = block(&mut ctx, &[declaration]);
        let body = ctx.finish(Box::new([]), Some(root));
        let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
        reader.state.revive_dead_code = true;
        assert_eq!(
            reader.expr(root, Liveness::Recovery),
            if abrupt {
                Liveness::Recovery
            } else {
                Liveness::Alive
            }
        );
        // Embedded switch statements belong to their operand region and are
        // not included in the containing statement sequence's findings.
        assert_eq!(reader.state.reachable, [declaration]);
    }
}

#[test]
fn malformed_switch_pattern_does_not_make_completion_panic() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let dangling = vlie_hir_model::PatId::from_raw(99u32.into());
    let label = ctx.alloc_pat(Pat::Or(Box::new([dangling])), None);
    let arm = ctx.alloc_expr(returned(), None);
    let root = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: false,
            arms: Box::new([MatchArm {
                pat: label,
                guard: None,
                body: arm,
                falls_through: false,
            }]),
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
}

#[test]
fn while_false_recovery_marks_first_statement_and_visits_its_body() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let cond = ctx.alloc_expr(Expr::Missing, None);
    let test = ctx.break_unless(cond);
    let test_stmt = ctx.alloc_stmt(Stmt::Expr(test), None);
    let first = statement(&mut ctx, Expr::Missing);
    let second = statement(&mut ctx, Expr::Missing);
    let loop_body = block(&mut ctx, &[test_stmt, first, second]);
    let root = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: None,
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |expr| {
        assert_eq!(expr, cond);
        Some(Constant::Boolean(false))
    });
    reader.state.revive_dead_code = true;
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
    assert_eq!(reader.state.unreachable, [first]);
    assert_eq!(reader.state.reachable, [first, second]);
}

#[test]
fn cyclic_switch_label_still_recognizes_a_reachable_null_alternative() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let null = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Null,
        }),
        None,
    );
    let null_pat = ctx.alloc_pat(Pat::Literal(null), None);
    let cycle = ctx.alloc_pat(Pat::Missing, None);
    ctx.pats[cycle] = Pat::Or(Box::new([null_pat, cycle]));
    let arm = ctx.alloc_expr(returned(), None);
    let root = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: false,
            arms: Box::new([MatchArm {
                pat: cycle,
                guard: None,
                body: arm,
                falls_through: false,
            }]),
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(
        &body,
        graph(&body),
        &|_| panic!("the null label makes the switch enhanced"),
        |_| None,
    );
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Dead);
}

#[test]
fn switch_expressions_in_region_operands_preserve_break_to_enclosing_label() {
    let db = VlieDatabase::new();
    for kind in ["if", "lock", "switch", "condition", "step", "step_block"] {
        let mut ctx = context(&db);
        let label = ctx.alloc_label("exit".into());
        let subject = ctx.alloc_expr(Expr::Missing, None);
        let default = ctx.alloc_pat(Pat::Wild, None);
        let abrupt = ctx.alloc_expr(
            Expr::Break {
                value: None,
                label: Some(label),
            },
            None,
        );
        let operand = ctx.alloc_expr(
            Expr::Match {
                scrutinee: subject,
                arms: Box::new([MatchArm {
                    pat: default,
                    body: abrupt,
                    guard: None,
                    falls_through: false,
                }]),
                is_expression: true,
            },
            None,
        );
        let ret = ctx.alloc_expr(returned(), None);
        let region = match kind {
            "if" => Expr::If {
                condition: operand,
                then_branch: ret,
                else_branch: Some(ret),
            },
            "lock" => Expr::Synchronized {
                lock: operand,
                body: ret,
            },
            "switch" => Expr::Match {
                scrutinee: operand,
                arms: Box::new([MatchArm {
                    pat: default,
                    body: ret,
                    guard: None,
                    falls_through: false,
                }]),
                is_expression: false,
            },
            "condition" => {
                let test = ctx.break_unless(operand);
                let test = ctx.alloc_stmt(Stmt::Expr(test), None);
                let stmt = ctx.alloc_stmt(Stmt::Expr(ret), None);
                Expr::Loop {
                    body: block(&mut ctx, &[test, stmt]),
                    step: None,
                    label: None,
                }
            }
            "step" => Expr::Loop {
                body: ret,
                step: Some(operand),
                label: None,
            },
            "step_block" => {
                let step = ctx.alloc_stmt(Stmt::Expr(operand), None);
                Expr::Loop {
                    body: ret,
                    step: Some(block(&mut ctx, &[step])),
                    label: None,
                }
            }
            _ => unreachable!(),
        };
        let region = statement(&mut ctx, region);
        let root = ctx.alloc_expr(
            Expr::Block {
                stmts: Box::new([region]),
                tail: None,
                label: Some(label),
            },
            None,
        );
        let body = ctx.finish(Box::new([]), Some(root));
        let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
        assert_eq!(
            reader.expr(root, Liveness::Alive),
            Liveness::Alive,
            "{kind}"
        );
        assert!(reader.breaks_to(root), "{kind}");
    }
}

#[test]
fn empty_switch_and_reachable_break_need_no_type_enhancement() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let empty = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: false,
            arms: Box::new([]),
        },
        None,
    );
    let label_expr = ctx.alloc_expr(
        Expr::Literal(Literal {
            kind: LiteralKind::Int(1),
        }),
        None,
    );
    let label = ctx.alloc_pat(Pat::Literal(label_expr), None);
    let break_expr = ctx.alloc_expr(
        Expr::Break {
            value: None,
            label: None,
        },
        None,
    );
    let switch = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            is_expression: false,
            arms: Box::new([MatchArm {
                pat: label,
                guard: None,
                body: break_expr,
                falls_through: false,
            }]),
        },
        None,
    );
    let first = ctx.alloc_stmt(Stmt::Expr(empty), None);
    let second = ctx.alloc_stmt(Stmt::Expr(switch), None);
    let root = block(&mut ctx, &[first, second]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(
        &body,
        graph(&body),
        &|_| panic!("a completing switch needs no type judgment"),
        |_| None,
    );
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
    assert_eq!(reader.state.reachable, [first, second]);
    assert!(reader.breaks_to(switch));
    assert!(!reader.breaks_to(empty));
}

#[test]
fn dangling_statements_are_not_read_and_valid_siblings_keep_order() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let before = statement(&mut ctx, Expr::Missing);
    let after = statement(&mut ctx, returned());
    let dangling = StmtId::from_raw(99u32.into());
    let root = block(&mut ctx, &[before, dangling, after]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Dead);
    assert_eq!(reader.state.reachable, [before, after]);
    assert!(reader.state.unreachable.is_empty());
}

#[test]
fn cyclic_loop_recovery_does_not_repeat_the_same_active_region() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let root = ctx.alloc_expr(Expr::Missing, None);
    let condition = ctx.alloc_expr(Expr::Missing, None);
    let test = ctx.break_unless(condition);
    let test_stmt = ctx.alloc_stmt(Stmt::Expr(test), None);
    let cyclic_stmt = ctx.alloc_stmt(Stmt::Expr(root), None);
    let repeated = block(&mut ctx, &[test_stmt, cyclic_stmt]);
    ctx.exprs[root] = Expr::Loop {
        body: repeated,
        step: None,
        label: None,
    };
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reads = 0;
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |expr| {
        assert_eq!(expr, condition);
        reads += 1;
        assert_eq!(reads, 1, "completion revisited an active loop");
        None
    });
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
    assert_eq!(reader.state.reachable, [cyclic_stmt]);
    assert_eq!(reads, 1);
}

#[test]
fn malformed_literal_label_is_not_an_enhanced_switch_label() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let dangling = ExprId::from_raw(u32::MAX.into());
    let label = ctx.alloc_pat(Pat::Literal(dangling), None);
    let arm = ctx.alloc_expr(returned(), None);
    let root = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            arms: Box::new([MatchArm {
                pat: label,
                guard: None,
                body: arm,
                falls_through: false,
            }]),
            is_expression: false,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let graph = graph(&body);
    assert!(
        graph
            .predecessors(vlie_hir_queries::flow::FlowPoint::Enter(
                vlie_hir_model::HirNode::Expr(dangling)
            ))
            .is_empty()
    );
    let is_enhanced = |expr| {
        assert_eq!(expr, root);
        false
    };
    let mut reader = CompletionReader::with_graph(&body, graph, &is_enhanced, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
}

#[test]
fn non_boolean_loop_constant_preserves_possible_condition_exit() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let condition = ctx.alloc_expr(Expr::Missing, None);
    let test = ctx.break_unless(condition);
    let test_stmt = ctx.alloc_stmt(Stmt::Expr(test), None);
    let returned = statement(&mut ctx, returned());
    let loop_body = block(&mut ctx, &[test_stmt, returned]);
    let root = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: None,
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |expr| {
        assert_eq!(expr, condition);
        Some(Constant::Int(1))
    });
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Alive);
    assert_eq!(reader.state.reachable, [returned]);
    assert!(reader.state.unreachable.is_empty());
    assert!(!reader.breaks_to(root));
}

#[test]
fn missing_expression_statement_and_let_keep_sequence_reachable() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let pat = ctx.alloc_pat(Pat::Wild, None);
    let variable = ctx.alloc_stmt(
        Stmt::Let {
            pat,
            type_ref: None,
            initializer: None,
            delegate: None,
            is_mutable: false,
        },
        None,
    );
    let missing = ctx.alloc_stmt(Stmt::Expr(ExprId::from_raw(u32::MAX.into())), None);
    let next = statement(&mut ctx, returned());
    let root = block(&mut ctx, &[variable, missing, next]);
    let body = ctx.finish(Box::new([]), Some(root));
    let mut reader = CompletionReader::with_graph(&body, graph(&body), &|_| false, |_| None);
    assert_eq!(reader.expr(root, Liveness::Alive), Liveness::Dead);
    assert_eq!(reader.state.reachable, [variable, missing, next]);
    assert!(reader.state.unreachable.is_empty());
}

#[test]
fn switch_operand_continue_reaches_the_enclosing_do_while_condition() {
    let db = VlieDatabase::new();
    let mut ctx = context(&db);
    let subject = ctx.alloc_expr(Expr::Missing, None);
    let default = ctx.alloc_pat(Pat::Wild, None);
    let continued = ctx.alloc_expr(Expr::Continue { label: None }, None);
    let switch = ctx.alloc_expr(
        Expr::Match {
            scrutinee: subject,
            arms: Box::new([MatchArm {
                pat: default,
                body: continued,
                guard: None,
                falls_through: false,
            }]),
            is_expression: true,
        },
        None,
    );
    let binding = ctx.alloc_pat(Pat::Wild, None);
    let variable = ctx.alloc_stmt(
        Stmt::Let {
            pat: binding,
            type_ref: None,
            initializer: Some(switch),
            delegate: None,
            is_mutable: false,
        },
        None,
    );
    let ret = statement(&mut ctx, returned());
    let loop_body = block(&mut ctx, &[variable, ret]);
    let condition = ctx.alloc_expr(Expr::Missing, None);
    let step = ctx.break_unless(condition);
    let root = ctx.alloc_expr(
        Expr::Loop {
            body: loop_body,
            step: Some(step),
            label: None,
        },
        None,
    );
    let body = ctx.finish(Box::new([]), Some(root));
    let graph = graph(&body);
    assert_eq!(graph.jump_targets().owner(continued), Some(root));
    for (constant, expected) in [(false, Liveness::Alive), (true, Liveness::Dead)] {
        let mut reader =
            CompletionReader::with_graph(&body, Arc::clone(&graph), &|_| false, |expr| {
                assert_eq!(expr, condition);
                Some(Constant::Boolean(constant))
            });
        assert_eq!(reader.expr(root, Liveness::Alive), expected);
        assert_eq!(reader.state.reachable, [variable, ret]);
        assert!(!reader.breaks_to(root));
    }
}
