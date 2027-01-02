// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a variable's number names its body, its invocation and its type
//! parameter.

use vlie_hir_queries::{ExprId, file_functions};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::pcla::Pcla;
use vlie_type_model::InferVarId;

use super::{class, fixed, in_body, lower, open, record, variable};
use crate::support::{call_of, context, kotlin};

/// The expression with the number `raw` of some body.
fn expr<'db>(raw: u32) -> ExprId<'db> {
    ExprId::from_raw(raw.into())
}

/// The storage of a body of `expressions` expressions.
fn storage<'db>(ctx: &InferenceContext<'db>, expressions: usize) -> Pcla<'db> {
    Pcla::new(ctx.view, ctx.func, expressions)
}

#[test]
fn a_variable_holds_its_invocation_above_its_parameter() {
    in_body(|ctx| {
        let pcla = storage(ctx, 10);
        for (call, parameter, number) in [
            (0, 0, 0),
            (0, 1, 1),
            (0, 255, 255),
            (1, 0, 256),
            (9, 3, 9 * 256 + 3),
        ] {
            let id = pcla.variable(expr(call), parameter);
            assert_eq!(id, InferVarId::new(number), "{call} {parameter}");
            assert_eq!(pcla.local_call(id), Some(expr(call)), "{call} {parameter}");
        }
    });
}

#[test]
fn a_parameter_past_the_last_slot_shares_it() {
    in_body(|ctx| {
        let pcla = storage(ctx, 10);
        let last = pcla.variable(expr(2), 255);
        for parameter in [256, 300, u16::MAX] {
            assert_eq!(pcla.variable(expr(2), parameter), last, "{parameter}");
        }
        assert_ne!(pcla.variable(expr(2), 254), last);
    });
}

#[test]
fn only_an_invocation_of_the_body_owns_a_variable() {
    in_body(|ctx| {
        let pcla = storage(ctx, 10);
        for (number, call) in [
            (9 << 8, Some(expr(9))),
            (10 << 8, None),
            (11 << 8, None),
            (u32::MAX, None),
        ] {
            let id = InferVarId::new(number);
            assert_eq!(pcla.local_call(id), call, "{number}");
            assert_eq!(pcla.ancestor_variable(id), call.is_none(), "{number}");
        }
    });
}

#[test]
fn member_bodies_number_their_invocations_one_after_another() {
    in_body(|ctx| {
        let mut parent = storage(ctx, 10);
        let mut first = parent.fork_body(ctx.func, 5);
        let second = parent.fork_body(ctx.func, 7);
        let nested = first.fork_body(ctx.func, 3);
        for (body, pcla, start) in [
            ("the parent", &parent, 0),
            ("the first member", &first, 10),
            ("the second member", &second, 15),
            ("a member of the first", &nested, 15),
        ] {
            let id = pcla.variable(expr(2), 1);
            assert_eq!(id, InferVarId::new(((start + 2) << 8) | 1), "{body}");
            assert_eq!(pcla.local_call(id), Some(expr(2)), "{body}");
            assert!(!pcla.ancestor_variable(id), "{body}");
        }
        let of_parent = parent.variable(expr(9), 0);
        let of_first = first.variable(expr(0), 0);
        assert_eq!(first.local_call(of_parent), None);
        assert_eq!(parent.local_call(of_first), None);
        assert!(first.ancestor_variable(of_parent));
        assert!(nested.ancestor_variable(of_first));
    });
}

/// The number has 24 bits for the invocation. Every one past them shares the
/// last rather than wrap around to another body's.
#[test]
fn an_invocation_past_the_last_number_shares_it() {
    in_body(|ctx| {
        let last = InferVarId::new((u32::MAX >> 8) << 8);
        let mut parent = storage(ctx, usize::MAX);
        assert_eq!(
            parent.variable(expr((u32::MAX >> 8) - 1), 0).0,
            last.0 - 256
        );
        assert_eq!(parent.variable(expr(u32::MAX >> 8), 0), last);
        let mut child = parent.fork_body(ctx.func, 4);
        assert_eq!(child.variable(expr(3), 0), last);
        assert_eq!(
            child.fork_body(ctx.func, usize::MAX).variable(expr(0), 0),
            last
        );
    });
}

#[test]
fn the_same_call_of_two_bodies_has_two_variables() {
    let (db, file) = kotlin("fun f() { g() }\nfun g() { f() }");
    let mut ctx = context(db.db(), file, 0);
    let member = context(db.db(), file, 1);
    let call = call_of(&ctx, "g");
    let inner_call = call_of(&member, "f");
    assert_eq!(call, inner_call);
    let function = file_functions(db.db(), file)[1];
    let child = ctx.pcla.fork_body(function, member.bwsm.body.exprs.len());
    let (id, inner) = (ctx.pcla.variable(call, 0), child.variable(inner_call, 0));
    assert_ne!(id, ctx.pcla.variable(call, 1));
    assert_ne!(id, inner);
    assert_eq!(child.local_call(inner), Some(inner_call));
    assert!(child.ancestor_variable(id));
    assert_eq!(ctx.pcla.local_call(id), Some(call));
}

#[test]
fn a_member_body_starts_from_what_the_parent_knows() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let (known, solved, viewed) = (
            variable(ctx, "first"),
            variable(ctx, "second"),
            variable(ctx, "outer"),
        );
        record(ctx, known, lower(left));
        record(ctx, solved, lower(right));
        ctx.pcla.complete(&[(solved, right)]);
        ctx.pcla.push_input_view(vec![(viewed, left)]);
        let call = call_of(ctx, "first");
        ctx.pcla.commit_candidate(ctx.db, call, &[], 1, &[]);

        let mut child = ctx.pcla.fork_body(ctx.func, 5);
        assert_eq!(child.bounds(known).count(), 1);
        assert_eq!(child.substitute_fixed(ctx.db, open(ctx, solved)), right);
        assert_eq!(child.receiver_lookup_type(ctx.db, open(ctx, viewed)), left);
        // A call of the parent is no call of the member.
        assert!(!child.committed(call));

        // What the member learns stays there until it is merged.
        assert!(child.record(ctx.db, known, lower(right), call));
        child.complete(&[(known, left)]);
        child.pop_input_view();
        assert_eq!(ctx.pcla.bounds(known).count(), 1);
        assert_eq!(fixed(ctx, known), None);
        assert_eq!(
            ctx.pcla.receiver_lookup_type(ctx.db, open(ctx, viewed)),
            left
        );
    });
}
