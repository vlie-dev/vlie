// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the published types say of a Kotlin body's flow: the calls that never
//! return, and the elvis operands that are always `null`.

use rustc_hash::FxHashSet;
use vlie_hir_queries::flow::{FlowEdgeKind, FlowPoint, flow_skeleton};
use vlie_hir_queries::{Expr, ExprId, HirNode, LoopJump, NonLocalLoopJump};
use vlie_inference_context::InferenceContext;
use vlie_salsa::Db;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use super::{int, java, kotlin};
use crate::support::{at, call_of, context, expr_where, finished, sources};

fn nothing(db: &dyn Db) -> Type<'_> {
    Type::new_never(db, Nullability::NotNull)
}

fn null(db: &dyn Db) -> Type<'_> {
    Type::new_never(db, Nullability::Nullable)
}

fn record<'db>(ctx: &mut InferenceContext<'db>, source: &str, ty: Type<'db>) {
    let expr = at(ctx, source);
    ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
}

/// Whether the flow of the finished walk never goes from the operand `left` to
/// the end of its elvis as a value.
fn is_always_null<'db>(ctx: InferenceContext<'db>, left: ExprId<'db>) -> bool {
    let (db, body) = (ctx.db, ctx.func);
    let result = finished(ctx);
    let skeleton = flow_skeleton(db, body);
    let point = FlowPoint::Exit(HirNode::Expr(left));
    let edges = result.typed_successors(&skeleton, point);
    let written = skeleton.successors(point);
    let of_value: Vec<_> = written
        .iter()
        .zip(&edges)
        .filter(|(edge, _)| edge.kind == FlowEdgeKind::NonNull)
        .collect();
    let [(_, typed)] = of_value[..] else {
        panic!("one way past the fallback");
    };
    typed.kind == FlowEdgeKind::Dead
}

/// A left operand of type `Nothing?` never gives the elvis its value.
#[test]
fn an_operand_that_is_only_null_never_gives_a_value() {
    let (db, file) = kotlin("fun f() { use(a() ?: b()) }");
    let int = int(&*db);
    let nullable = int.with_top_nullability(&*db, Nullability::Nullable);
    let parts = Box::new([int, null(&*db)]);
    let both = Type::new(&*db, TypeKind::Intersection(parts), Nullability::Nullable);
    for (left, always) in [
        (Some(null(&*db)), true),
        (Some(both), true),
        (Some(nullable), false),
        (Some(int), false),
        (Some(Type::new_error(&*db)), false),
        (None, false),
    ] {
        let mut ctx = context(&*db, file, 0);
        record(&mut ctx, "a() ?: b()", int);
        if let Some(left) = left {
            record(&mut ctx, "a()", left);
        }
        let operand = at(&ctx, "a()");
        assert_eq!(is_always_null(ctx, operand), always, "{left:?}");
    }
}

/// K2 takes the operand's type from before its call was completed, so a call
/// that waited for its target proves nothing, unless the whole elvis has the
/// type `Nothing`.
#[test]
fn a_postponed_operand_is_only_null_when_the_elvis_never_returns() {
    let (db, file) = kotlin("fun f() { use(a() ?: b()) }");
    for (postponed, whole, always) in [
        (true, int(&*db), false),
        (true, nothing(&*db), true),
        (false, int(&*db), true),
        (false, nothing(&*db), true),
    ] {
        let mut ctx = context(&*db, file, 0);
        record(&mut ctx, "a()", null(&*db));
        record(&mut ctx, "a() ?: b()", whole);
        let operand = at(&ctx, "a()");
        if postponed {
            ctx.postponed_branch_results.insert(operand);
        }
        assert_eq!(
            is_always_null(ctx, operand),
            always,
            "{postponed} {whole:?}"
        );
    }
}

/// An annotation is no value of its own: what it stands on was postponed.
#[test]
fn an_annotated_operand_is_postponed_with_its_call() {
    let (db, file) = kotlin("fun f() { use((@S a()) ?: b()) }\nannotation class S");
    let mut ctx = context(&*db, file, 0);
    let elvis = expr_where(&ctx, |expr| matches!(expr, Expr::Elvis { .. }));
    let Expr::Elvis { expr: operand, .. } = ctx.bwsm.body.exprs[elvis] else {
        unreachable!("an elvis")
    };
    let call = call_of(&ctx, "a");
    assert_ne!(operand, call);
    for (expr, ty) in [
        (operand, null(&*db)),
        (call, null(&*db)),
        (elvis, int(&*db)),
    ] {
        ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
    }
    ctx.postponed_branch_results.insert(call);
    assert!(!is_always_null(ctx, operand));
}

