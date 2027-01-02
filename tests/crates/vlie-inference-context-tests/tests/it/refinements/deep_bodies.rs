// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bodies far deeper than a call stack, and with many closures.

use std::sync::Arc;

use vlie_hir_queries::{Body, BodyWithSourceMap, Expr, ExprId, LiteralKind, function_body};
use vlie_inference_context::refinements::{
    collect_assigned_targets, compute_captured_mutated_locals,
};
use vlie_inference_flow_facts::NarrowTarget;

use super::{Needs, Scene, local_named};
use crate::support::{context, kotlin};

const DEPTH: usize = 10_000;

/// Wrap the root of `body` in `DEPTH` expressions that `wrap` makes. The
/// parser limits the depth of a source file, so the tests build the tree.
fn wrap_root<'db>(body: &mut Body<'db>, wrap: impl Fn(&mut Body<'db>, ExprId<'db>) -> Expr<'db>) {
    for _ in 0..DEPTH {
        let root = body.body_expr.expect("a body");
        let wrapped = wrap(body, root);
        body.body_expr = Some(body.exprs.alloc(wrapped));
    }
}

fn block<'db>(_: &mut Body<'db>, inner: ExprId<'db>) -> Expr<'db> {
    Expr::Block {
        stmts: Box::new([]),
        tail: Some(inner),
        label: None,
    }
}

fn branch<'db>(body: &mut Body<'db>, inner: ExprId<'db>) -> Expr<'db> {
    let condition = body.exprs.alloc(Expr::Literal(vlie_hir_queries::Literal {
        kind: LiteralKind::Bool(true),
    }));
    Expr::If {
        condition,
        then_branch: inner,
        else_branch: None,
    }
}

fn repeat<'db>(_: &mut Body<'db>, inner: ExprId<'db>) -> Expr<'db> {
    Expr::Loop {
        body: inner,
        step: None,
        label: None,
    }
}

#[test]
fn a_deep_tree_gives_up_the_places_it_assigns() {
    let (db, file) = kotlin("fun Any.f() { var x = 0; val g = { x++; this.p-- } }");
    let mut ctx = context(db.db(), file, 0);
    wrap_root(&mut Arc::make_mut(&mut ctx.bwsm).body, block);
    let (_, x) = local_named(db.db(), ctx.func, "x");
    let root = ctx.bwsm.body.body_expr.expect("a body");
    let assigned = collect_assigned_targets(&ctx, root);
    assert!(assigned.contains(&NarrowTarget::Local(x)));
    assert!(
        assigned
            .iter()
            .any(|place| matches!(place, NarrowTarget::Property { name, .. } if name == "p"))
    );
    assert_eq!(assigned.len(), 2);
    let captures = compute_captured_mutated_locals(db.db(), ctx.func, &ctx.bwsm);
    assert!(captures.reassigns(x, |_| false));
}

#[test]
fn deep_branches_and_loops_keep_the_order_of_writes() {
    let scene = Scene::new("var x = 0\nkeep { r1(x) }\nx = 1\nkeep { r2(x) }");
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    for (name, wrap) in [("branches", true), ("loops", false)] {
        let mut ctx = scene.context(owner);
        let bwsm: &mut BodyWithSourceMap<'_> = Arc::make_mut(&mut ctx.bwsm);
        if wrap {
            wrap_root(&mut bwsm.body, branch);
        } else {
            wrap_root(&mut bwsm.body, repeat);
        }
        ctx.captured_mutable_locals = compute_captured_mutated_locals(scene.db(), owner, &ctx.bwsm);
        let unstable: Vec<_> = super::reads(&ctx, Needs::SameValue)
            .into_iter()
            .filter(|(_, read)| ctx.local_read_unstable(owner, x, read, |_| false))
            .map(|(name, _)| name)
            .collect();
        // Each iteration declares x anew, so no loop repeats the write.
        assert_eq!(unstable, ["r1"], "{name}");
    }
}

#[test]
fn many_closures_and_writes_keep_their_order() {
    let count = 120;
    let statements: String = (0..count)
        .map(|index| format!("keep {{ r{index}(x) }}\nx = 1\n"))
        .collect();
    let scene = Scene::new(&format!("var x = 0\n{statements}keep {{ r{count}(x) }}"));
    assert_eq!(scene.unstable(Needs::SameValue).len(), count);
}

#[test]
fn deeply_nested_closures_each_count() {
    let depth = 60;
    let scene = Scene::new(&format!(
        "var x = 0\n{}r1(x){}\nx = 1",
        "keep { ".repeat(depth),
        " }".repeat(depth)
    ));
    let (owner, x) = local_named(scene.db(), scene.function(), "x");
    let ctx = scene.context(owner);
    let read = super::reads(&ctx, Needs::SameValue).remove(0).1;
    let closures: Vec<_> = function_body(scene.db(), owner)
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(closures.len(), depth);
    assert!(!ctx.local_read_unstable(owner, x, &read, |_| true));
    for &escaping in &closures {
        assert!(ctx.local_read_unstable(owner, x, &read, |closure| closure != escaping));
    }
}

#[test]
fn deeply_nested_objects_reach_the_local_of_the_body() {
    let depth = 30;
    let scene = Scene::new(&format!(
        "var x = 0\n{}r1(x); x = 1{}\nr2(x)",
        "object { init { ".repeat(depth),
        " } }".repeat(depth)
    ));
    assert_eq!(scene.unstable(Needs::SameValue), ["r1"]);
    assert_eq!(scene.untyped().writing_members(scene.db()).len(), depth);
}
