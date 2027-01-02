// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the body of a class member, attributed inside an open builder body,
//! gives back to it.

use rowan::TextRange;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_inference_constraints::BoundSource;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::pcla::{Pcla, finish_trial};
use vlie_type_model::{InferVarId, Type};

use super::{boxed, class, equal, fixed, in_body, lower, open, record, unresolved, variable};
use crate::support::call_of;

/// How many expressions the member's body has.
const EXPRESSIONS: usize = 8;

/// The storage of the member, whose body is that of `g`.
fn member<'db>(ctx: &mut InferenceContext<'db>) -> Pcla<'db> {
    let function = FunctionLoc::of_member(ctx.db, ctx.file, ItemLoc::top_level(1), 0);
    ctx.pcla.fork_body(function, EXPRESSIONS)
}

/// The call at `raw` in the member's body.
fn call<'db>(raw: u32) -> ExprId<'db> {
    ExprId::from_raw(raw.into())
}

/// Where the class of the member is declared: in the call of `name`.
fn site(ctx: &InferenceContext<'_>, name: &str) -> TextRange {
    ctx.expr_diagnostic_range(call_of(ctx, name))
}

/// Merges `child`, declared within the call of `first`.
fn merge<'db>(
    ctx: &mut InferenceContext<'db>,
    child: Pcla<'db>,
    captured: &[InferVarId],
) -> Vec<(InferVarId, Type<'db>)> {
    let site = site(ctx, "first");
    ctx.pcla.merge_body(ctx.db, child, captured, site)
}

#[test]
fn only_the_constraints_connected_to_a_captured_variable_come_back() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let captured = variable(ctx, "outer");
        record(ctx, captured, lower(left));
        let mut child = member(ctx);
        let (related, apart) = (child.variable(call(2), 0), child.variable(call(3), 0));
        assert!(child.record(ctx.db, captured, lower(right), call(1)));
        assert!(child.record(ctx.db, related, lower(open(ctx, captured)), call(2)));
        assert!(child.record(ctx.db, apart, lower(left), call(3)));
        assert_eq!(merge(ctx, child, &[captured]), []);

        // The sources count on from the parent's expressions.
        let first = u32::try_from(ctx.bwsm.body.exprs.len()).expect("a small body");
        let bounds: Vec<_> = ctx.pcla.bounds(captured).collect();
        assert_eq!(bounds.len(), 2);
        assert_eq!(bounds[0].ty, left);
        assert_eq!(bounds[1].ty, right);
        assert_eq!(bounds[1].source, BoundSource::BuilderBody(first + 1));
        let related_bounds: Vec<_> = ctx.pcla.bounds(related).map(|bound| bound.ty).collect();
        assert_eq!(related_bounds, [open(ctx, captured)]);
        assert_eq!(ctx.pcla.bounds(apart).count(), 0);

        ctx.pcla.complete(&[(related, left), (apart, left)]);
        assert_eq!(fixed(ctx, related), Some(left));
        assert_eq!(fixed(ctx, apart), None);
        assert!(ctx.pcla.related_to_other_call(ctx.db, captured));
    });
}

#[test]
fn a_merged_variable_stands_where_its_class_is_declared() {
    in_body(|ctx| {
        let captured = variable(ctx, "outer");
        let mut child = member(ctx);
        let (inner, apart) = (child.variable(call(2), 0), child.variable(call(3), 0));
        child.record(ctx.db, inner, lower(open(ctx, captured)), call(2));
        child.record(ctx.db, apart, lower(class(ctx, "Left")), call(3));
        assert!(ctx.pcla.ancestor_variable(inner), "not known here yet");
        merge(ctx, child, &[captured]);

        for (id, name, within) in [
            (inner, "outer", true),
            (inner, "first", true),
            (inner, "second", false),
            (inner, "sibling", false),
            (apart, "outer", false),
            (captured, "outer", false),
        ] {
            let range = site(ctx, name);
            assert_eq!(
                ctx.pcla.inner_variable_in(id, range),
                within,
                "{id:?} {name}"
            );
        }
        assert!(!ctx.pcla.ancestor_variable(inner));
        assert_eq!(ctx.pcla.local_call(inner), None);
    });
}

#[test]
fn the_calls_of_a_merged_body_belong_to_the_call_around_its_class() {
    in_body(|ctx| {
        let captured = variable(ctx, "outer");
        let mut child = member(ctx);
        let inner = child.variable(call(2), 0);
        child.record(ctx.db, inner, lower(open(ctx, captured)), call(2));
        merge(ctx, child, &[captured]);
        for (name, count) in [("outer", 1), ("first", 1), ("second", 0), ("sibling", 0)] {
            let bounds = ctx.pcla.body_bounds(ctx, call_of(ctx, name));
            assert_eq!(bounds.len(), count, "{name}");
            assert!(bounds.iter().all(|(id, _)| *id == inner), "{name}");
        }
    });
}

