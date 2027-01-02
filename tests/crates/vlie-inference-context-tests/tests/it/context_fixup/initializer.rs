// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the initializer of an anonymous object leaves of the facts of the
//! body around it, whose code it runs in place.

use vlie_hir_queries::{InitializerFlow, NarrowTarget, Narrowing};
use vlie_inference_context::InferenceContext;
use vlie_type_model::{InferTy, TypeArg};

use super::{body_calling, boolean, boxed, int, kotlin, local, solve};
use crate::support::{call_of, context_of, finished, open_variable};

const SOURCE: &str = "fun f() {
    var x: Any? = 1
    var y: Any? = 2
    val o = object {
        init { val own: Any? = 3; open(); use(x, y) }
        fun member() { call(x) }
    }
    class Named { init { named(x) } }
}
fun top() { above() }
class Box<T>";

/// The place of the local `name` of `f`, which the initializer captures.
fn captured<'db>(ctx: &InferenceContext<'db>, name: &str) -> NarrowTarget<'db> {
    let owner = ctx.func.parent(ctx.db);
    NarrowTarget::Captured {
        owner,
        binding: local(ctx.db, owner, name),
    }
}

/// The flow of the initializer after `before` held at its start and `walk` ran
/// through its body.
fn flow<'db>(
    mut ctx: InferenceContext<'db>,
    before: impl FnOnce(&mut InferenceContext<'db>),
    walk: impl FnOnce(&mut InferenceContext<'db>),
) -> Option<InitializerFlow<'db>> {
    before(&mut ctx);
    ctx.remember_initializer_entry();
    walk(&mut ctx);
    let body = ctx.bwsm.body.body_expr.expect("the body");
    ctx.refinements.record_exit(body);
    finished(ctx).initializer_flow().cloned()
}

/// A fact that held before and still does isn't one that was cleared. A fact
/// of the initializer itself is added, and its own locals end with it.
#[test]
fn the_facts_of_captured_places_leave_the_initializer() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let (x, y) = (captured(&ctx, "x"), captured(&ctx, "y"));
    let own = NarrowTarget::Local(local(&*db, ctx.func, "own"));
    let found = flow(
        ctx,
        |ctx| ctx.refinements.narrow_target(&x, Narrowing::NotNull),
        |ctx| {
            ctx.refinements.narrow_target(&own, Narrowing::NotNull);
            let is_int = Narrowing::IsType(int(ctx.db));
            ctx.refinements.narrow_target(&y, is_int);
        },
    );
    let expected = InitializerFlow {
        cleared: Box::default(),
        facts: Box::new([(x, Narrowing::NotNull), (y, Narrowing::IsType(int(&*db)))]),
        aliases: Box::default(),
    };
    assert_eq!(found, Some(expected));
}

/// A write in the initializer ends what was known before, each place once and
/// in the order of the places.
#[test]
fn a_fact_that_the_initializer_ends_is_cleared() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let (x, y) = (captured(&ctx, "x"), captured(&ctx, "y"));
    let found = flow(
        ctx,
        |ctx| {
            for place in [&y, &x] {
                ctx.refinements.narrow_target(place, Narrowing::NotNull);
                let is_int = Narrowing::IsType(int(ctx.db));
                ctx.refinements.narrow_target(place, is_int);
            }
        },
        |ctx| {
            ctx.refinements.clear_target(&y);
            ctx.refinements.clear_target(&x);
            let is_boolean = Narrowing::IsType(boolean(ctx.db));
            ctx.refinements.narrow_target(&y, is_boolean);
        },
    );
    let expected = InitializerFlow {
        cleared: Box::new([x, y.clone()]),
        facts: Box::new([(y, Narrowing::IsType(boolean(&*db)))]),
        aliases: Box::default(),
    };
    assert_eq!(found, Some(expected));
}

/// A property read through a captured local belongs to the local.
#[test]
fn a_property_of_a_captured_local_is_a_captured_place() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let property = |place| NarrowTarget::qualified(place, [smol_str::SmolStr::new("p")]);
    let of_captured = property(captured(&ctx, "x"));
    let of_own = property(NarrowTarget::Local(local(&*db, ctx.func, "own")));
    let found = flow(
        ctx,
        |_| {},
        |ctx| {
            ctx.refinements.narrow_target(&of_own, Narrowing::NotNull);
            ctx.refinements
                .narrow_target(&of_captured, Narrowing::NotNull);
        },
    );
    let facts = found.expect("the flow").facts;
    assert_eq!(facts[..], [(of_captured, Narrowing::NotNull)]);
}

