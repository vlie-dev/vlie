// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the calls of a body commit to its storage, and what the storage then
//! says of their variables.

use vlie_inference_constraints::{Bound, BoundKind, BoundSource, InferenceSession};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::pcla::{complete_body_variables, register_body_variables};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferVarId, Type};

use super::{
    argument, boxed, class, equal, fixed, in_body, lower, open, record, unresolved, upper, variable,
};
use crate::support::call_of;

/// The source of a bound that the expression with the number of `expr` in the
/// root body contributes.
fn from_body(expr: vlie_hir_queries::ExprId<'_>) -> BoundSource {
    BoundSource::BuilderBody(expr.into_raw().into_u32())
}

/// Commits `bounds` for a call of `name` with one type parameter.
fn commit<'db>(ctx: &mut InferenceContext<'db>, name: &str, bounds: &[(InferVarId, Bound<'db>)]) {
    let call = call_of(ctx, name);
    ctx.pcla.commit_candidate(ctx.db, call, &[], 1, bounds);
}

#[test]
fn a_recorded_bound_names_the_expression_it_came_from() {
    in_body(|ctx| {
        let (left, base) = (class(ctx, "Left"), class(ctx, "Base"));
        let id = variable(ctx, "outer");
        let expr = argument(ctx, "first", 0);
        for bound in [
            lower(left),
            Bound::upper(base, BoundSource::Argument(3)),
            Bound::equal(left, BoundSource::DeclaredBound),
        ] {
            assert!(ctx.pcla.record(ctx.db, id, bound, expr), "{bound:?}");
        }
        let source = from_body(expr);
        assert_eq!(
            ctx.pcla.bounds(id).collect::<Vec<_>>(),
            [
                Bound::lower(left, source),
                Bound::upper(base, source),
                Bound::equal(left, source),
            ]
        );
        assert_eq!(ctx.pcla.bounds(variable(ctx, "second")).count(), 0);
    });
}

#[test]
fn an_unresolved_type_bounds_nothing_and_makes_no_variable_known() {
    in_body(|ctx| {
        let id = variable(ctx, "outer");
        let call = call_of(ctx, "first");
        for ty in [
            unresolved(ctx),
            Type::new_error(ctx.db),
            boxed(ctx, unresolved(ctx)),
        ] {
            assert!(!ctx.pcla.record(ctx.db, id, lower(ty), call), "{ty:?}");
        }
        assert_eq!(ctx.pcla.bounds(id).count(), 0);
        ctx.pcla.complete(&[(id, class(ctx, "Left"))]);
        assert_eq!(fixed(ctx, id), None);
    });
}

/// Without the standard library `kotlin.Any` has no declaration, and yet it is
/// no unresolved type.
#[test]
fn the_builtin_any_bounds_a_variable() {
    in_body(|ctx| {
        let any = vlie_type_views::kotlin_view::builtin(ctx.db, ctx.view, "Any");
        let id = variable(ctx, "outer");
        record(ctx, id, lower(any));
        let recorded: Vec<_> = ctx.pcla.bounds(id).map(|bound| bound.ty).collect();
        assert_eq!(recorded, [any]);
    });
}

#[test]
fn only_a_known_variable_is_completed() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let (known, mentioned, unknown) = (
            variable(ctx, "outer"),
            variable(ctx, "first"),
            variable(ctx, "second"),
        );
        record(ctx, known, lower(boxed(ctx, open(ctx, mentioned))));
        ctx.pcla
            .complete(&[(known, left), (mentioned, left), (unknown, left)]);
        assert_eq!(fixed(ctx, known), Some(left));
        assert_eq!(fixed(ctx, mentioned), Some(left));
        assert_eq!(fixed(ctx, unknown), None);
        // The last completion stands.
        let right = class(ctx, "Right");
        ctx.pcla.complete(&[(known, right)]);
        assert_eq!(fixed(ctx, known), Some(right));
    });
}

