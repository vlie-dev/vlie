// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Jumps that stay in the body of the loop.

use vlie_inference_flow_facts::{LoopJump, Narrowing};
use vlie_salsa::TestDb;

use super::{JUMP, LOOP, inline, jump, non_null};
use crate::flow_state::{branch, true_implies};
use crate::support::{binding, expr, flow, local};

/// `while (c) { .. }` lowers to a loop that first breaks where `c` is false,
/// so what follows it knows the entry facts.
#[test]
fn a_loop_that_tests_first_is_left_with_the_facts_of_the_test() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.begin_loop(expr(LOOP), 0);
    branch(
        &mut flow,
        |test| {
            test.narrow_target(&local(1), Narrowing::NotNull);
            jump(test, 0, LoopJump::Break);
        },
        |_| {},
    );
    flow.narrow_target(&local(2), Narrowing::NotNull);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0), local(1)]);
}

#[test]
fn a_loop_without_an_exit_ends_the_flow() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(!flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)], "dead code knows the entry");
}

#[test]
fn a_loop_is_left_with_what_every_break_knows() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    branch(
        &mut flow,
        |first| {
            first.narrow_target(&local(1), Narrowing::NotNull);
            jump(first, 0, LoopJump::Break);
        },
        |_| {},
    );
    flow.narrow_target(&local(2), Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)]);
}

#[test]
fn a_continue_does_not_leave_the_loop() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    branch(
        &mut flow,
        |skip| {
            skip.clear_target(&local(0));
            jump(skip, 0, LoopJump::Continue);
        },
        |_| {},
    );
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert_eq!(non_null(&flow), [local(0)]);
}

#[test]
fn a_loop_with_a_continue_as_its_only_jump_has_no_exit() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    jump(&mut flow, 0, LoopJump::Continue);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(!flow.has_normal_flow());
}

#[test]
fn a_jump_in_dead_code_is_no_exit() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.end_normal_flow();
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(!flow.has_normal_flow());
}

/// The condition of `do { .. } while (c)` runs after the body and after each
/// `continue`.
#[test]
fn a_do_while_condition_knows_what_the_body_and_every_continue_do() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    branch(
        &mut flow,
        |skip| {
            skip.narrow_target(&local(1), Narrowing::NotNull);
            jump(skip, 0, LoopJump::Continue);
        },
        |_| {},
    );
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.narrow_target(&local(2), Narrowing::NotNull);
    flow.finish_loop_body(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0), local(1)]);

    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert_eq!(non_null(&flow), [local(0), local(1)]);
}

#[test]
fn a_continue_alone_reaches_the_do_while_condition() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Continue);
    flow.finish_loop_body(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)]);
}

/// A `break` in the body leaves without the condition.
#[test]
fn a_body_that_only_breaks_leaves_the_do_while_condition_dead() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.narrow_target(&local(0), Narrowing::NotNull);
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop_body(expr(LOOP), &inline([]));
    assert!(!flow.has_normal_flow());
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)]);
}

#[test]
fn a_do_while_body_hands_its_continues_on_once() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    jump(&mut flow, 0, LoopJump::Continue);
    flow.finish_loop_body(expr(LOOP), &inline([]));
    flow.end_normal_flow();
    flow.finish_loop_body(expr(LOOP), &inline([]));
    assert!(!flow.has_normal_flow());
}

/// The walk ends the implications about what the loop writes before it
/// enters the loop, and no exit brings them back.
#[test]
fn a_loop_is_left_with_the_implications_every_break_knows() {
    let db = TestDb::default();
    let (written, stable) = (local(2), local(3));
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), true_implies(&written));
    flow.record_implications(binding(1), true_implies(&stable));
    flow.clear_target(&written);
    flow.begin_loop(expr(LOOP), 0);
    branch(&mut flow, |test| jump(test, 0, LoopJump::Break), |_| {});
    flow.record_implications(binding(4), true_implies(&stable));
    jump(&mut flow, 0, LoopJump::Break);
    flow.finish_loop(expr(LOOP), &inline([]));
    assert_eq!(flow.implications_for(&local(0)), None);
    assert_eq!(
        flow.implications_for(&local(1)),
        Some(&true_implies(&stable))
    );
    assert_eq!(flow.implications_for(&local(4)), None);
}

/// A labeled jump of the inner loop takes its facts to the outer one.
#[test]
fn a_labeled_jump_reaches_the_loop_it_names() {
    let db = TestDb::default();
    let (outer, inner) = (expr(10), expr(11));
    for (kind, leaves) in [(LoopJump::Break, true), (LoopJump::Continue, false)] {
        let mut flow = flow(db.db());
        flow.begin_loop(outer, 0);
        flow.narrow_target(&local(0), Narrowing::NotNull);
        flow.begin_loop(inner, 0);
        flow.narrow_target(&local(1), Narrowing::NotNull);
        jump(&mut flow, 0, kind);
        flow.finish_loop(inner, &inline([]));
        assert!(
            !flow.has_normal_flow(),
            "{kind:?}: nothing leaves the inner loop"
        );

        flow.finish_loop_body(outer, &inline([]));
        assert_eq!(flow.has_normal_flow(), !leaves, "{kind:?}");
        flow.end_normal_flow();
        flow.finish_loop(outer, &inline([]));
        assert_eq!(flow.has_normal_flow(), leaves, "{kind:?}");
        if leaves {
            assert_eq!(non_null(&flow), [local(0), local(1)]);
        }
    }
}

#[test]
fn a_jump_to_a_loop_that_is_not_active_is_ignored() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    flow.record_loop_jump(1, expr(JUMP), smallvec::SmallVec::new(), LoopJump::Break);
    assert!(flow.has_normal_flow());
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(!flow.has_normal_flow());
}

#[test]
fn finishing_without_an_active_loop_keeps_the_flow() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.finish_loop_body(expr(LOOP), &inline([]));
    flow.finish_loop(expr(LOOP), &inline([]));
    assert!(flow.has_normal_flow());
    assert_eq!(non_null(&flow), [local(0)]);
}
