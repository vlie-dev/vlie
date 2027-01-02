// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Jumps out of a `try`, whose `finally` runs before they reach the loop.

use vlie_inference_flow_facts::{InferenceFlow, LoopJump, NarrowTarget, Narrowing};
use vlie_salsa::TestDb;

use super::{LOOP, inline, jump, non_null};
use crate::flow_state::branch;
use crate::support::{expr, flow, local, writes};

/// Walk `loop { try { body } finally { finally } }`, where the `finally`
/// writes `written`, and follow the exit of the loop.
fn jump_out_of_try<'db>(
    flow: &mut InferenceFlow<'db>,
    body: impl FnOnce(&mut InferenceFlow<'db>),
    finally: impl FnOnce(&mut InferenceFlow<'db>),
    written: &[NarrowTarget<'db>],
) {
    flow.begin_loop(expr(LOOP), 0);
    flow.begin_try();
    body(flow);
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    finally(flow);
    flow.finish_try_finally(&written.iter().cloned().collect());
    flow.finish_loop(expr(LOOP), &inline([]));
}

#[test]
fn a_break_takes_the_facts_of_the_finally_with_it() {
    let db = TestDb::default();
    let (in_body, written, in_finally) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    jump_out_of_try(
        &mut flow,
        |body| {
            body.narrow_target(&in_body, Narrowing::NotNull);
            body.narrow_target(&written, Narrowing::NotNull);
            jump(body, 0, LoopJump::Break);
        },
        |finally| {
            assert_eq!(non_null(finally), [], "an exception may come first");
            finally.clear_target(&written);
            finally.narrow_target(&in_finally, Narrowing::NotNull);
        },
        std::slice::from_ref(&written),
    );
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [in_body, in_finally]);
}

/// `try { break } finally { throw e }` never leaves the loop by the `break`.
#[test]
fn a_finally_that_ends_the_flow_cancels_the_jump() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    jump_out_of_try(
        &mut flow,
        |body| jump(body, 0, LoopJump::Break),
        InferenceFlow::end_normal_flow,
        &[],
    );
    assert!(!flow.has_normal_flow());
}

/// A jump of the `finally` itself has nothing left to run.
#[test]
fn a_jump_in_the_finally_leaves_with_its_own_facts() {
    let db = TestDb::default();
    let (before, after) = (local(0), local(1));
    let mut flow = flow(db.db());
    jump_out_of_try(
        &mut flow,
        |_| {},
        |finally| {
            finally.narrow_target(&before, Narrowing::NotNull);
            jump(finally, 0, LoopJump::Break);
            finally.narrow_target(&after, Narrowing::NotNull);
        },
        std::slice::from_ref(&before),
    );
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [before]);
}

#[test]
fn a_continue_out_of_a_try_passes_through_the_finally() {
    let db = TestDb::default();
    let (in_body, in_finally) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.begin_try();
    flow.narrow_target(&in_body, Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Continue);
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.narrow_target(&in_finally, Narrowing::NotNull);
    flow.finish_try_finally(&writes([]));
    assert!(!flow.has_normal_flow(), "the body never completes");
    flow.finish_loop_body(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [in_body, in_finally]);
}

#[test]
fn a_jump_out_of_a_try_without_a_finally_keeps_its_facts() {
    let db = TestDb::default();
    let (in_body, in_catch) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.begin_try();
    flow.narrow_target(&in_body, Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_try_body(&writes([]));
    flow.narrow_target(&in_catch, Narrowing::NotNull);
    flow.end_normal_flow();
    flow.finish_try_catch(&writes([&in_body]));
    flow.finish_try_without_finally();
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [in_body]);
}

