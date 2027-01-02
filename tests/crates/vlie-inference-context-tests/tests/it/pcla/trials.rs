// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Speculative attributions: an accepted one keeps everything it did, and a
//! rejected one leaves the body as it was.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{ExprId, ScopeIdx};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{
    DeferredAssignability, DeferredAssignabilityKind, LambdaReceiver,
};
use vlie_inference_context::pcla::{
    bind_receiver, consume, defer_check, finish_trial, fix_implicit_receivers, remove_checked,
    take_checks,
};
use vlie_type_model::{InferVarId, Type};

use super::{argument, boxed, class, fixed, in_body, lower, open, platform, record, variable};
use crate::support::call_of;

fn check<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> DeferredAssignability<'db> {
    DeferredAssignability {
        expr,
        actual: class(ctx, "Left"),
        expected: class(ctx, "Right"),
        kind: DeferredAssignabilityKind::Assignment,
    }
}

/// The expressions whose checks wait for `id`.
fn waiting<'db>(ctx: &InferenceContext<'db>, id: InferVarId) -> Option<Vec<ExprId<'db>>> {
    let checks = ctx.postponed_assignability.get(&id)?;
    Some(checks.iter().map(|check| check.expr).collect())
}

/// The scope of the callback of `outer`, and the callback.
fn callback<'db>(ctx: &InferenceContext<'db>) -> (ScopeIdx<'db>, ExprId<'db>) {
    let inside = argument(ctx, "first", 0);
    (ctx.bwsm.scopes.scope_of(inside), argument(ctx, "outer", 0))
}

fn bind<'db>(ctx: &mut InferenceContext<'db>, ty: Type<'db>) {
    let (scope, lambda) = callback(ctx);
    bind_receiver(ctx, scope, LambdaReceiver { lambda, ty });
}

fn bound_receiver<'db>(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
    let (scope, _) = callback(ctx);
    Some(ctx.lambda_receiver_scopes.get(&scope)?.ty)
}

/// Does one of everything a trial can undo, with the type `ty`.
fn attribute<'db>(ctx: &mut InferenceContext<'db>, ty: Type<'db>) {
    let (known, new) = (variable(ctx, "outer"), variable(ctx, "first"));
    let (call, arg) = (call_of(ctx, "first"), argument(ctx, "first", 0));
    ctx.pcla.commit_candidate(
        ctx.db,
        call,
        &[arg],
        2,
        &[(known, lower(ty)), (new, lower(ty))],
    );
    ctx.pcla.complete(&[(known, ty), (new, ty)]);
    consume(ctx, arg);
    take_checks(ctx, known);
    let deferred = check(ctx, arg);
    defer_check(ctx, new, deferred);
    bind(ctx, ty);
}

/// What [`attribute`] changes, read from outside.
#[derive(Debug, PartialEq)]
struct State<'db> {
    bounds: [usize; 2],
    fixed: [Option<Type<'db>>; 2],
    committed: bool,
    consumed: bool,
    waiting: [Option<Vec<ExprId<'db>>>; 2],
    receiver: Option<Type<'db>>,
}

fn state<'db>(ctx: &InferenceContext<'db>) -> State<'db> {
    let ids = [variable(ctx, "outer"), variable(ctx, "first")];
    State {
        bounds: ids.map(|id| ctx.pcla.bounds(id).count()),
        fixed: ids.map(|id| fixed(ctx, id)),
        committed: ctx.pcla.committed(call_of(ctx, "first")),
        consumed: ctx
            .postponed_consumed_args
            .contains(&argument(ctx, "first", 0)),
        waiting: ids.map(|id| waiting(ctx, id)),
        receiver: bound_receiver(ctx),
    }
}

/// A body whose first variable has a bound, a type and a deferred check, and
/// whose callback has a receiver.
fn in_known_body(test: impl for<'db> FnOnce(&mut InferenceContext<'db>)) {
    in_body(|ctx| {
        let (id, left) = (variable(ctx, "outer"), class(ctx, "Left"));
        record(ctx, id, lower(left));
        ctx.pcla.complete(&[(id, left)]);
        let deferred = check(ctx, call_of(ctx, "first"));
        defer_check(ctx, id, deferred);
        bind(ctx, left);
        test(ctx);
    });
}

