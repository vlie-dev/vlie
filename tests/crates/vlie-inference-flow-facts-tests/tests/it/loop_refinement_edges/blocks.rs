// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's labeled blocks and switches, which a `break` or a `yield` leaves.

use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    Body, Expr, ExprId, MatchArm, Pat, file_functions,
    flow::{FlowSkeleton, flow_skeleton},
    function_body,
};
use vlie_inference_flow_facts::{InferenceFlow, LoopJump, Narrowing};
use vlie_salsa::{Db, TestDb};

use super::{LOOP, inline, jump, non_null};
use crate::flow_state::branch;
use crate::support::{Structure, expr, flow, local, writes};

#[test]
fn a_block_is_left_at_its_end_and_by_every_break() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    branch(
        &mut flow,
        |leave| {
            leave.clear_target(&local(1));
            jump(leave, 0, LoopJump::Break);
        },
        |_| {},
    );
    flow.narrow_target(&local(2), Narrowing::NotNull);
    flow.finish_block(expr(LOOP));
    assert!(flow.has_normal_flow());
    assert!(!flow.has_active_loop());
    assert_eq!(non_null(&flow), [local(0)]);
}

#[test]
fn a_block_without_a_break_ends_as_its_statements_do() {
    let db = TestDb::default();
    for completes in [true, false] {
        let mut flow = flow(db.db());
        flow.begin_loop(expr(LOOP), 0);
        flow.narrow_target(&local(0), Narrowing::NotNull);
        if !completes {
            flow.end_normal_flow();
        }
        flow.finish_block(expr(LOOP));
        assert_eq!(flow.has_normal_flow(), completes);
        assert_eq!(non_null(&flow), [local(0)], "completes: {completes}");
    }
}

#[test]
fn a_block_that_only_breaks_is_left_with_the_facts_of_the_break() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Break);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.finish_block(expr(LOOP));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)]);
}

fn switch<'db>(db: &'db dyn Db, default: bool) -> (InferenceFlow<'db>, ExprId<'db>) {
    let mut body = Body::default();
    let scrutinee = body.exprs.alloc(Expr::Missing);
    let arm = body.exprs.alloc(Expr::Missing);
    let pat = body.pats.alloc(if default {
        Pat::Wild
    } else {
        Pat::Literal(scrutinee)
    });
    let id = body.exprs.alloc(Expr::Match {
        scrutinee,
        arms: Box::new([MatchArm {
            pat,
            guard: None,
            body: arm,
            falls_through: false,
        }]),
        is_expression: false,
    });
    body.body_expr = Some(id);
    let skeleton = FlowSkeleton::of_raw_body(&body, false);
    (
        InferenceFlow::with_skeleton(db, ClassViewKey::POOL, std::sync::Arc::new(skeleton)),
        id,
    )
}

#[test]
fn an_exhaustive_switch_whose_arm_returns_has_no_bypass() {
    let db = TestDb::default();
    for (default, required) in [(true, false), (false, true), (true, true), (false, false)] {
        let (mut flow, id) = switch(db.db(), default);
        flow.begin_switch(id, 0, required);
        assert!(flow.has_normal_flow(), "the arm's dispatch remains live");
        flow.defer_continuation();
        flow.end_normal_flow();
        flow.finish_alternative();
        flow.finish_switch(id);
        assert_eq!(flow.has_normal_flow(), !(default || required));
    }
}

#[test]
fn an_exhaustive_switch_that_only_yields_joins_its_actual_exits() {
    let db = TestDb::default();
    let mut body = Body::default();
    let scrutinee = body.exprs.alloc(Expr::Missing);
    let literal = body.exprs.alloc(Expr::Missing);
    let first = body.pats.alloc(Pat::Literal(literal));
    let default = body.pats.alloc(Pat::Wild);
    let yields = [first, default].map(|_| {
        let value = body.exprs.alloc(Expr::Missing);
        body.exprs.alloc(Expr::Yield { value })
    });
    let id = body.exprs.alloc(Expr::Match {
        scrutinee,
        arms: Box::new([first, default].map(|pat| MatchArm {
            pat,
            guard: None,
            body: if pat == first { yields[0] } else { yields[1] },
            falls_through: false,
        })),
        is_expression: true,
    });
    body.body_expr = Some(id);
    let skeleton = FlowSkeleton::of_raw_body(&body, false);
    let mut flow =
        InferenceFlow::with_skeleton(db.db(), ClassViewKey::POOL, std::sync::Arc::new(skeleton));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.begin_switch(id, 0, true);
    for (differing, source) in [1, 2].into_iter().zip(yields) {
        flow.defer_continuation();
        flow.clear_target(&local(0));
        flow.narrow_target(&local(3), Narrowing::NotNull);
        flow.narrow_target(&local(differing), Narrowing::NotNull);
        assert_eq!(flow.loop_target(source), Some((0, 0)));
        flow.record_loop_jump(0, source, smallvec::SmallVec::new(), LoopJump::Break);
        flow.end_normal_flow();
        flow.finish_alternative();
    }
    flow.finish_switch(id);
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(3)]);
}