#[test]
fn a_jump_in_a_catch_passes_through_the_finally() {
    let db = TestDb::default();
    let (in_catch, in_finally) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.begin_try();
    flow.end_normal_flow();
    flow.finish_try_body(&writes([]));
    flow.narrow_target(&in_catch, Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_try_catch(&writes([]));
    flow.begin_try_finally();
    flow.narrow_target(&in_finally, Narrowing::NotNull);
    flow.finish_try_finally(&writes([]));
    flow.finish_loop(expr(LOOP), &inline([]));
    assert_eq!(non_null(&flow), [in_catch, in_finally]);
}

/// The jump runs the inner `finally`, then the outer one, which sees what the
/// inner one left.
#[test]
fn a_jump_runs_every_finally_from_the_inside_out() {
    let db = TestDb::default();
    let (in_body, inner_only, outer_only, rewritten) = (local(0), local(1), local(2), local(3));
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.begin_try();
    flow.begin_try();
    flow.narrow_target(&in_body, Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.narrow_target(&inner_only, Narrowing::NotNull);
    flow.narrow_target(&rewritten, Narrowing::NotNull);
    flow.finish_try_finally(&writes([]));
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.clear_target(&rewritten);
    flow.narrow_target(&outer_only, Narrowing::NotNull);
    flow.finish_try_finally(&writes([&rewritten]));
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [in_body, inner_only, outer_only]);
}

/// An inner `try` without a `finally` still hands the jump to the outer one.
#[test]
fn a_jump_out_of_an_inner_try_still_runs_the_outer_finally() {
    let db = TestDb::default();
    for outer_completes in [true, false] {
        let in_finally = local(0);
        let mut flow = flow(db.db());
        flow.begin_loop(expr(LOOP), 0);
        flow.begin_try();
        flow.begin_try();
        jump(&mut flow, 0, LoopJump::Break);
        flow.finish_try_body(&writes([]));
        flow.finish_try_without_finally();
        flow.finish_try_body(&writes([]));
        flow.begin_try_finally();
        flow.narrow_target(&in_finally, Narrowing::NotNull);
        if !outer_completes {
            flow.end_normal_flow();
        }
        flow.finish_try_finally(&writes([]));
        flow.finish_loop(expr(LOOP), &inline([]));
        assert_eq!(flow.has_normal_flow(), outer_completes);
        if outer_completes {
            assert_eq!(non_null(&flow), [in_finally]);
        }
    }
}

/// The jump is over before the loop's own enclosing `try` is left.
#[test]
fn a_jump_does_not_run_the_finally_of_a_try_around_the_loop() {
    let db = TestDb::default();
    let (in_loop, in_inner_finally) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_try();
    jump_out_of_try(
        &mut flow,
        |body| {
            body.narrow_target(&in_loop, Narrowing::NotNull);
            jump(body, 0, LoopJump::Break);
        },
        |finally| finally.narrow_target(&in_inner_finally, Narrowing::NotNull),
        &[],
    );
    assert_eq!(flow.try_depth(), 1);
    assert_eq!(non_null(&flow), [in_loop, in_inner_finally]);
    flow.finish_try_body(&writes([]));
    flow.finish_try_without_finally();
}

/// Only the jumps that leave the `try` run its `finally`: one recorded before
/// it in the same loop is already on its way.
#[test]
fn a_jump_before_the_try_does_not_run_its_finally() {
    let db = TestDb::default();
    let (early, in_finally) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    branch(
        &mut flow,
        |then| {
            then.narrow_target(&early, Narrowing::NotNull);
            jump(then, 0, LoopJump::Break);
        },
        |_| {},
    );
    flow.begin_try();
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.narrow_target(&in_finally, Narrowing::NotNull);
    flow.end_normal_flow();
    flow.finish_try_finally(&writes([&early]));
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [early]);
}

/// A jump out of two loops runs the `finally` between them.
#[test]
fn a_labeled_jump_runs_the_finally_between_the_loops() {
    let db = TestDb::default();
    let (outer, inner) = (expr(10), expr(11));
    let in_finally = local(0);
    let mut flow = flow(db.db());
    flow.begin_loop(outer, 0);
    flow.begin_try();
    flow.begin_loop(inner, 0);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop(inner, &inline([]));
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.narrow_target(&in_finally, Narrowing::NotNull);
    flow.finish_try_finally(&writes([]));
    flow.finish_loop(outer, &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [in_finally]);
}
