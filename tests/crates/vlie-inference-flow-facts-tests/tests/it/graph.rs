// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which points of a body the flow reaches, and the state kept at the exits
//! of its expressions.

use vlie_hir_queries::Expr;
use vlie_inference_flow_facts::{FlowNodeId, InferenceFlow, Narrowing};
use vlie_salsa::TestDb;

use crate::support::{Structure, expr, flow, known, local, member};

/// The published facts at the exit of the expression with the given number.
fn exit_facts<'db>(
    flow: &InferenceFlow<'db>,
    index: u32,
) -> Option<Vec<(vlie_inference_flow_facts::NarrowTarget<'db>, Narrowing<'db>)>> {
    let (facts, _) = flow.normal_exit_facts(expr(index))?;
    Some(facts.into_vec())
}

#[test]
fn the_entry_of_a_body_is_reached_without_facts() {
    let db = TestDb::default();
    let flow = flow(db.db());
    assert!(flow.has_normal_flow());
    assert!(flow.reaches(flow.top()));
    assert_eq!(flow.facts().count(), 0);
    assert_eq!(flow.value_aliases().as_ref(), []);
}

#[test]
fn a_frozen_point_is_the_one_the_walk_was_at() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let current = flow.top();
    assert_eq!(flow.freeze_point(), current);
    assert_ne!(flow.top(), current);
}

/// Code after a `return` is analyzed with the facts before it, and no point
/// that follows it is reached.
#[test]
fn what_follows_an_abrupt_end_is_not_reached() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    let before = flow.freeze_point();
    flow.end_normal_flow();
    assert!(!flow.has_normal_flow());
    assert_eq!(known(&flow, &local(0)), [Narrowing::NotNull]);

    let after = flow.freeze_point();
    flow.narrow_target(&local(1), Narrowing::NotNull);
    assert!(!flow.reaches(after));
    assert!(!flow.has_normal_flow());
    assert!(flow.reaches(before));
    flow.end_normal_flow();
    assert!(!flow.has_normal_flow());
    flow.follow_point(before);
    assert!(flow.has_normal_flow());
}

#[test]
fn a_join_is_reached_if_either_path_is() {
    let db = TestDb::default();
    for (left_lives, right_lives) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut flow = flow(db.db());
        let live = flow.freeze_point();
        flow.end_normal_flow();
        let dead = flow.freeze_point();
        let pick = |lives| if lives { live } else { dead };
        let joined = flow.join_nodes(pick(left_lives), pick(right_lives));
        assert_eq!(
            flow.reaches(joined),
            left_lives || right_lives,
            "left: {left_lives}, right: {right_lives}"
        );
    }
}

/// A lambda passed on is typed later, when the walk knows more or less than
/// it did at the lambda.
#[test]
fn an_exit_keeps_the_facts_it_had_whatever_follows() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(1), &local(0));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.record_exit(expr(0));
    flow.clear_target(&local(0));
    flow.narrow_target(&local(2), Narrowing::Null);

    let (facts, aliases) = flow.normal_exit_facts(expr(0)).expect("a live exit");
    assert_eq!(facts.as_ref(), [(local(0), Narrowing::NotNull)]);
    assert_eq!(aliases.as_ref(), [(local(1), local(0))]);
}

#[test]
fn an_exit_lists_its_copies_in_the_order_they_were_made() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(3), &local(0));
    flow.alias(&local(1), &local(0));
    flow.alias(&local(2), &member(&local(1), "p"));
    flow.record_exit(expr(0));
    let (_, aliases) = flow.normal_exit_facts(expr(0)).expect("a live exit");
    assert_eq!(
        aliases.as_ref(),
        [
            (local(3), local(0)),
            (local(1), local(0)),
            (local(2), member(&local(0), "p")),
        ]
    );
}

