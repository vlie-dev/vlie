// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_hir_queries::{Body, Expr, Literal, LiteralKind, ReturnScope, UnaryOp};
use vlie_inference_context::context::{Expected, LambdaReturnFrame};
use vlie_inference_flow_attribution::loop_control_facts::{
    can_exit, constant_true_test, record_jump, register_kotlin_lambda_args, resolve_lambda_args,
};
use vlie_inference_flow_facts::LoopJump;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, TypeKind};

use crate::fixture::{context, expr};

#[test]
fn only_the_lowered_negation_of_literal_true_disables_synthetic_break() {
    let mut body = Body::default();
    for value in [true, false] {
        let literal = body.exprs.alloc(Expr::Literal(Literal {
            kind: LiteralKind::Bool(value),
        }));
        let negated = body.exprs.alloc(Expr::UnaryOp {
            op: UnaryOp::Not,
            expr: literal,
        });
        assert!(!constant_true_test(&body, literal));
        assert_eq!(constant_true_test(&body, negated), value);
    }
    let missing = body.exprs.alloc(Expr::Missing);
    let negated = body.exprs.alloc(Expr::UnaryOp {
        op: UnaryOp::Not,
        expr: missing,
    });
    assert!(!constant_true_test(&body, negated));
}

#[test]
fn conditional_loops_and_explicit_breaks_exit_but_infinite_loops_do_not() {
    for (source, exits) in [
        ("fun f(b: Boolean) { while(b) {} }", true),
        ("fun f() { while(true) {} }", false),
        ("fun f() { while(true) { break } }", true),
        ("fun f() { while(true) { if (!true) break } }", true),
        ("fun f() { while(true) { while(true) { break } } }", false),
        (
            "fun f() { outer@ while(true) { while(true) { break@outer } } }",
            true,
        ),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let ctx = context(db, sf, 0);
        // The outermost loop starts before every nested loop.
        let id = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::Loop { .. }).then_some(id))
            .min_by_key(|&id| ctx.expr_range(id).start())
            .expect("loop");
        assert_eq!(can_exit(&ctx, id), exits, "{source}");
    }
}

#[test]
fn loop_arguments_register_only_during_an_active_loop() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        "inline fun run(block: () -> Unit) {}\nfun f() { while(true) { run { } } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    register_kotlin_lambda_args(&mut ctx, call, &[lambda, call], None);
    assert!(ctx.loop_lambda_args.is_empty());
    ctx.refinements.begin_loop(loop_id, 0);
    register_kotlin_lambda_args(&mut ctx, call, &[lambda, call], None);
    assert!(ctx.loop_lambda_args.contains(&lambda));
    assert!(!ctx.loop_lambda_args.contains(&call));
    assert_eq!(ctx.loop_lambda_args.len(), 1);
}

#[test]
fn loop_jump_without_an_active_target_leaves_flow_reachable() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f() { while(true) { break } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let jump = expr(&ctx, |e| matches!(e, Expr::Break { .. }));
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    record_jump(&mut ctx, jump, LoopJump::Break);
    assert!(ctx.refinements.has_normal_flow());
    ctx.refinements.begin_loop(loop_id, 0);
    record_jump(&mut ctx, jump, LoopJump::Break);
    ctx.refinements.end_normal_flow();
    ctx.refinements.finish_loop(loop_id, &Default::default());
    assert!(ctx.refinements.has_normal_flow());
}

#[test]
fn selected_inline_parameter_controls_whether_lambda_break_can_exit_the_loop() {
    for (version, declaration, transparent) in [
        (
            KotlinVersion::V2_2,
            "inline fun run(block: () -> Unit) { block() }",
            true,
        ),
        (
            KotlinVersion::V2_2,
            "inline fun run(crossinline block: () -> Unit) { block() }",
            false,
        ),
        (
            KotlinVersion::V2_2,
            "fun run(block: () -> Unit) { block() }",
            false,
        ),
        (
            KotlinVersion::V2_1,
            "inline fun run(block: () -> Unit) { block() }",
            false,
        ),
    ] {
        let source = format!(
            "class C {{ {declaration} }}\nfun f(c: C) {{ outer@ while(true) {{ c.run({{ break@outer }}) }} }}"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin: version,
                ..TargetVersions::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let call = expr(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "run"),
        );
        let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
        let Expr::Call {
            receiver: Some(receiver),
            args,
            ..
        } = &ctx.bwsm.body.exprs[call]
        else {
            panic!("member call");
        };
        let receiver = *receiver;
        let args = args.clone();
        let receiver_type = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = receiver_type.kind(db) else {
            panic!("class");
        };
        let owner = *owner;
        let member = ctx
            .type_decl(owner)
            .members(db)
            .iter()
            .find(|member| member.name.as_str() == "run")
            .expect("member")
            .member_index;
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(receiver_type));
        ctx.refinements.begin_loop(loop_id, 0);
        register_kotlin_lambda_args(
            &mut ctx,
            call,
            &args,
            Some(&InferTy::Resolved(receiver_type)),
        );
        assert!(ctx.loop_lambda_args.contains(&lambda));
        assert!(!ctx.inline_loop_lambdas.contains(&lambda));
        ctx.in_progress
            .call_resolutions
            .insert(call, Some((owner, member)));
        resolve_lambda_args(&mut ctx, call);
        assert_eq!(
            ctx.inline_loop_lambdas.contains(&lambda),
            transparent,
            "{source}, {version:?}"
        );
        assert_eq!(
            can_exit(&ctx, loop_id),
            transparent,
            "{source}, {version:?}"
        );
    }
}

