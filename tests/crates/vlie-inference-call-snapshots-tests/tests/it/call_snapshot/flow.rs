// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a rejected attempt did to the flow facts and to the queue of deferred
//! lambdas is undone.

use vlie_hir_queries::{NarrowTarget, Narrowing};
use vlie_inference_call_snapshots::call_snapshot::try_call_attribution;
use vlie_inference_context::context::{DeferredLambda, InferenceContext};
use vlie_type_model::{PrimitiveType, Type};

use super::{reject, site, site_source};
use crate::support::{binding, context};

/// The facts in force, each written out, in a fixed order.
fn facts(ctx: &InferenceContext<'_>) -> Vec<String> {
    let mut facts: Vec<_> = ctx
        .refinements
        .facts()
        .map(|fact| format!("{fact:?}"))
        .collect();
    facts.sort();
    facts
}

#[test]
fn a_fact_the_attempt_establishes_is_gone() {
    // As the return contract of an attempted `checkNotNull(x)` does.
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let call = site(&ctx).call;
    let x = NarrowTarget::Local(binding(&ctx, "x"));
    reject(&mut ctx, call, |ctx| {
        ctx.refinements.narrow_target(&x, Narrowing::NotNull);
        assert!(ctx.refinements.has_narrowing(&x));
    });
    assert!(!ctx.refinements.has_narrowing(&x));
}

#[test]
fn a_fact_the_attempt_invalidates_holds_again() {
    // As an attempted callback that writes `x` does.
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let call = site(&ctx).call;
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let x = NarrowTarget::Local(binding(&ctx, "x"));
    let keep = NarrowTarget::Local(binding(&ctx, "keep"));
    ctx.refinements.narrow_target(&x, Narrowing::NotNull);
    ctx.refinements.narrow_target(&x, Narrowing::IsType(int));
    ctx.refinements.alias(&keep, &x);
    let before = facts(&ctx);

    reject(&mut ctx, call, |ctx| {
        ctx.refinements.clear_target(&x);
        assert_ne!(facts(ctx), before, "the attempt changes the facts");
    });
    assert_eq!(facts(&ctx), before);
    assert!(ctx.refinements.is_alias(&keep));
}

#[test]
fn a_path_the_attempt_ends_goes_on() {
    // As an attempted call of `error()` or a callback that returns does.
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let call = site(&ctx).call;
    let before = ctx.refinements.top();
    reject(&mut ctx, call, |ctx| {
        ctx.refinements.end_normal_flow();
        assert!(!ctx.refinements.has_normal_flow());
    });
    assert!(ctx.refinements.has_normal_flow());
    assert_eq!(ctx.refinements.top(), before);
}

#[test]
fn a_dead_path_stays_dead_when_the_attempt_enters_a_callback() {
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let call = site(&ctx).call;
    ctx.refinements.end_normal_flow();
    reject(&mut ctx, call, |ctx| {
        ctx.refinements.enter_callable();
        assert!(ctx.refinements.has_normal_flow());
    });
    assert!(!ctx.refinements.has_normal_flow());
}

#[test]
fn the_flow_points_and_saved_exits_of_the_attempt_are_gone() {
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let call = site(&ctx).call;
    let exit = ctx.refinements.freeze_point();
    ctx.refinements.hold_continuation(exit);
    reject(&mut ctx, call, |ctx| {
        ctx.refinements.defer_continuation();
        ctx.refinements.end_normal_flow();
    });

    // A walk that made no attempt is at the same point of the same graph.
    let mut plain = context(db.db(), file);
    let held = plain.refinements.freeze_point();
    plain.refinements.hold_continuation(held);
    assert_eq!(
        ctx.refinements.freeze_point(),
        plain.refinements.freeze_point()
    );
    assert_eq!(ctx.refinements.take_continuation(), exit);
}

#[test]
fn the_attempt_leaves_no_lambda_in_the_queue_and_keeps_those_queued_before() {
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let site = site(&ctx);
    let queued = |expr_id, visit_count, entry| DeferredLambda {
        expr_id,
        visit_count,
        entry,
    };
    let first = ctx.refinements.freeze_point();
    let second = ctx.refinements.freeze_point();
    ctx.deferred_lambdas.push(queued(site.outside, 1, first));
    ctx.deferred_lambdas.push(queued(site.argument, 2, second));
    reject(&mut ctx, site.call, |ctx| {
        ctx.deferred_lambdas.push(queued(site.argument, 0, second));
        ctx.deferred_lambdas.push(queued(site.call, 0, first));
    });
    let left: Vec<_> = ctx
        .deferred_lambdas
        .iter()
        .map(|lambda| (lambda.expr_id, lambda.visit_count, lambda.entry))
        .collect();
    assert_eq!(left, [(site.outside, 1, first), (site.argument, 2, second)]);
}

#[test]
fn an_accepted_attempt_keeps_its_flow_facts() {
    // The attributed facts remain, while provisional reports are discarded.
    let (db, file) = site_source();
    let mut ctx = context(db.db(), file);
    let site = site(&ctx);
    let x = NarrowTarget::Local(binding(&ctx, "x"));
    assert!(try_call_attribution(&mut ctx, site.call, |ctx| {
        ctx.refinements.narrow_target(&x, Narrowing::NotNull);
        ctx.in_progress.reported_calls.insert(site.call);
        true
    }));
    assert!(ctx.refinements.has_narrowing(&x));
    assert!(!ctx.in_progress.reported_calls.contains(&site.call));
}