#[test]
fn an_expression_has_exit_facts_once_it_completed_normally() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    assert_eq!(exit_facts(&flow, 0), None, "not attributed yet");
    assert!(!flow.dead_exit(expr(0)), "not attributed yet");

    flow.record_exit(expr(0));
    assert_eq!(exit_facts(&flow, 0), Some(Vec::new()));
    assert!(!flow.dead_exit(expr(0)));

    flow.end_normal_flow();
    flow.record_exit(expr(1));
    assert_eq!(exit_facts(&flow, 1), None, "a `return` has no normal exit");
    assert!(flow.dead_exit(expr(1)));
}

/// A postponed call is attributed a second time, when its types are known.
#[test]
fn attributing_an_expression_again_replaces_its_exit() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.record_exit(expr(0));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.record_exit(expr(0));
    assert_eq!(
        exit_facts(&flow, 0),
        Some(vec![(local(0), Narrowing::NotNull)])
    );
}

/// In `a || return` the right operand ends the flow. In dead code neither
/// operand does.
#[test]
fn the_right_operand_ends_the_flow_only_where_the_left_one_completes() {
    let db = TestDb::default();
    for (left, right, expected) in [
        (Some(true), Some(false), true),
        (Some(true), Some(true), false),
        (Some(false), Some(false), false),
        (Some(false), Some(true), false),
        (None, Some(false), false),
        (Some(true), None, false),
    ] {
        let mut flow = flow(db.db());
        let entry = flow.freeze_point();
        for (index, lives) in [(0, left), (1, right)] {
            flow.follow_point(entry);
            match lives {
                Some(true) => flow.record_exit(expr(index)),
                Some(false) => {
                    flow.end_normal_flow();
                    flow.record_exit(expr(index));
                }
                None => {}
            }
        }
        assert_eq!(
            flow.right_ends_normal_flow(expr(0), expr(1)),
            expected,
            "left: {left:?}, right: {right:?}"
        );
    }
}

/// `f { body }`, where `f` runs the lambda in place: the lambda's own exit is
/// where it was created, not where its body ended.
#[test]
fn an_invoked_lambda_keeps_the_exit_it_was_created_at() {
    let db = TestDb::default();
    for exit_known_before in [true, false] {
        let mut structure = Structure::default();
        let body = structure.add(Expr::Missing);
        let lambda = structure.lambda(body);
        let call = structure.call(&[lambda]);
        let mut flow = structure.flow(db.db(), call);
        flow.narrow_target(&local(0), Narrowing::NotNull);
        if exit_known_before {
            flow.record_exit(lambda);
            flow.narrow_target(&local(1), Narrowing::NotNull);
        }
        flow.record_invocation(lambda);
        flow.narrow_target(&local(2), Narrowing::NotNull);
        flow.record_exit(lambda);

        let (facts, _) = flow.normal_exit_facts(lambda).expect("a live exit");
        assert_eq!(
            facts.as_ref(),
            [(local(0), Narrowing::NotNull)],
            "exit known before: {exit_known_before}"
        );
    }
}

/// A lambda no call takes is only created, so its exit is the last one.
#[test]
fn a_lambda_outside_a_call_has_no_invocation() {
    let db = TestDb::default();
    let mut structure = Structure::default();
    let body = structure.add(Expr::Missing);
    let lambda = structure.lambda(body);
    let block = structure.block(&[lambda]);
    let mut flow = structure.flow(db.db(), block);
    flow.record_invocation(lambda);
    assert!(flow.normal_exit_facts(lambda).is_none());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.record_exit(lambda);
    let (facts, _) = flow.normal_exit_facts(lambda).expect("a live exit");
    assert_eq!(facts.as_ref(), [(local(0), Narrowing::NotNull)]);
}

