// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated speculative attributions: a body ends up as if the rejected ones
//! had never run.

use vlie_hir_queries::ExprId;
use vlie_inference_constraints::Bound;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{
    DeferredAssignability, DeferredAssignabilityKind, LambdaReceiver,
};
use vlie_inference_context::pcla::{
    bind_receiver, consume, defer_check, finish_trial, fix_implicit_receivers, take_checks,
};
use vlie_type_model::Type;

use super::{argument, boxed, class, fixed, in_body, lower, open, upper, variable};
use crate::support::call_of;

const CALLS: [&str; 4] = ["outer", "first", "second", "sibling"];

/// One step of an attribution: what it does, to the variable of which call,
/// with which type.
type Step = (u32, usize, usize);

/// A step, or the begin or the end of a speculative attribution.
#[derive(Copy, Clone, Debug)]
enum Event {
    Step(Step),
    Begin,
    Finish { accepted: bool },
}

/// A sequence of events from `seed`, each attribution finished.
fn events(seed: u64) -> Vec<Event> {
    let mut state = seed;
    let mut next = |bound: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) % bound
    };
    let mut events = Vec::new();
    let mut open = 0;
    for _ in 0..40 {
        let event = match next(8) {
            0 => {
                open += 1;
                Event::Begin
            }
            1 if open > 0 => {
                open -= 1;
                Event::Finish {
                    accepted: next(2) == 0,
                }
            }
            _ => {
                let pick = |value: u64| usize::try_from(value).expect("a small index");
                let kind = u32::try_from(next(8)).expect("a small kind");
                Event::Step((kind, pick(next(4)), pick(next(4))))
            }
        };
        events.push(event);
    }
    events.extend((0..open).map(|_| Event::Finish {
        accepted: next(2) == 0,
    }));
    events
}

/// The steps of `events` that no rejected attribution holds.
fn surviving(events: &[Event]) -> Vec<Step> {
    let mut levels = vec![Vec::new()];
    for &event in events {
        match event {
            Event::Step(step) => levels.last_mut().expect("the body").push(step),
            Event::Begin => levels.push(Vec::new()),
            Event::Finish { accepted } => {
                let steps = levels.pop().expect("an open attribution");
                if accepted {
                    levels.last_mut().expect("the body").extend(steps);
                }
            }
        }
    }
    levels.pop().expect("the body")
}

fn perform<'db>(ctx: &mut InferenceContext<'db>, (kind, call, ty): Step) {
    let (name, id) = (CALLS[call], variable(ctx, CALLS[call]));
    let expr = call_of(ctx, name);
    let types = [
        class(ctx, "Left"),
        class(ctx, "Right"),
        open(ctx, variable(ctx, CALLS[ty])),
        boxed(ctx, open(ctx, variable(ctx, CALLS[ty]))),
    ];
    let (ty, proper) = (types[ty], types[ty % 2]);
    match kind {
        0 => {
            ctx.pcla.record(ctx.db, id, lower(ty), expr);
        }
        1 => ctx
            .pcla
            .commit_candidate(ctx.db, expr, &[], 1, &[(id, upper(ty))]),
        2 => ctx.pcla.complete(&[(id, proper)]),
        3 => consume(ctx, expr),
        4 => {
            let check = DeferredAssignability {
                expr,
                actual: proper,
                expected: ty,
                kind: DeferredAssignabilityKind::Assignment,
            };
            defer_check(ctx, id, check);
        }
        5 => {
            take_checks(ctx, id);
        }
        6 => {
            let scope = ctx.bwsm.scopes.scope_of(argument(ctx, "first", 0));
            bind_receiver(ctx, scope, LambdaReceiver { lambda: expr, ty });
        }
        _ => fix_implicit_receivers(ctx, id, proper),
    }
}

/// What the body knows of the variable of one call, and of the call.
#[derive(Debug, PartialEq)]
struct Known<'db> {
    bounds: Vec<Bound<'db>>,
    fixed: Option<Type<'db>>,
    checks: Option<Vec<(ExprId<'db>, Type<'db>, Type<'db>)>>,
    related: bool,
    committed: bool,
    consumed: bool,
}

/// Everything a step can change, and the type of the implicit receiver.
fn knowledge<'db>(ctx: &InferenceContext<'db>) -> (Vec<Known<'db>>, Option<Type<'db>>) {
    let known = CALLS.map(|name| {
        let (call, id) = (call_of(ctx, name), variable(ctx, name));
        let checks = ctx.postponed_assignability.get(&id);
        Known {
            bounds: ctx.pcla.bounds(id).collect(),
            fixed: fixed(ctx, id),
            checks: checks.map(|checks| {
                let parts = |c: &DeferredAssignability<'db>| (c.expr, c.actual, c.expected);
                checks.iter().map(parts).collect()
            }),
            related: ctx.pcla.related_to_other_call(ctx.db, id),
            committed: ctx.pcla.committed(call),
            consumed: ctx.postponed_consumed_args.contains(&call),
        }
    });
    let receiver = ctx.lambda_receiver_scopes.values().next();
    (known.into(), receiver.map(|receiver| receiver.ty))
}

#[test]
fn a_body_ends_as_if_the_rejected_attributions_had_never_run() {
    let mut rejected_something = 0;
    for seed in 1..=60 {
        let events = events(seed);
        let steps = surviving(&events);
        rejected_something += usize::from(
            steps.len()
                < events
                    .iter()
                    .filter(|e| matches!(e, Event::Step(_)))
                    .count(),
        );
        in_body(|ctx| {
            for &event in &events {
                match event {
                    Event::Step(step) => perform(ctx, step),
                    Event::Begin => ctx.pcla.begin_trial(),
                    Event::Finish { accepted } => finish_trial(ctx, accepted),
                }
            }
            let actual = knowledge(ctx);
            // The same database gives the same types to both bodies.
            let file = ctx.db.lookup_file(ctx.file).expect("the file");
            let mut replayed = crate::support::context(ctx.db, file, 0);
            for &step in &steps {
                perform(&mut replayed, step);
            }
            assert_eq!(actual, knowledge(&replayed), "seed {seed}: {events:?}");
        });
    }
    assert!(rejected_something > 20, "{rejected_something} of 60");
}