/// A variable of an ancestor that only the member names is no variable of the
/// member's calls.
#[test]
fn a_variable_of_the_parent_first_named_in_the_member_is_no_inner_one() {
    in_body(|ctx| {
        let (captured, named) = (variable(ctx, "outer"), variable(ctx, "sibling"));
        let mut child = member(ctx);
        child.record(ctx.db, captured, lower(open(ctx, named)), call(0));
        merge(ctx, child, &[captured]);
        ctx.pcla.complete(&[(named, class(ctx, "Left"))]);
        assert!(fixed(ctx, named).is_some());
        assert!(!ctx.pcla.inner_variable_in(named, site(ctx, "outer")));
    });
}

#[test]
fn the_next_member_numbers_its_calls_after_the_merged_ones() {
    in_body(|ctx| {
        let parent = u32::try_from(ctx.bwsm.body.exprs.len()).expect("a small body");
        let member_size = u32::try_from(EXPRESSIONS).expect("a small body");
        let mut child = member(ctx);
        let grandchild = child.fork_body(ctx.func, 3);
        child.merge_body(ctx.db, grandchild, &[], site(ctx, "first"));
        merge(ctx, child, &[]);
        let next = member(ctx);
        let first = parent + member_size + 3;
        assert_eq!(next.variable(call(0), 0), InferVarId::new(first << 8));
    });
}

#[test]
fn an_equality_with_a_proper_type_fixes_a_receiver() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let captured = variable(ctx, "outer");
        let first = call_of(ctx, "first");
        record(ctx, captured, equal(left));
        let mut child = member(ctx);
        let inner = child.variable(call(2), 0);
        let apart = child.variable(call(3), 0);
        for (id, bound) in [
            (captured, lower(left)),
            (captured, equal(boxed(ctx, open(ctx, inner)))),
            (captured, equal(right)),
            (inner, equal(left)),
            (apart, equal(left)),
        ] {
            assert!(child.record(ctx.db, id, bound, first), "{bound:?}");
        }
        let missing = equal(unresolved(ctx));
        child.commit_candidate(ctx.db, call(2), &[], 1, &[(captured, missing)]);
        // Not what the parent knew, nor what is open or unresolved.
        assert_eq!(
            merge(ctx, child, &[captured]),
            [(captured, right), (inner, left)]
        );
        assert_eq!(ctx.pcla.bounds(captured).count(), 5);
        assert_eq!(fixed(ctx, captured), None);
    });
}

#[test]
fn what_the_member_fixed_is_fixed_in_the_parent() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let call_id = call_of(ctx, "outer");
        let ids = [0, 1, 2, 3, 4].map(|slot| ctx.pcla.variable(call_id, slot));
        for id in ids {
            record(ctx, id, lower(left));
        }
        let [known, changed, fresh, still_open, missing] = ids;
        ctx.pcla.complete(&[(known, left), (changed, left)]);
        let mut child = member(ctx);
        let apart = child.variable(call(3), 0);
        child.record(ctx.db, apart, lower(left), call(3));
        child.complete(&[
            (fresh, right),
            (changed, right),
            (still_open, boxed(ctx, open(ctx, apart))),
            (missing, unresolved(ctx)),
            (apart, right),
        ]);
        // In the order of their numbers, with what the parent knows left out.
        assert_eq!(merge(ctx, child, &ids), [(changed, right), (fresh, right)]);
        let read: Vec<_> = ids.iter().map(|&id| fixed(ctx, id)).collect();
        assert_eq!(read, [Some(left), Some(right), Some(right), None, None]);
    });
}

/// The member's undo records are its own, and the parent's trial undoes the
/// merge.
#[test]
fn a_rejected_attribution_forgets_the_member_it_merged() {
    in_body(|ctx| {
        let (left, captured) = (class(ctx, "Left"), variable(ctx, "outer"));
        record(ctx, captured, lower(left));
        let first = u32::try_from(ctx.bwsm.body.exprs.len()).expect("a small body");
        ctx.pcla.begin_trial();
        ctx.pcla.begin_trial();
        let mut child = member(ctx);
        let inner = child.variable(call(2), 0);
        child.record(ctx.db, inner, lower(open(ctx, captured)), call(2));
        child.complete(&[(captured, left)]);
        merge(ctx, child, &[captured]);
        finish_trial(ctx, true);
        let outer = site(ctx, "outer");
        assert!(ctx.pcla.inner_variable_in(inner, outer));
        assert_eq!(fixed(ctx, captured), Some(left));
        assert!(ctx.pcla.related_to_other_call(ctx.db, captured));

        finish_trial(ctx, false);
        assert!(!ctx.pcla.inner_variable_in(inner, outer));
        assert_eq!(fixed(ctx, captured), None);
        assert!(!ctx.pcla.related_to_other_call(ctx.db, captured));
        assert_eq!(ctx.pcla.bounds(inner).count(), 0);
        ctx.pcla.complete(&[(inner, left)]);
        assert_eq!(fixed(ctx, inner), None);
        // Its numbers are free again.
        let next = member(ctx);
        assert_eq!(next.variable(call(0), 0), InferVarId::new(first << 8));
    });
}