#[test]
fn fallthrough_enters_the_next_group_without_bypassing_its_return() {
    let db = TestDb::default();
    let (mut flow, id) = switch(db.db(), true);
    flow.begin_switch(id, 0, false);
    flow.defer_continuation();
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.join_continuation();
    flow.defer_continuation();
    flow.end_normal_flow();
    flow.finish_alternative();
    flow.finish_switch(id);
    assert!(!flow.has_normal_flow());
}

#[test]
fn a_break_out_of_a_block_runs_the_finally_on_its_way() {
    let db = TestDb::default();
    for completes in [true, false] {
        let mut flow = flow(db.db());
        flow.begin_loop(expr(LOOP), 0);
        flow.begin_try();
        jump(&mut flow, 0, LoopJump::Break);
        flow.finish_try_body(&writes([]));
        flow.begin_try_finally();
        flow.narrow_target(&local(0), Narrowing::NotNull);
        if !completes {
            flow.end_normal_flow();
        }
        flow.finish_try_finally(&writes([]));
        flow.finish_block(expr(LOOP));
        assert_eq!(flow.has_normal_flow(), completes);
        assert_eq!(non_null(&flow), [local(0)], "completes: {completes}");
    }
}

#[test]
fn a_break_leaves_the_block_it_names_and_not_the_one_inside() {
    let db = TestDb::default();
    let (outer, inner) = (expr(10), expr(11));
    let mut flow = flow(db.db());
    flow.begin_loop(outer, 0);
    flow.begin_loop(inner, 0);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_block(inner);
    assert!(!flow.has_normal_flow());
    flow.finish_block(outer);
    assert!(flow.has_normal_flow());
}

#[test]
fn finishing_a_block_that_is_not_active_keeps_the_flow() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.finish_block(expr(LOOP));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)]);
}

/// A statement `switch` inside the expression has no value to take.
#[test]
fn a_yield_names_the_switch_expression_it_gives_a_value_to() {
    let (mut db, file) = TestDb::single_java(
        "class A { int f(int k) { return switch (k) { default: \
         switch (k) { default: if (k == 1) break; yield 1; } yield 2; }; } }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = file_functions(db, file)[0];
    let source = function_body(db, func);
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let mut flow = InferenceFlow::with_skeleton(db, view, flow_skeleton(db, func));
    let (mut value, mut statement) = (None, None);
    let (mut yields, mut breaks) = (Vec::new(), Vec::new());
    for (id, node) in source.body.exprs.iter() {
        match node {
            Expr::Match {
                is_expression: true,
                ..
            } => value = Some(id),
            Expr::Match { .. } => statement = Some(id),
            Expr::Yield { .. } => yields.push(id),
            Expr::Break { .. } => breaks.push(id),
            _ => {}
        }
    }
    assert!(value.is_some() && statement.is_some());
    assert_eq!((yields.len(), breaks.len()), (2, 1));
    for jump in &yields {
        assert_eq!(flow.jump_owner(*jump), value);
    }
    assert_eq!(flow.jump_owner(breaks[0]), statement);

    flow.begin_loop(value.expect("checked above"), 0);
    flow.begin_loop(statement.expect("checked above"), 0);
    assert_eq!(flow.loop_target(yields[0]), Some((0, 0)));
    assert_eq!(flow.loop_target(breaks[0]), Some((1, 0)));
}

#[test]
fn a_yield_outside_a_switch_expression_names_nothing() {
    let db = TestDb::default();
    let mut structure = Structure::default();
    let value = structure.add(Expr::Missing);
    let jump = structure.add(Expr::Yield { value });
    let flow = structure.flow(db.db(), jump);
    assert_eq!(flow.jump_owner(jump), None);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "an inner loop ends first")]
fn an_outer_block_does_not_end_before_an_inner_one() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(0), 0);
    flow.begin_loop(expr(1), 0);
    flow.finish_block(expr(0));
}

/// No Java jump continues a block, and a loop around it keeps its own jumps.
#[test]
fn a_loop_around_a_block_collects_its_own_jumps() {
    let db = TestDb::default();
    let (outer, block) = (expr(10), expr(11));
    let mut flow = flow(db.db());
    flow.begin_loop(outer, 0);
    flow.begin_loop(block, 0);
    branch(
        &mut flow,
        |leave| {
            leave.narrow_target(&local(0), Narrowing::NotNull);
            jump(leave, 0, LoopJump::Break);
        },
        |_| {},
    );
    flow.finish_block(block);
    assert_eq!(non_null(&flow), []);
    flow.end_normal_flow();
    flow.finish_loop(outer, &inline([]));
    assert_eq!(non_null(&flow), [local(0)]);
}
