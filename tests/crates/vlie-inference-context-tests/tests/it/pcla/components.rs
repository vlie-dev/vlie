// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the constraints connected to a variable say of it before its
//! enclosing call is solved. None of these questions changes the body.

use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::InferenceContext;
use vlie_type_model::{InferVarId, Type};
use vlie_type_views::kotlin_view::builtin;

use super::{boxed, class, equal, in_body, lower, open, record, unresolved, upper, variable};
use crate::support::call_of;

/// Commits `bound` of `id` as it is, an unresolved type included.
fn commit<'db>(ctx: &mut InferenceContext<'db>, id: InferVarId, bound: Bound<'db>) {
    let call = call_of(ctx, "first");
    ctx.pcla
        .commit_candidate(ctx.db, call, &[], 1, &[(id, bound)]);
}

/// The second parameter of the call of `name`.
fn second(ctx: &InferenceContext<'_>, name: &str) -> InferVarId {
    ctx.pcla.variable(call_of(ctx, name), 1)
}

#[test]
fn a_variable_is_related_to_the_calls_its_constraints_reach() {
    in_body(|ctx| {
        let (a, a2) = (variable(ctx, "first"), second(ctx, "first"));
        let (b, b2) = (variable(ctx, "second"), second(ctx, "second"));
        let left = class(ctx, "Left");
        let related = |ctx: &InferenceContext<'_>| {
            [a, a2, b, b2].map(|id| ctx.pcla.related_to_other_call(ctx.db, id))
        };
        assert_eq!(related(ctx), [false; 4], "nothing is known");
        record(ctx, a, lower(left));
        record(ctx, b, lower(left));
        assert_eq!(related(ctx), [false; 4], "a common type relates nothing");
        record(ctx, a, upper(open(ctx, a2)));
        record(ctx, b, upper(open(ctx, b2)));
        assert_eq!(related(ctx), [false; 4], "each to its own call");
        record(ctx, b2, lower(boxed(ctx, open(ctx, a2))));
        assert_eq!(related(ctx), [true; 4], "through both directions");
    });
}

#[test]
fn a_receiver_fits_what_its_connected_bounds_allow() {
    in_body(|ctx| {
        let [base, left, right] = ["Base", "Left", "Right"].map(|name| class(ctx, name));
        let (id, related, apart) = (
            variable(ctx, "first"),
            variable(ctx, "second"),
            variable(ctx, "sibling"),
        );
        record(ctx, id, lower(left));
        record(ctx, related, lower(open(ctx, id)));
        // A contradiction elsewhere in the body says nothing of this receiver.
        record(ctx, apart, equal(left));
        record(ctx, apart, equal(right));
        for (bounds, fits) in [
            (vec![], true),
            (vec![(id, upper(base))], true),
            (vec![(id, upper(left))], true),
            (vec![(id, upper(right))], false),
            (vec![(id, equal(base))], true),
            (vec![(id, equal(right))], false),
            (vec![(related, upper(base))], true),
            (vec![(related, upper(right))], false),
            (vec![(id, upper(base)), (related, upper(right))], false),
            (vec![(variable(ctx, "outer"), upper(right))], true),
            (vec![(apart, upper(base))], false),
        ] {
            assert_eq!(ctx.pcla.receiver_fits(ctx.db, &bounds), fits, "{bounds:?}");
        }
        assert_eq!(ctx.pcla.bounds(id).count(), 1);
        assert_eq!(ctx.pcla.bounds(related).count(), 1);
    });
}

#[test]
fn an_argument_conflicts_only_with_what_the_body_says_already() {
    in_body(|ctx| {
        let [base, left, right] = ["Base", "Left", "Right"].map(|name| class(ctx, name));
        let (id, related, broken) = (
            variable(ctx, "first"),
            variable(ctx, "second"),
            variable(ctx, "sibling"),
        );
        record(ctx, id, upper(left));
        record(ctx, related, upper(open(ctx, id)));
        record(ctx, broken, equal(left));
        record(ctx, broken, equal(right));
        for (bounds, conflicts) in [
            (vec![], false),
            (vec![(id, lower(left))], false),
            (vec![(id, lower(right))], true),
            (vec![(id, lower(base))], true),
            (vec![(related, lower(right))], true),
            (vec![(related, lower(left))], false),
            (vec![(variable(ctx, "outer"), lower(right))], false),
            // Two arguments that conflict with each other.
            (
                vec![
                    (variable(ctx, "outer"), equal(left)),
                    (variable(ctx, "outer"), equal(right)),
                ],
                true,
            ),
            // An earlier mistake doesn't make each later call one.
            (vec![(broken, lower(base))], false),
            (vec![(broken, lower(base)), (id, lower(right))], false),
        ] {
            assert_eq!(
                ctx.pcla.argument_conflicts(ctx.db, &bounds),
                conflicts,
                "{bounds:?}"
            );
        }
        assert_eq!(ctx.pcla.bounds(id).count(), 1);
    });
}

#[test]
fn an_argument_type_that_is_open_or_unresolved_conflicts_with_nothing() {
    in_body(|ctx| {
        let (id, other) = (variable(ctx, "first"), variable(ctx, "second"));
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        record(ctx, id, upper(left));
        for ty in [
            open(ctx, other),
            boxed(ctx, open(ctx, other)),
            unresolved(ctx),
            boxed(ctx, unresolved(ctx)),
            Type::new_error(ctx.db),
        ] {
            let bound = (id, lower(ty));
            assert!(!ctx.pcla.argument_conflicts(ctx.db, &[bound]), "{ty:?}");
            let with_proper = [bound, (id, lower(right))];
            assert!(ctx.pcla.argument_conflicts(ctx.db, &with_proper), "{ty:?}");
        }
    });
}