/// The sources of the expressions that never complete, after every one of
/// `typed` was given the type `Nothing`.
fn never_complete(source: &str, typed: &[&str], others: &[&str]) -> Vec<String> {
    let (db, file) = kotlin(source);
    let mut ctx = context(&*db, file, 0);
    for source in typed {
        record(&mut ctx, source, nothing(&*db));
    }
    for source in others {
        record(&mut ctx, source, int(&*db));
    }
    let result = finished(ctx);
    sources(
        &context(&*db, file, 0),
        result.dead_normal_exits().iter().copied(),
    )
}

/// An operation of type `Nothing` never gives a value. A branch or a block of
/// that type only has the completion of its parts.
#[test]
fn an_operation_of_type_nothing_never_completes() {
    let source = "fun f(c: Boolean, n: Int) {
        use(fail(), other(), n, n + 1, if (c) n else 2, n as Int, { 3 })
    }";
    let typed = [
        "fail()",
        "n + 1",
        "if (c) n else 2",
        "n as Int",
        "{ 3 }",
        "3",
    ];
    let dead = never_complete(source, &typed, &["other()"]);
    assert_eq!(dead, ["fail()", "n + 1", "n as Int"]);
}

/// The value of a nullable `Nothing?` is `null`, which is one.
#[test]
fn an_operation_that_gives_null_completes() {
    let (db, file) = kotlin("fun f() { a() }");
    let mut ctx = context(&*db, file, 0);
    record(&mut ctx, "a()", null(&*db));
    assert!(finished(ctx).dead_normal_exits().is_empty());
}

/// kotlinc leaves a call on a receiver it can't type unresolved, whose type
/// is no proof that it never returns.
#[test]
fn a_call_on_an_untyped_receiver_is_no_proof() {
    for (receiver, dead) in [("typed", true), ("error", false), ("none", false)] {
        let (db, file) = kotlin("fun f(a: A) { a.fail() }\nclass A");
        let mut ctx = context(&*db, file, 0);
        record(&mut ctx, "a.fail()", nothing(&*db));
        match receiver {
            "typed" => record(&mut ctx, "a", int(&*db)),
            "error" => record(&mut ctx, "a", Type::new_error(&*db)),
            _ => {}
        }
        let call = at(&ctx, "a.fail()");
        let found = finished(ctx).dead_normal_exits().to_vec();
        assert_eq!(found, if dead { vec![call] } else { vec![] }, "{receiver}");
    }
}

/// `each { break }` of type `Nothing` leaves through the loop: the code after
/// the loop is reached, although the call never returns. A literal under any
/// number of annotated expressions is the same argument.
#[test]
fn a_call_that_leaves_through_a_loop_is_not_dead() {
    for argument in ["({ break })", "(@S { break })", "(@S() (@S { break }))"] {
        let source = format!("fun f() {{ while (c()) {{ each{argument}; fail() }} }}");
        let source = format!("{source}\nannotation class S");
        let (db, file) = kotlin(&source);
        let mut ctx = context(&*db, file, 0);
        let (each, fail) = (call_of(&ctx, "each"), call_of(&ctx, "fail"));
        for call in [each, fail] {
            ctx.in_progress
                .record_expr(call, InferTy::Resolved(nothing(&*db)));
        }
        let lambda = expr_where(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
        let jump = at(&ctx, "break");
        let owner = ctx.refinements.jump_owner(jump).expect("the loop");
        ctx.refinements.begin_loop(owner, 0);
        let crossed = smallvec::smallvec![lambda];
        ctx.refinements
            .record_loop_jump(0, jump, crossed, LoopJump::Break);
        let transparent = FxHashSet::from_iter([lambda]);
        ctx.refinements.finish_loop(owner, &transparent);
        let result = finished(ctx);
        let left = NonLocalLoopJump {
            source: jump,
            target: owner,
            kind: LoopJump::Break,
        };
        assert_eq!(result.nonlocal_loop_jumps(lambda), [left], "{argument}");
        assert_eq!(result.dead_normal_exits(), [fail], "{argument}");
    }
}

/// JLS 14.22 decides the completion of Java code from its form, never from a
/// type.
#[test]
fn a_type_says_nothing_of_the_flow_of_a_java_body() {
    let (db, file) = java("class A { void f() { fail(); } }");
    let mut ctx = context(&*db, file, 0);
    record(&mut ctx, "fail()", nothing(&*db));
    let result = finished(ctx);
    assert!(result.dead_normal_exits().is_empty());
    assert!(!result.has_extras());
}