#[test]
fn a_committed_bound_is_attributed_to_the_argument_or_the_call() {
    in_body(|ctx| {
        let (call, arg) = (call_of(ctx, "first"), argument(ctx, "first", 0));
        let id = variable(ctx, "first");
        for (parameter, (source, expected)) in (0..).zip([
            (BoundSource::Argument(0), from_body(arg)),
            (BoundSource::Argument(7), from_body(call)),
            (BoundSource::ExpectedType, from_body(call)),
            (BoundSource::Receiver, from_body(call)),
            (BoundSource::BuilderBody(77), BoundSource::BuilderBody(77)),
            (BoundSource::DeclaredBound, BoundSource::DeclaredBound),
            (BoundSource::Explicit, BoundSource::Explicit),
            (BoundSource::Incorporated, BoundSource::Incorporated),
        ]) {
            let id = InferVarId::new(id.0 + parameter);
            let bound = Bound::lower(class(ctx, "Left"), source);
            ctx.pcla
                .commit_candidate(ctx.db, call, &[arg], 1, &[(id, bound)]);
            let committed: Vec<_> = ctx.pcla.bounds(id).map(|bound| bound.source).collect();
            assert_eq!(committed, [expected], "{source:?}");
        }
    });
}

#[test]
fn a_committed_call_makes_all_its_type_parameters_known() {
    for (count, known, unknown) in [
        (0, &[][..], &[0, 1][..]),
        (1, &[0], &[1, 2, 255]),
        (3, &[0, 1, 2], &[3, 255]),
        (255, &[0, 254], &[255]),
        (256, &[0, 255], &[]),
        (1000, &[0, 255], &[]),
    ] {
        in_body(|ctx| {
            let left = class(ctx, "Left");
            let call = call_of(ctx, "first");
            assert!(!ctx.pcla.committed(call));
            ctx.pcla.commit_candidate(ctx.db, call, &[], count, &[]);
            assert!(ctx.pcla.committed(call));
            assert!(!ctx.pcla.committed(call_of(ctx, "second")));
            for (slots, expected) in [(known, Some(left)), (unknown, None)] {
                for &slot in slots {
                    let id = ctx.pcla.variable(call, slot);
                    ctx.pcla.complete(&[(id, left)]);
                    assert_eq!(fixed(ctx, id), expected, "{slot} of {count}");
                }
            }
        });
    }
}

#[test]
fn a_committed_bound_makes_every_variable_it_names_known() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let (own, other) = (variable(ctx, "outer"), variable(ctx, "second"));
        let bound = lower(boxed(ctx, open(ctx, other)));
        commit(ctx, "first", &[(own, bound)]);
        ctx.pcla.complete(&[(own, left), (other, left)]);
        assert_eq!(fixed(ctx, own), Some(left));
        assert_eq!(fixed(ctx, other), Some(left));
    });
}

#[test]
fn a_call_committed_again_adds_only_what_is_new() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let id = variable(ctx, "first");
        commit(ctx, "first", &[(id, lower(left))]);
        commit(ctx, "first", &[(id, lower(left)), (id, lower(right))]);
        let types: Vec<_> = ctx.pcla.bounds(id).map(|bound| bound.ty).collect();
        assert_eq!(types, [left, right]);
    });
}

/// The bounds `body_bounds` gives for the call of `name`, without sources.
fn bounds_of<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Vec<(InferVarId, BoundKind, Type<'db>)> {
    ctx.pcla
        .body_bounds(ctx, call_of(ctx, name))
        .into_iter()
        .map(|(id, bound)| (id, bound.kind, bound.ty))
        .collect()
}

#[test]
fn the_body_bounds_of_a_call_are_those_of_the_calls_committed_within_it() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let ids = ["outer", "first", "second", "sibling"].map(|name| variable(ctx, name));
        let [outer, first, second, sibling] = ids;
        for id in ids {
            record(ctx, id, lower(left));
        }
        assert_eq!(bounds_of(ctx, "outer"), [], "nothing is committed");
        commit(ctx, "first", &[(outer, upper(left))]);
        assert_eq!(
            bounds_of(ctx, "outer"),
            [(first, BoundKind::Lower, left)],
            "the second call is still open"
        );
        commit(ctx, "outer", &[]);
        commit(ctx, "sibling", &[(sibling, upper(left))]);
        commit(ctx, "second", &[(second, equal(left))]);
        assert_eq!(
            bounds_of(ctx, "outer"),
            [
                (first, BoundKind::Lower, left),
                (second, BoundKind::Lower, left),
                (second, BoundKind::Equal, left),
            ]
        );
        assert_eq!(bounds_of(ctx, "first"), [], "its own are not in its body");
        assert_eq!(bounds_of(ctx, "sibling"), []);
    });
}