#[test]
fn recorded_lambda_break_requires_a_registered_and_transparent_argument() {
    for (registered, transparent, function_expression, exits) in [
        (false, true, false, false),
        (true, false, false, false),
        (true, true, false, true),
        (true, true, true, false),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(
            "inline fun run(block: () -> Unit) {}\n\
             fun f() { outer@ while(true) { run { break@outer } } }",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
        let jump = expr(&ctx, |e| matches!(e, Expr::Break { label: Some(_), .. }));
        assert_eq!(ctx.refinements.jump_owner(jump), Some(loop_id));
        ctx.refinements.begin_loop(loop_id, 0);
        let scope = if function_expression {
            ReturnScope::KotlinFunction { label: None }
        } else {
            ReturnScope::KotlinLambda {
                label: None,
                call_label: None,
            }
        };
        ctx.lambda_return_frames.push(LambdaReturnFrame {
            lambda,
            scope,
            target: Expected::Nothing,
            invocation: None,
            return_exits: Vec::new(),
            returns: Vec::new(),
        });
        if registered {
            ctx.loop_lambda_args.insert(lambda);
        }
        if transparent {
            ctx.inline_loop_lambdas.insert(lambda);
        }
        record_jump(&mut ctx, jump, LoopJump::Break);
        ctx.refinements.end_normal_flow();
        ctx.refinements
            .finish_loop(loop_id, &ctx.inline_loop_lambdas);
        assert_eq!(
            ctx.refinements.has_normal_flow(),
            exits,
            "{registered}, {transparent}, {function_expression}"
        );
    }
}

#[test]
fn continues_join_do_while_test_only_across_transparent_frames() {
    for (outer_registered, inner_registered, transparent) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let source = r#"
            inline fun run(block: () -> Unit) {}
            fun f() {
                outer@ do { run { run { continue@outer } } } while (true)
            }
        "#;
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
        let jump = expr(&ctx, |e| matches!(e, Expr::Continue { label: Some(_) }));
        let mut lambdas = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
            .collect::<Vec<_>>();
        lambdas.sort_by_key(|&id| ctx.expr_range(id).start());
        assert_eq!(lambdas.len(), 2);
        ctx.refinements.begin_loop(loop_id, 0);
        for (lambda, registered) in lambdas
            .into_iter()
            .zip([outer_registered, inner_registered])
        {
            ctx.lambda_return_frames.push(LambdaReturnFrame {
                lambda,
                scope: ReturnScope::KotlinLambda {
                    label: None,
                    call_label: None,
                },
                target: Expected::Nothing,
                invocation: None,
                return_exits: Vec::new(),
                returns: Vec::new(),
            });
            if registered {
                ctx.loop_lambda_args.insert(lambda);
            }
            ctx.inline_loop_lambdas.insert(lambda);
        }
        record_jump(&mut ctx, jump, LoopJump::Continue);
        ctx.refinements.end_normal_flow();
        ctx.refinements
            .finish_loop_body(loop_id, &ctx.inline_loop_lambdas);
        assert_eq!(
            ctx.refinements.has_normal_flow(),
            transparent,
            "{outer_registered}, {inner_registered}"
        );
    }
}