#[test]
fn a_rejected_attribution_leaves_the_body_as_it_was() {
    in_known_body(|ctx| {
        let right = class(ctx, "Right");
        let before = state(ctx);
        ctx.pcla.begin_trial();
        attribute(ctx, right);
        let during = state(ctx);
        let arg = argument(ctx, "first", 0);
        assert_eq!(
            during,
            State {
                bounds: [2, 1],
                fixed: [Some(right), Some(right)],
                committed: true,
                consumed: true,
                waiting: [None, Some(vec![arg])],
                receiver: Some(right),
            }
        );
        finish_trial(ctx, false);
        assert_eq!(state(ctx), before);
        // The second parameter is unknown again.
        let id = ctx.pcla.variable(call_of(ctx, "first"), 1);
        ctx.pcla.complete(&[(id, right)]);
        assert_eq!(fixed(ctx, id), None);
    });
}

#[test]
fn an_accepted_attribution_keeps_what_it_did() {
    in_known_body(|ctx| {
        ctx.pcla.begin_trial();
        attribute(ctx, class(ctx, "Right"));
        let during = state(ctx);
        finish_trial(ctx, true);
        assert_eq!(state(ctx), during);
    });
}

#[test]
fn a_nested_attribution_is_undone_with_the_one_around_it() {
    // Whether the inner one and then the outer one is accepted.
    for (inner, outer) in [(true, false), (false, false), (false, true), (true, true)] {
        in_known_body(|ctx| {
            let (right, base) = (class(ctx, "Right"), class(ctx, "Base"));
            let before = state(ctx);
            ctx.pcla.begin_trial();
            attribute(ctx, right);
            let outer_state = state(ctx);
            ctx.pcla.begin_trial();
            attribute(ctx, base);
            let inner_state = state(ctx);
            assert_ne!(inner_state, outer_state);
            finish_trial(ctx, inner);
            let between = if inner { inner_state } else { outer_state };
            assert_eq!(state(ctx), between, "{inner}");
            finish_trial(ctx, outer);
            let after = if outer { between } else { before };
            assert_eq!(state(ctx), after, "{inner} {outer}");
        });
    }
}

#[test]
fn what_was_there_before_an_attribution_outlives_its_rejection() {
    in_known_body(|ctx| {
        let (right, arg) = (class(ctx, "Right"), argument(ctx, "first", 0));
        let call = call_of(ctx, "first");
        consume(ctx, arg);
        ctx.pcla.commit_candidate(ctx.db, call, &[], 1, &[]);
        ctx.pcla.begin_trial();
        attribute(ctx, right);
        finish_trial(ctx, false);
        let after = state(ctx);
        assert!(after.consumed);
        assert!(after.committed);
    });
}

#[test]
fn finishing_without_an_attribution_changes_nothing() {
    in_known_body(|ctx| {
        attribute(ctx, class(ctx, "Right"));
        let before = state(ctx);
        finish_trial(ctx, false);
        finish_trial(ctx, true);
        assert_eq!(state(ctx), before);
    });
}

#[test]
fn the_checks_of_a_variable_wait_until_they_are_taken() {
    in_body(|ctx| {
        let (a, b) = (variable(ctx, "outer"), variable(ctx, "first"));
        let exprs = ["outer", "first", "second"].map(|name| call_of(ctx, name));
        for (id, expr) in [(a, exprs[0]), (b, exprs[1]), (a, exprs[2])] {
            let deferred = check(ctx, expr);
            defer_check(ctx, id, deferred);
        }
        assert_eq!(waiting(ctx, a), Some(vec![exprs[0], exprs[2]]));
        assert_eq!(waiting(ctx, b), Some(vec![exprs[1]]));
        let taken = take_checks(ctx, a).expect("the checks");
        let taken: Vec<_> = taken.iter().map(|check| check.expr).collect();
        assert_eq!(taken, [exprs[0], exprs[2]]);
        assert!(take_checks(ctx, a).is_none());
        assert_eq!(waiting(ctx, b), Some(vec![exprs[1]]));
    });
}