#[test]
fn a_candidate_learns_of_the_variables_of_every_call_within() {
    in_body(|ctx| {
        for name in ["first", "second", "sibling", "outer"] {
            commit(ctx, name, &[]);
        }
        let mut session = InferenceSession::new(ctx.view);
        register_body_variables(ctx, &mut session, call_of(ctx, "outer"));
        for (name, known) in [
            ("first", true),
            ("second", true),
            ("sibling", false),
            ("outer", false),
        ] {
            let alias = session.known_postponed_alias(variable(ctx, name));
            assert_eq!(alias.is_some(), known, "{name}");
        }
        assert_eq!(session.vars().len(), 2);
        // A variable it has already is not allocated anew.
        register_body_variables(ctx, &mut session, call_of(ctx, "outer"));
        assert_eq!(session.vars().len(), 2);
    });
}

/// Publishes `types` as the type arguments attributed to the call of `name`.
fn type_args<'db>(ctx: &mut InferenceContext<'db>, name: &str, types: Vec<Type<'db>>) {
    let owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("test", &[name]),
    );
    let call = call_of(ctx, name);
    ctx.in_progress
        .method_type_args
        .insert(call, (owner, types));
}

/// The expected type alone can decide a call whose body adds nothing.
#[test]
fn a_completed_call_publishes_its_type_arguments_without_any_bound() {
    in_body(|ctx| {
        let (left, unit) = (class(ctx, "Left"), Type::new_unit(ctx.db));
        type_args(ctx, "outer", vec![unit, left]);
        type_args(ctx, "sibling", vec![left]);
        let call = call_of(ctx, "outer");
        let expected = [
            (ctx.pcla.variable(call, 0), unit),
            (ctx.pcla.variable(call, 1), left),
            (variable(ctx, "sibling"), left),
        ];
        assert_eq!(
            complete_body_variables(ctx),
            expected
                .into_iter()
                .collect::<rustc_hash::FxHashMap<_, _>>()
        );
    });
}

#[test]
fn only_a_proper_resolved_type_argument_is_published() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let other = open(ctx, variable(ctx, "second"));
        type_args(
            ctx,
            "outer",
            vec![
                other,
                boxed(ctx, other),
                unresolved(ctx),
                Type::new_error(ctx.db),
                left,
            ],
        );
        let last = ctx.pcla.variable(call_of(ctx, "outer"), 4);
        let solved = complete_body_variables(ctx);
        assert_eq!(solved.into_iter().collect::<Vec<_>>(), [(last, left)]);
    });
}

#[test]
fn a_type_argument_past_the_last_slot_is_not_published() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let mut types = vec![left; 256];
        types.extend([right, right]);
        type_args(ctx, "outer", types);
        let solved = complete_body_variables(ctx);
        assert_eq!(solved.len(), 256);
        let last = ctx.pcla.variable(call_of(ctx, "outer"), 255);
        assert_eq!(solved.get(&last), Some(&left));
    });
}

/// The candidate that joined the body decides over what the call alone said.
#[test]
fn a_fixed_variable_overrides_the_type_argument_of_its_call() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let (id, other) = (variable(ctx, "outer"), variable(ctx, "first"));
        type_args(ctx, "outer", vec![left]);
        record(ctx, id, lower(right));
        record(ctx, other, lower(left));
        ctx.pcla.complete(&[(id, right), (other, left)]);
        let solved = complete_body_variables(ctx);
        assert_eq!(solved.get(&id), Some(&right));
        assert_eq!(solved.get(&other), Some(&left));
        assert_eq!(solved.len(), 2);
    });
}
