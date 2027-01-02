// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checkpoints, which undo a rejected trial of a call.

use vlie_inference_flow_facts::Narrowing;
use vlie_salsa::TestDb;

use super::{all_facts, true_implies};
use crate::support::{binding, expr, flow, local, writes};

#[test]
fn restoring_undoes_every_change_of_the_trial() {
    let db = TestDb::default();
    let (source, copy, other) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    flow.narrow_target(&source, Narrowing::NotNull);
    flow.record_implications(binding(3), true_implies(&other));

    let point = flow.top();
    let checkpoint = flow.checkpoint();
    flow.narrow_target(&source, Narrowing::Null);
    flow.narrow_target(&other, Narrowing::NotNull);
    flow.clear_target(&other);
    flow.clear_target(&source);
    flow.freeze_point();
    flow.end_normal_flow();
    flow.restore(checkpoint);

    assert_eq!(flow.top(), point);
    assert!(flow.has_normal_flow());
    assert_eq!(flow.representative(&copy), source);
    assert_eq!(all_facts(db.db(), &flow), [(source, Narrowing::NotNull)]);
    assert_eq!(
        flow.implications_for(&local(3)),
        Some(&true_implies(&other))
    );
}

/// The trial may be rejected in the middle of a branch, a `try` or a loop it
/// started.
#[test]
fn restoring_leaves_the_regions_the_trial_entered() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_try();
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.defer_continuation();
    flow.clear_target(&local(0));

    let checkpoint = flow.checkpoint();
    flow.defer_continuation();
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.defer_continuation();
    flow.begin_try();
    flow.begin_loop(expr(0), 0);
    assert_eq!(flow.try_depth(), 2);
    flow.restore(checkpoint);

    assert_eq!(flow.try_depth(), 1);
    assert!(!flow.has_active_loop());
    assert_eq!(all_facts(db.db(), &flow), []);
    flow.follow_continuation();
    assert_eq!(
        all_facts(db.db(), &flow),
        [(local(0), Narrowing::NotNull)],
        "the point saved before the trial comes back next"
    );
    flow.finish_try_body(&writes([]));
    flow.finish_try_without_finally();
    assert_eq!(flow.try_depth(), 0);
}

#[test]
fn a_loop_started_before_the_trial_stays_active() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(0), 0);
    let checkpoint = flow.checkpoint();
    flow.begin_loop(expr(1), 0);
    flow.restore(checkpoint);
    assert!(flow.has_active_loop());
    flow.finish_loop(expr(0), &rustc_hash::FxHashSet::default());
    assert!(!flow.has_active_loop());
}

#[test]
fn trials_nest() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let outer = flow.checkpoint();
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.freeze_point();
    let inner = flow.checkpoint();
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.freeze_point();
    flow.restore(inner);
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
    flow.restore(outer);
    assert_eq!(all_facts(db.db(), &flow), []);
}

/// A trial runs before the expressions it covers are attributed, so what the
/// walk publishes about them can't be part of one.
#[cfg(debug_assertions)]
mod published {
    use super::{TestDb, expr, flow};

    #[test]
    #[should_panic(expected = "a trial attributes no expression")]
    fn no_exit_is_recorded_in_a_trial() {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        let checkpoint = flow.checkpoint();
        flow.record_exit(expr(0));
        flow.restore(checkpoint);
    }

    #[test]
    #[should_panic(expected = "a trial attributes no lambda")]
    fn no_lambda_is_completed_in_a_trial() {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        let checkpoint = flow.checkpoint();
        flow.record_lambda_exit(expr(0), None);
        flow.restore(checkpoint);
    }

    #[test]
    #[should_panic(expected = "a trial completes no loop")]
    fn no_loop_with_a_jump_out_of_a_lambda_is_finished_in_a_trial() {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        let checkpoint = flow.checkpoint();
        flow.begin_loop(expr(0), 0);
        flow.record_loop_jump(
            0,
            expr(1),
            smallvec::smallvec![expr(2)],
            vlie_inference_flow_facts::LoopJump::Break,
        );
        flow.finish_loop(expr(0), &std::iter::once(expr(2)).collect());
        flow.restore(checkpoint);
    }
}