#[test]
fn a_statement_checked_once_is_checked_for_no_other_variable() {
    for (trial, accepted) in [(false, false), (true, true), (true, false)] {
        in_body(|ctx| {
            let (a, b, c) = (
                variable(ctx, "outer"),
                variable(ctx, "first"),
                variable(ctx, "second"),
            );
            let exprs = ["outer", "first", "second"].map(|name| call_of(ctx, name));
            for (id, expr) in [(a, exprs[0]), (a, exprs[1]), (b, exprs[0]), (c, exprs[2])] {
                let deferred = check(ctx, expr);
                defer_check(ctx, id, deferred);
            }
            let waiting = |ctx: &InferenceContext<'_>| {
                [a, b, c].map(|id| waiting(ctx, id).map(|checks| checks.len()))
            };
            if trial {
                ctx.pcla.begin_trial();
            }
            let checked: FxHashSet<_> = std::iter::once(exprs[0]).collect();
            remove_checked(ctx, &checked);
            assert_eq!(waiting(ctx), [Some(1), None, Some(1)]);
            remove_checked(ctx, &FxHashSet::default());
            assert_eq!(waiting(ctx), [Some(1), None, Some(1)]);
            if trial {
                finish_trial(ctx, accepted);
                let first = if accepted { Some(1) } else { Some(2) };
                let second = if accepted { None } else { Some(1) };
                assert_eq!(waiting(ctx), [first, second, Some(1)], "{accepted}");
            }
        });
    }
}

/// A rejected attribution that took the checks and deferred others for the
/// same variable restores the first ones.
#[test]
fn the_checks_from_before_an_attribution_are_restored_in_order() {
    in_body(|ctx| {
        let id = variable(ctx, "outer");
        let exprs = ["outer", "first", "second"].map(|name| call_of(ctx, name));
        for expr in [exprs[0], exprs[1]] {
            let deferred = check(ctx, expr);
            defer_check(ctx, id, deferred);
        }
        ctx.pcla.begin_trial();
        let deferred = check(ctx, exprs[2]);
        defer_check(ctx, id, deferred);
        assert_eq!(take_checks(ctx, id).map(|checks| checks.len()), Some(3));
        let deferred = check(ctx, exprs[2]);
        defer_check(ctx, id, deferred);
        finish_trial(ctx, false);
        assert_eq!(waiting(ctx, id), Some(vec![exprs[0], exprs[1]]));
    });
}

#[test]
fn a_fixed_variable_is_replaced_in_every_implicit_receiver() {
    in_body(|ctx| {
        let (id, other) = (variable(ctx, "outer"), variable(ctx, "first"));
        let (var, open_var) = (open(ctx, id), open(ctx, other));
        let left = class(ctx, "Left");
        for (receiver, expected) in [
            (var, left),
            (var.or_null(ctx.db), left.or_null(ctx.db)),
            (platform(ctx, var), platform(ctx, left)),
            (boxed(ctx, var), boxed(ctx, left)),
            (open_var, open_var),
            (left, left),
        ] {
            bind(ctx, receiver);
            fix_implicit_receivers(ctx, id, left);
            assert_eq!(bound_receiver(ctx), Some(expected), "{receiver:?}");
        }
    });
}

#[test]
fn an_implicit_receiver_fixed_in_a_rejected_attribution_is_open_again() {
    in_body(|ctx| {
        let id = variable(ctx, "outer");
        let (var, left) = (open(ctx, id), class(ctx, "Left"));
        bind(ctx, var);
        ctx.pcla.begin_trial();
        fix_implicit_receivers(ctx, id, left);
        assert_eq!(bound_receiver(ctx), Some(left));
        finish_trial(ctx, false);
        assert_eq!(bound_receiver(ctx), Some(var));
        ctx.pcla.begin_trial();
        fix_implicit_receivers(ctx, id, left);
        finish_trial(ctx, true);
        assert_eq!(bound_receiver(ctx), Some(left));
    });
}