/// Two captured locals that hold one value still do after the initializer,
/// unless it writes one of them. An alias of a local of its own ends with it.
#[test]
fn an_alias_of_captured_places_leaves_the_initializer() {
    let (db, file) = kotlin(SOURCE);
    for written in [false, true] {
        let ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
        let (x, y) = (captured(&ctx, "x"), captured(&ctx, "y"));
        let own = NarrowTarget::Local(local(&*db, ctx.func, "own"));
        let found = flow(
            ctx,
            |ctx| ctx.refinements.alias(&x, &y),
            |ctx| {
                if written {
                    ctx.refinements.clear_target(&x);
                }
                ctx.refinements.alias(&own, &y);
            },
        );
        let found = found.expect("the flow");
        if written {
            assert_eq!(found.cleared[..], [x]);
            assert!(found.aliases.is_empty());
        } else {
            assert!(found.cleared.is_empty());
            assert_eq!(found.aliases[..], [(x, y)]);
        }
    }
}

/// A captured local that holds the value of a local of the initializer is the
/// alias of nothing once that local is gone.
#[test]
fn an_alias_of_an_own_local_ends_with_the_initializer() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let x = captured(&ctx, "x");
    let own = NarrowTarget::Local(local(&*db, ctx.func, "own"));
    let found = flow(ctx, |_| {}, |ctx| ctx.refinements.alias(&x, &own));
    assert_eq!(found, Some(InitializerFlow::default()));
}

/// What is published names solutions, like every other fact.
#[test]
fn a_fact_of_the_initializer_names_the_solution_of_a_variable() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let x = captured(&ctx, "x");
    let call = call_of(&ctx, "open");
    solve(&mut ctx, call, int(&*db));
    let open = boxed(&ctx, TypeArg::Invariant(open_variable(&ctx, call)));
    let solved = boxed(&ctx, TypeArg::Invariant(int(&*db)));
    let found = flow(
        ctx,
        |_| {},
        |ctx| ctx.refinements.narrow_target(&x, Narrowing::IsType(open)),
    );
    let facts = found.expect("the flow").facts;
    assert_eq!(facts[..], [(x, Narrowing::IsType(solved))]);
}

/// An initializer that always throws gives the code after the object nothing,
/// since that code doesn't run.
#[test]
fn an_initializer_that_does_not_complete_leaves_nothing() {
    let (db, file) = kotlin(SOURCE);
    let ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let x = captured(&ctx, "x");
    let found = flow(
        ctx,
        |ctx| ctx.refinements.narrow_target(&x, Narrowing::NotNull),
        |ctx| ctx.refinements.end_normal_flow(),
    );
    assert_eq!(found, None);
}

/// Only the initializer of an anonymous object runs where it is written. The
/// members of the object, the initializer of a named class and a function run
/// when they are called.
#[test]
fn only_the_initializer_of_an_anonymous_object_runs_in_place() {
    let (db, file) = kotlin(SOURCE);
    for (call, in_place) in [
        ("use", true),
        ("call", false),
        ("named", false),
        ("above", false),
    ] {
        let ctx = context_of(&*db, file, body_calling(&*db, file, call));
        let found = flow(ctx, |_| {}, |_| {});
        assert_eq!(
            found,
            in_place.then(InitializerFlow::default),
            "the body of {call}"
        );
    }
}

/// A walk that recorded no state at the start, such as one of a single
/// expression, says nothing of what it leaves.
#[test]
fn a_flow_needs_the_state_at_the_start() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context_of(&*db, file, body_calling(&*db, file, "use"));
    let x = captured(&ctx, "x");
    ctx.refinements.narrow_target(&x, Narrowing::NotNull);
    let call = call_of(&ctx, "use");
    ctx.in_progress
        .record_expr(call, InferTy::Resolved(int(&*db)));
    let body = ctx.bwsm.body.body_expr.expect("the body");
    ctx.refinements.record_exit(body);
    assert_eq!(finished(ctx).initializer_flow(), None);
}