/// A lambda body runs when it is called, so dead code around the literal
/// doesn't make the body dead.
#[test]
fn a_callable_is_entered_live_with_the_facts_around_it() {
    let db = TestDb::default();
    for lives in [true, false] {
        let mut flow = flow(db.db());
        flow.narrow_target(&local(0), Narrowing::NotNull);
        if !lives {
            flow.end_normal_flow();
        }
        let outside = flow.top();
        flow.enter_callable();
        assert!(flow.has_normal_flow(), "outside: {lives}");
        assert_eq!(known(&flow, &local(0)), [Narrowing::NotNull]);
        assert_eq!(flow.reaches(outside), lives);
    }
}

#[test]
fn a_lambda_completes_if_its_normal_exit_is_reached() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    assert_eq!(flow.lambda_outcomes(), []);

    let live = flow.freeze_point();
    flow.end_normal_flow();
    let dead = flow.freeze_point();
    flow.record_lambda_exit(expr(0), Some(live));
    flow.record_lambda_exit(expr(1), Some(dead));
    flow.record_lambda_exit(expr(2), None);
    let mut outcomes = flow.lambda_outcomes();
    outcomes.sort_by_key(|(lambda, _)| *lambda);
    assert_eq!(
        outcomes,
        [(expr(0), true), (expr(1), false), (expr(2), false)]
    );

    flow.record_lambda_exit(expr(2), Some(live));
    assert!(flow.lambda_outcomes().contains(&(expr(2), true)));
    assert_eq!(flow.lambda_outcomes().len(), 3);
}

/// Type a lambda body from `entry` and return its exit.
fn run_body<'db>(
    flow: &mut InferenceFlow<'db>,
    body: impl FnOnce(&mut InferenceFlow<'db>),
) -> (FlowNodeId, FlowNodeId) {
    flow.defer_continuation();
    flow.enter_callable();
    body(flow);
    let exit = flow.freeze_point();
    (flow.take_continuation(), exit)
}

/// The callee may not call the lambda at all, so what follows the call knows
/// what holds both with the body and without it.
#[test]
fn an_invocation_joins_the_body_with_the_code_around_the_call() {
    let db = TestDb::default();
    let (kept, written) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.narrow_target(&kept, Narrowing::NotNull);
    flow.narrow_target(&written, Narrowing::NotNull);
    let (entry, exit) = run_body(&mut flow, |body| {
        body.clear_target(&written);
        body.narrow_target(&local(2), Narrowing::NotNull);
    });
    flow.join_invocation_exit(entry, exit);
    assert!(flow.has_normal_flow());
    assert_eq!(
        flow.facts().collect::<Vec<_>>(),
        [(kept, Narrowing::NotNull)]
    );
}

/// The body was analyzed as if it ran. That doesn't bring the dead code after
/// the call back to life.
#[test]
fn an_invocation_in_dead_code_is_still_dead() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.end_normal_flow();
    let (entry, exit) = run_body(&mut flow, |body| {
        body.narrow_target(&local(1), Narrowing::NotNull);
        assert!(body.has_normal_flow());
    });
    assert!(flow.reaches(exit));
    flow.join_invocation_exit(entry, exit);
    assert!(!flow.has_normal_flow());
    assert_eq!(
        flow.facts().collect::<Vec<_>>(),
        [(local(0), Narrowing::NotNull)]
    );
}

/// A Java loop is left with the facts at its entry, which the walk freed of
/// what the loop writes, if something leaves it at all.
#[test]
fn a_java_loop_is_left_only_if_it_has_an_exit() {
    let db = TestDb::default();
    for exits in [true, false] {
        let mut flow = flow(db.db());
        flow.narrow_target(&local(0), Narrowing::NotNull);
        flow.defer_continuation();
        flow.narrow_target(&local(1), Narrowing::NotNull);
        flow.end_normal_flow();
        flow.leave_loop(exits);
        assert_eq!(flow.has_normal_flow(), exits, "exits: {exits}");
        assert_eq!(
            flow.facts().collect::<Vec<_>>(),
            [(local(0), Narrowing::NotNull)],
            "exits: {exits}"
        );
    }
}
