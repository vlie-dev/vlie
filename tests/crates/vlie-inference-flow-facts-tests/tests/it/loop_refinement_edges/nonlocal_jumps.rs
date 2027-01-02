// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Jumps out of a lambda, which take place only if its call runs the lambda
//! in place.

use smallvec::SmallVec;
use vlie_hir_queries::NonLocalLoopJump;
use vlie_inference_flow_facts::{InferenceFlow, LoopJump, Narrowing};
use vlie_salsa::TestDb;

use super::{JUMP, LOOP, inline, non_null};
use crate::support::{expr, flow, local};

const OUTER_LAMBDA: u32 = 20;
const INNER_LAMBDA: u32 = 21;

/// Jump to the loop active at `depth` out of `lambdas`.
fn jump_from(
    flow: &mut InferenceFlow<'_>,
    depth: usize,
    source: u32,
    lambdas: &[u32],
    kind: LoopJump,
) {
    let crossed: SmallVec<_> = lambdas.iter().map(|&lambda| expr(lambda)).collect();
    flow.record_loop_jump(depth, expr(source), crossed, kind);
}

fn remembered<'db>(source: u32, target: u32, kind: LoopJump) -> NonLocalLoopJump<'db> {
    NonLocalLoopJump {
        source: expr(source),
        target: expr(target),
        kind,
    }
}

/// Until its call is resolved nobody knows whether a lambda runs in place, so
/// that is asked when the loop ends, of every lambda the jump leaves.
#[test]
fn a_break_out_of_lambdas_leaves_the_loop_only_if_all_run_in_place() {
    let db = TestDb::default();
    for (transparent, leaves) in [
        (inline([OUTER_LAMBDA, INNER_LAMBDA]), true),
        (inline([OUTER_LAMBDA]), false),
        (inline([INNER_LAMBDA]), false),
        (inline([]), false),
    ] {
        let mut flow = flow(db.db());
        flow.begin_loop(expr(LOOP), 0);
        flow.narrow_target(&local(0), Narrowing::NotNull);
        jump_from(
            &mut flow,
            0,
            JUMP,
            &[OUTER_LAMBDA, INNER_LAMBDA],
            LoopJump::Break,
        );
        flow.finish_loop(expr(LOOP), &transparent);
        assert_eq!(flow.has_normal_flow(), leaves, "{transparent:?}");

        let jumps = flow.into_nonlocal_loop_jumps();
        assert_eq!(jumps.is_empty(), !leaves, "{transparent:?}");
        if leaves {
            let jump = [remembered(JUMP, LOOP, LoopJump::Break)];
            for lambda in [OUTER_LAMBDA, INNER_LAMBDA] {
                assert_eq!(
                    jumps.get(expr(lambda)).map(AsRef::as_ref),
                    Some(&jump[..]),
                    "lambda {lambda}"
                );
            }
        }
    }
}

#[test]
fn a_continue_out_of_a_lambda_reaches_the_do_while_condition_if_it_runs_in_place() {
    let db = TestDb::default();
    for (transparent, continues) in [(inline([INNER_LAMBDA]), true), (inline([]), false)] {
        let mut flow = flow(db.db());
        flow.begin_loop(expr(LOOP), 0);
        flow.narrow_target(&local(0), Narrowing::NotNull);
        jump_from(&mut flow, 0, JUMP, &[INNER_LAMBDA], LoopJump::Continue);
        flow.narrow_target(&local(1), Narrowing::NotNull);
        flow.finish_loop_body(expr(LOOP), &transparent);
        let expected = if continues {
            vec![local(0)]
        } else {
            vec![local(0), local(1)]
        };
        assert_eq!(non_null(&flow), expected, "{transparent:?}");
        flow.finish_loop(expr(LOOP), &transparent);
        let jumps = flow.into_nonlocal_loop_jumps();
        assert_eq!(jumps.is_empty(), !continues, "{transparent:?}");
        if continues {
            assert_eq!(
                jumps.get(expr(INNER_LAMBDA)).map(AsRef::as_ref),
                Some(&[remembered(JUMP, LOOP, LoopJump::Continue)][..])
            );
        }
    }
}

/// A `while` tests its condition at the top, so a `continue` changes no facts
/// there, but the control flow graph still needs its edge.
#[test]
fn a_continue_of_a_while_loop_is_published_without_leaving_it() {
    let db = TestDb::default();
    for (transparent, published) in [(inline([INNER_LAMBDA]), true), (inline([]), false)] {
        let mut flow = flow(db.db());
        flow.begin_loop(expr(LOOP), 0);
        jump_from(&mut flow, 0, JUMP, &[INNER_LAMBDA], LoopJump::Continue);
        flow.finish_loop(expr(LOOP), &transparent);
        assert!(!flow.has_normal_flow());
        let jumps = flow.into_nonlocal_loop_jumps();
        let expected = [remembered(JUMP, LOOP, LoopJump::Continue)];
        assert_eq!(
            jumps.get(expr(INNER_LAMBDA)).map(AsRef::as_ref),
            published.then_some(&expected[..])
        );
    }
}

#[test]
fn a_jump_inside_the_loop_body_is_not_published() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_loop(expr(LOOP), 0);
    jump_from(&mut flow, 0, JUMP, &[], LoopJump::Break);
    jump_from(&mut flow, 0, JUMP + 1, &[], LoopJump::Continue);
    flow.finish_loop(expr(LOOP), &inline([INNER_LAMBDA]));
    assert!(flow.into_nonlocal_loop_jumps().is_empty());
}

/// A lambda that is typed twice meets its jump twice.
#[test]
fn a_lambda_publishes_each_of_its_jumps_once() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let (outer, inner) = (30, 31);
    flow.begin_loop(expr(outer), 0);
    flow.begin_loop(expr(inner), 0);
    jump_from(&mut flow, 1, JUMP, &[INNER_LAMBDA], LoopJump::Break);
    jump_from(&mut flow, 1, JUMP, &[INNER_LAMBDA], LoopJump::Break);
    jump_from(&mut flow, 1, JUMP + 1, &[INNER_LAMBDA], LoopJump::Break);
    jump_from(&mut flow, 0, JUMP + 2, &[INNER_LAMBDA], LoopJump::Continue);
    let transparent = inline([INNER_LAMBDA]);
    flow.finish_loop(expr(inner), &transparent);
    flow.finish_loop(expr(outer), &transparent);

    let jumps = flow.into_nonlocal_loop_jumps();
    assert_eq!(jumps.len(), 1);
    assert_eq!(
        jumps.get(expr(INNER_LAMBDA)).map(AsRef::as_ref),
        Some(
            &[
                remembered(JUMP, inner, LoopJump::Break),
                remembered(JUMP + 1, inner, LoopJump::Break),
                remembered(JUMP + 2, outer, LoopJump::Continue),
            ][..]
        )
    );
}

#[test]
fn a_flow_without_loops_publishes_no_jumps() {
    let db = TestDb::default();
    assert!(flow(db.db()).into_nonlocal_loop_jumps().is_empty());
}