#[test]
fn unresolved_and_non_inline_constructor_calls_revoke_lambda_transparency() {
    for constructor in [false, true] {
        let source = if constructor {
            "class C(block: () -> Unit)\nfun f() { while (true) { C { break } } }"
        } else {
            "class C\nfun f() { while (true) { missing { break } } }"
        };
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
        ctx.refinements.begin_loop(loop_id, 0);
        register_kotlin_lambda_args(&mut ctx, call, &[lambda], None);
        ctx.inline_loop_lambdas.insert(lambda);
        if constructor {
            let class = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
            let TypeKind::Applied { base, .. } = class.kind(db) else {
                panic!("class");
            };
            ctx.in_progress
                .constructor_resolutions
                .insert(call, (*base, 0));
        }
        resolve_lambda_args(&mut ctx, call);
        assert!(
            !ctx.inline_loop_lambdas.contains(&lambda),
            "constructor={constructor}"
        );
    }
}

#[test]
fn jump_ignores_callable_frames_that_enclose_the_target_loop() {
    let source = "fun f() { val work = { while(true) { break } } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let jump = expr(&ctx, |e| matches!(e, Expr::Break { .. }));
    ctx.lambda_return_frames.push(LambdaReturnFrame {
        lambda,
        scope: ReturnScope::KotlinLambda {
            label: None,
            call_label: None,
        },
        target: Expected::Nothing,
        invocation: None,
        return_exits: Vec::new(),
        returns: Vec::new(),
    });
    ctx.refinements.begin_loop(loop_id, 1);
    assert_eq!(ctx.refinements.loop_target(jump), Some((0, 1)));
    record_jump(&mut ctx, jump, LoopJump::Break);
    ctx.refinements.end_normal_flow();
    ctx.refinements.finish_loop(loop_id, &Default::default());
    assert!(ctx.refinements.has_normal_flow());
}

#[test]
fn selected_inline_call_treats_anonymous_function_and_lambda_differently() {
    let source = r#"
        class C { inline fun run(first: () -> Unit, last: () -> Unit) {} }
        fun f(c: C) { while(true) { c.run(fun() {}, { break }) } }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "run"),
    );
    let Expr::Call {
        args,
        receiver: Some(receiver),
        ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("call");
    };
    let receiver = *receiver;
    let args = args.clone();
    let class = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = class.kind(db) else {
        panic!("class");
    };
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "run")
        .expect("member")
        .member_index;
    crate::fixture::record(&mut ctx, receiver, class);
    ctx.refinements.begin_loop(loop_id, 0);
    register_kotlin_lambda_args(&mut ctx, call, &args, Some(&InferTy::Resolved(class)));
    assert!(ctx.loop_lambda_args.contains(&args[0]));
    assert!(ctx.loop_lambda_args.contains(&args[1]));
    assert!(ctx.bwsm.is_function_expression(args[0]));
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((*owner, member_index)));
    resolve_lambda_args(&mut ctx, call);
    assert!(!ctx.inline_loop_lambdas.contains(&args[0]));
    assert!(ctx.inline_loop_lambdas.contains(&args[1]));
}

#[test]
fn java_switch_break_does_not_exit_its_enclosing_loop() {
    for (statement, expected) in [("break;", false), ("break outer;", true)] {
        let source = format!(
            "class C {{ void f(int n) {{ outer: while (true) {{ \
             switch (n) {{ default: {statement} }} }} }} }}"
        );
        let (mut fixture, sf) = TestDb::single_java(&source);
        fixture.seal_workspace();
        let ctx = context(fixture.db(), sf, 0);
        let outer = expr(&ctx, |node| matches!(node, Expr::Loop { .. }));
        assert_eq!(can_exit(&ctx, outer), expected, "{source}");
    }
}

#[test]
fn unresolved_loop_label_cannot_record_a_break_or_continue_edge() {
    for (keyword, jump_kind) in [("break", LoopJump::Break), ("continue", LoopJump::Continue)] {
        let source = format!("fun f() {{ while(true) {{ {keyword}@unknown }} }}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
        let jump = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                let matches_kind = match jump_kind {
                    LoopJump::Break => matches!(e, Expr::Break { .. }),
                    LoopJump::Continue => matches!(e, Expr::Continue { .. }),
                };
                (matches_kind && ctx.bwsm.source_map.unresolved_jump_label(&id).is_some())
                    .then_some(id)
            })
            .expect("unresolved jump label");
        ctx.refinements.begin_loop(loop_id, 0);
        record_jump(&mut ctx, jump, jump_kind);
        ctx.refinements.end_normal_flow();
        ctx.refinements
            .finish_loop_body(loop_id, &Default::default());
        assert!(!ctx.refinements.has_normal_flow(), "{source}");
        ctx.refinements.finish_loop(loop_id, &Default::default());
        assert!(!ctx.refinements.has_normal_flow(), "{source}");
        assert!(!can_exit(&ctx, loop_id), "{source}");
    }
}

