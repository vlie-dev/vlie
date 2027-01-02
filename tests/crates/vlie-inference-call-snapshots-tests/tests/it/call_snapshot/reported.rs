// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which calls count as reported after a rejected attempt: what the attempt
//! reported is discarded, so no call may stay marked for it, in the call or
//! around it.

use vlie_hir_queries::ExprId;
use vlie_inference_call_snapshots::call_snapshot::try_call_attribution;
use vlie_inference_context::context::{
    DeferredAssignability, DeferredAssignabilityKind, InferenceContext,
};
use vlie_inference_context::pcla::take_checks;
use vlie_type_model::{InferVarId, PrimitiveType, Type};

use super::{reject, site, site_source};
use crate::support::{call, context, kotlin};

/// Postpone the checks `kinds` until `variable` is known.
fn postpone<'db>(
    ctx: &mut InferenceContext<'db>,
    variable: u32,
    kinds: impl IntoIterator<Item = DeferredAssignabilityKind<'db>>,
) {
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let expr = site_argument(ctx);
    let checks = kinds
        .into_iter()
        .map(|kind| DeferredAssignability {
            expr,
            actual: int,
            expected: int,
            kind,
        })
        .collect();
    ctx.postponed_assignability
        .insert(InferVarId::new(variable), checks);
}

/// Some expression to check, which the snapshot doesn't read.
fn site_argument<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    ctx.bwsm.body.exprs.iter().next().expect("an expression").0
}

/// Mark `call` as reported, or not.
fn mark<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>, reported: bool) {
    if reported {
        ctx.in_progress.reported_calls.insert(call);
    } else {
        ctx.in_progress.reported_calls.remove(&call);
    }
}

#[test]
fn an_accepted_attempt_retains_the_original_reported_flag() {
    let (db, file) = site_source();
    for before in [false, true] {
        for attempt in [false, true] {
            let mut ctx = context(db.db(), file);
            let site = site(&ctx);
            mark(&mut ctx, site.call, before);
            for other in [site.argument, site.outside] {
                mark(&mut ctx, other, true);
            }
            assert!(try_call_attribution(&mut ctx, site.call, |ctx| {
                assert!(!ctx.in_progress.reported_calls.contains(&site.call));
                mark(ctx, site.call, attempt);
                true
            }));
            assert_eq!(ctx.in_progress.reported_calls.contains(&site.call), before);
            for other in [site.argument, site.outside] {
                assert!(ctx.in_progress.reported_calls.contains(&other));
            }
        }
    }
}

#[test]
fn a_call_whose_postponed_argument_check_the_attempt_settles_is_as_reported_as_before() {
    // `f` completes a variable that the check of `around`'s argument waits
    // for, so the attempt of `f` may report `around`.
    let (db, file) = kotlin("fun test() { around(f(a), b) }");
    for before in [false, true] {
        for attempt in [false, true] {
            let mut ctx = context(db.db(), file);
            let (around, f) = (call(&ctx, "around"), call(&ctx, "f"));
            postpone(&mut ctx, 1, [DeferredAssignabilityKind::Argument(around)]);
            mark(&mut ctx, around, before);
            reject(&mut ctx, f, |ctx| mark(ctx, around, attempt));
            assert_eq!(
                ctx.in_progress.reported_calls.contains(&around),
                before,
                "{before} before the attempt, {attempt} in it"
            );
        }
    }
}

#[test]
fn every_call_with_a_postponed_argument_check_is_restored() {
    let (db, file) = kotlin("fun test() { first(second(third(f(a)))) }");
    let mut ctx = context(db.db(), file);
    let [first, second, third, f] = ["first", "second", "third", "f"].map(|name| call(&ctx, name));
    // Two checks of one call, several calls for one variable, and another
    // variable.
    let owners = [first, second, first];
    postpone(&mut ctx, 1, owners.map(DeferredAssignabilityKind::Argument));
    postpone(&mut ctx, 2, [DeferredAssignabilityKind::Argument(third)]);
    mark(&mut ctx, second, true);
    reject(&mut ctx, f, |ctx| {
        for (call, reported) in [(first, true), (second, false), (third, true)] {
            mark(ctx, call, reported);
        }
    });
    for (name, call, reported) in [
        ("first", first, false),
        ("second", second, true),
        ("third", third, false),
    ] {
        assert_eq!(
            ctx.in_progress.reported_calls.contains(&call),
            reported,
            "{name}"
        );
    }
}

#[test]
fn a_check_removed_during_the_attempt_still_has_its_call_restored() {
    // Settling a check takes it out of the postponed ones.
    let (db, file) = kotlin("fun test() { around(f(a)) }");
    let mut ctx = context(db.db(), file);
    let (around, f) = (call(&ctx, "around"), call(&ctx, "f"));
    postpone(&mut ctx, 1, [DeferredAssignabilityKind::Argument(around)]);
    let variable = InferVarId::new(1);
    reject(&mut ctx, f, |ctx| {
        assert!(take_checks(ctx, variable).is_some());
        mark(ctx, around, true);
    });
    assert!(ctx.postponed_assignability.contains_key(&variable));
    assert!(!ctx.in_progress.reported_calls.contains(&around));
}

#[test]
fn a_postponed_check_of_the_call_itself_adds_nothing() {
    let (db, file) = kotlin("fun test() { around(f(g(a))) }");
    let mut ctx = context(db.db(), file);
    let [f, g] = ["f", "g"].map(|name| call(&ctx, name));
    postpone(&mut ctx, 1, [f, g].map(DeferredAssignabilityKind::Argument));
    mark(&mut ctx, g, true);
    reject(&mut ctx, f, |ctx| {
        mark(ctx, f, true);
        mark(ctx, g, false);
    });
    assert!(!ctx.in_progress.reported_calls.contains(&f));
    assert!(ctx.in_progress.reported_calls.contains(&g));
}

#[test]
fn a_call_outside_without_a_postponed_argument_check_is_left_alone() {
    // An assignment has no call to report, and nothing an attempt settles
    // reports a call that no check names.
    let (db, file) = kotlin("fun test() { around(f(a)) }");
    let mut ctx = context(db.db(), file);
    let (around, f) = (call(&ctx, "around"), call(&ctx, "f"));
    postpone(&mut ctx, 1, [DeferredAssignabilityKind::Assignment]);
    reject(&mut ctx, f, |ctx| mark(ctx, around, true));
    assert!(ctx.in_progress.reported_calls.contains(&around));
}