/// The input type of a callback whose parameter is the variable of `first`,
/// after `bounds` of it.
fn input<'db>(ctx: &mut InferenceContext<'db>, bounds: &[Bound<'db>]) -> Option<(Type<'db>, bool)> {
    let id = variable(ctx, "first");
    ctx.pcla.begin_trial();
    for &bound in bounds {
        commit(ctx, id, bound);
    }
    let read = ctx.pcla.callback_input_type(ctx.db, id);
    vlie_inference_context::pcla::finish_trial(ctx, false);
    read
}

#[test]
fn a_callback_reads_the_type_its_parameter_has_so_far() {
    in_body(|ctx| {
        let [base, left, right] = ["Base", "Left", "Right"].map(|name| class(ctx, name));
        let declared = BoundSource::DeclaredBound;
        for (bounds, expected) in [
            (vec![lower(left)], Some((left, true))),
            (vec![equal(left)], Some((left, true))),
            (vec![upper(left)], Some((left, false))),
            (vec![lower(left), upper(base)], Some((left, true))),
            (vec![lower(left), lower(right)], Some((base, true))),
            (vec![upper(left), upper(base)], Some((left, false))),
            (
                vec![lower(left.or_null(ctx.db))],
                Some((left.or_null(ctx.db), true)),
            ),
            // What the parameter declares grounds nothing by itself.
            (
                vec![Bound::equal(left, declared), upper(base)],
                Some((left, false)),
            ),
            (
                vec![Bound::lower(left, declared), lower(left)],
                Some((left, true)),
            ),
            (vec![lower(left), upper(right)], None),
            (vec![], None),
            (vec![lower(unresolved(ctx))], None),
            (vec![lower(unresolved(ctx)), upper(left)], None),
            (vec![equal(boxed(ctx, unresolved(ctx)))], None),
        ] {
            assert_eq!(input(ctx, &bounds), expected, "{bounds:?}");
        }
    });
}

#[test]
fn an_unknown_variable_types_no_callback() {
    in_body(|ctx| {
        let id = variable(ctx, "first");
        assert_eq!(ctx.pcla.callback_input_type(ctx.db, id), None);
        assert!(!ctx.pcla.has_unit_upper_bound(ctx.db, id));
    });
}

#[test]
fn a_callback_reads_through_the_relations_of_its_parameter() {
    in_body(|ctx| {
        let (id, related) = (variable(ctx, "first"), variable(ctx, "second"));
        let left = class(ctx, "Left");
        record(ctx, id, lower(open(ctx, related)));
        assert_eq!(ctx.pcla.callback_input_type(ctx.db, id), None, "both open");
        record(ctx, related, lower(left));
        assert_eq!(ctx.pcla.callback_input_type(ctx.db, id), Some((left, true)));
        // The question fixes nothing.
        assert_eq!(super::fixed(ctx, id), None);
        assert_eq!(ctx.pcla.bounds(id).count(), 1);
    });
}

/// A class type with an open argument says what the input is only once the
/// argument is known, and the argument may still change.
#[test]
fn a_callback_input_with_an_open_argument_waits_for_it() {
    in_body(|ctx| {
        let (id, related) = (variable(ctx, "first"), variable(ctx, "second"));
        let left = class(ctx, "Left");
        record(ctx, id, lower(boxed(ctx, open(ctx, related))));
        assert_eq!(ctx.pcla.callback_input_type(ctx.db, id), None);
        record(ctx, related, lower(left));
        assert_eq!(
            ctx.pcla.callback_input_type(ctx.db, id),
            Some((boxed(ctx, left), false))
        );
    });
}

/// K2 gives a lambda literal the result `Unit` when the variable of its
/// result is at most `Unit`.
#[test]
fn a_result_of_at_most_unit_is_adapted() {
    in_body(|ctx| {
        let unit = Type::new_unit(ctx.db);
        let class_unit = builtin(ctx.db, ctx.view, "Unit");
        for (bounds, adapted) in [
            (vec![upper(unit)], true),
            (vec![equal(unit)], true),
            (vec![upper(class_unit)], true),
            (vec![equal(class_unit)], true),
            (vec![upper(class(ctx, "Left")), upper(unit)], true),
            (vec![lower(unit)], false),
            (vec![lower(class_unit)], false),
            (vec![upper(class_unit.or_null(ctx.db))], false),
            (vec![upper(class(ctx, "Left"))], false),
            (vec![upper(boxed(ctx, unit))], false),
            (vec![], false),
        ] {
            let id = variable(ctx, "first");
            ctx.pcla.begin_trial();
            for &bound in &bounds {
                commit(ctx, id, bound);
            }
            assert_eq!(
                ctx.pcla.has_unit_upper_bound(ctx.db, id),
                adapted,
                "{bounds:?}"
            );
            vlie_inference_context::pcla::finish_trial(ctx, false);
        }
    });
}

#[test]
fn a_unit_bound_reaches_a_result_through_another_variable() {
    in_body(|ctx| {
        let (id, other) = (variable(ctx, "first"), variable(ctx, "second"));
        record(ctx, id, upper(open(ctx, other)));
        assert!(!ctx.pcla.has_unit_upper_bound(ctx.db, id));
        record(ctx, other, upper(Type::new_unit(ctx.db)));
        assert!(ctx.pcla.has_unit_upper_bound(ctx.db, id));
        assert!(ctx.pcla.has_unit_upper_bound(ctx.db, other));
    });
}