#[test]
fn resolving_call_does_not_reclassify_unregistered_lambda_arguments() {
    let source = r#"
        class C { inline fun run(block: () -> Unit) {} }
        fun f(c: C) { c.run { }; while(true) { c.run { break } } }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let mut calls = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e, Expr::Call { method_name, .. } if method_name == "run").then_some(id)
        })
        .collect::<Vec<_>>();
    calls.sort_by_key(|&id| ctx.expr_range(id).start());
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let class = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = *class.kind(db) else {
        panic!("class");
    };
    let member_index = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "run")
        .expect("member")
        .member_index;
    let mut lambdas = Vec::new();
    ctx.refinements.begin_loop(loop_id, 0);
    for &call in &calls {
        let Expr::Call {
            args,
            receiver: Some(receiver),
            ..
        } = &ctx.bwsm.body.exprs[call]
        else {
            panic!("call");
        };
        let receiver = *receiver;
        let args = args.clone();
        lambdas.push(args[0]);
        crate::fixture::record(&mut ctx, receiver, class);
        ctx.in_progress
            .call_resolutions
            .insert(call, Some((owner, member_index)));
    }
    register_kotlin_lambda_args(
        &mut ctx,
        calls[1],
        &[lambdas[1]],
        Some(&InferTy::Resolved(class)),
    );
    resolve_lambda_args(&mut ctx, loop_id);
    resolve_lambda_args(&mut ctx, calls[0]);
    assert!(ctx.inline_loop_lambdas.is_empty());
    resolve_lambda_args(&mut ctx, calls[1]);
    assert_eq!(ctx.inline_loop_lambdas.len(), 1);
    assert!(ctx.inline_loop_lambdas.contains(&lambdas[1]));
    assert!(can_exit(&ctx, loop_id));
}

#[test]
fn residual_inline_receiver_fallback_needs_resolved_receiver_and_skips_value_arguments() {
    let source = r#"
        class C { inline fun run(n: Int, block: () -> Unit) {} }
        fun f(c: C) { while(true) { c.run(1, { break }) } }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { method_name, .. } if method_name == "run"));
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let Expr::Call { receiver: Some(receiver), args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("member call");
    };
    let receiver = *receiver;
    let args = args.clone();
    let lambda = args[1];
    let class = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
    ctx.refinements.begin_loop(loop_id, 0);
    register_kotlin_lambda_args(&mut ctx, call, &args, None);
    assert_eq!(ctx.loop_lambda_args.len(), 1);
    assert!(ctx.loop_lambda_args.contains(&lambda));
    resolve_lambda_args(&mut ctx, call);
    assert!(!ctx.inline_loop_lambdas.contains(&lambda));
    assert!(!can_exit(&ctx, loop_id));
    crate::fixture::record(&mut ctx, receiver, class);
    resolve_lambda_args(&mut ctx, call);
    assert_eq!(ctx.inline_loop_lambdas.len(), 1);
    assert!(ctx.inline_loop_lambdas.contains(&lambda));
    assert!(can_exit(&ctx, loop_id));
}

#[test]
fn residual_shared_destructuring_receiver_does_not_create_loop_exit() {
    let source = r#"
        class Pair(val a: Int, val b: Int) {
            operator fun component1() = a
            operator fun component2() = b
        }
        fun f(p: Pair) { while(true) { val (a, b) = p } }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let loop_id = expr(&ctx, |e| matches!(e, Expr::Loop { .. }));
    let accesses = ctx.bwsm.body.exprs.iter().filter_map(|(id, node)| match node {
        Expr::Call { receiver: Some(receiver), method_name, .. } if method_name == "component1" || method_name == "component2" => Some((id, *receiver)),
        _ => None,
    }).collect::<Vec<_>>();
    let [(_, first), (second_call, second)] = accesses.as_slice() else {
        panic!("two component calls");
    };
    let temporary = ctx.resolve_local(*first).expect("destructuring temporary");
    assert_eq!(ctx.resolve_local(*second), Some(temporary));
    // Share the two reads of the same lowered temporary in the HIR graph.
    let hir = std::sync::Arc::make_mut(&mut ctx.bwsm);
    let Expr::Call { receiver, .. } = &mut hir.body.exprs[*second_call] else {
        panic!("component call");
    };
    *receiver = Some(*first);
    assert!(!can_exit(&ctx, loop_id));
}
