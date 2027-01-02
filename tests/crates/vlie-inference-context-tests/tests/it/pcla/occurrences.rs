// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Variables inside types: where one may stand, and what an occurrence reads
//! as once the variable has a type.

use vlie_inference_context::InferenceContext;
use vlie_type_model::{CaptureSite, Type, TypeArg, TypeKind, WarningEnhancementOrigin};
use vlie_type_views::kotlin_view::builtin;

use super::{
    applied, boxed, class, fixed, in_body, local, lower, not_null, open, platform, record, variable,
};

/// A function type with these parts, of which the others are `Left`.
fn function<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<Type<'db>>,
    param: Option<Type<'db>>,
    ret: Option<Type<'db>>,
) -> Type<'db> {
    let left = class(ctx, "Left");
    let kind = TypeKind::Function {
        receiver,
        params: Box::new([left, param.unwrap_or(left)]),
        ret: ret.unwrap_or(left),
        suspend: false,
    };
    not_null(ctx, kind)
}

/// A capture of the parameter of `Box`.
fn captured<'db>(
    ctx: &InferenceContext<'db>,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
) -> Type<'db> {
    let TypeKind::Applied { base, .. } = class(ctx, "Box").kind(ctx.db) else {
        panic!("Box is a class");
    };
    let kind = TypeKind::Captured {
        owner: *base,
        index: 0,
        upper,
        lower,
        site: CaptureSite::Receiver,
        siblings: Box::new([]),
    };
    not_null(ctx, kind)
}

/// Every place in a type that a type can stand at, filled with `part`.
fn places<'db>(ctx: &InferenceContext<'db>, part: Type<'db>) -> Vec<(&'static str, Type<'db>)> {
    let left = class(ctx, "Left");
    let argument = |argument| applied(ctx, "Box", Box::new([argument]));
    let TypeKind::Applied { base, .. } = left.kind(ctx.db) else {
        panic!("Left is a class");
    };
    let outer = TypeKind::Applied {
        base: *base,
        args: Box::new([]),
        outer: Some(boxed(ctx, part)),
    };
    let intersection = TypeKind::Intersection(Box::new([left, part]));
    let flexible = |lower, upper| not_null(ctx, TypeKind::Flexible { lower, upper });
    vec![
        ("the type itself", part),
        ("an argument", argument(TypeArg::Invariant(part))),
        ("an out argument", argument(TypeArg::Covariant(part))),
        ("an in argument", argument(TypeArg::Contravariant(part))),
        ("an enclosing type", not_null(ctx, outer)),
        ("an element", not_null(ctx, TypeKind::Array(part))),
        ("a receiver", function(ctx, Some(part), None, None)),
        ("a parameter", function(ctx, None, Some(part), None)),
        ("a result", function(ctx, None, None, Some(part))),
        ("an intersection", not_null(ctx, intersection)),
        ("a lower end", flexible(part, left)),
        ("an upper end", flexible(left, part)),
        ("an upper bound", captured(ctx, part, None)),
        ("a lower bound", captured(ctx, left, Some(part))),
        ("two levels", boxed(ctx, boxed(ctx, part))),
        (
            "an enhancement",
            left.with_warning_enhancement(
                ctx.db,
                boxed(ctx, part),
                WarningEnhancementOrigin::JavaAnnotation,
            ),
        ),
    ]
}

#[test]
fn a_bound_makes_a_variable_known_wherever_it_names_it() {
    let mut count = 0;
    in_body(|ctx| count = places(ctx, class(ctx, "Left")).len());
    for index in 0..count {
        in_body(|ctx| {
            let (id, named) = (variable(ctx, "outer"), variable(ctx, "second"));
            let (place, ty) = places(ctx, open(ctx, named))[index];
            record(ctx, id, lower(ty));
            let left = class(ctx, "Left");
            ctx.pcla.complete(&[(named, left)]);
            assert_eq!(fixed(ctx, named), Some(left), "{place}");
        });
    }
}

#[test]
fn a_fixed_variable_is_replaced_wherever_a_type_names_it() {
    in_body(|ctx| {
        let (id, right) = (variable(ctx, "outer"), class(ctx, "Right"));
        record(ctx, id, lower(right));
        ctx.pcla.complete(&[(id, right)]);
        for ((place, open), (_, read)) in places(ctx, open(ctx, id))
            .into_iter()
            .zip(places(ctx, right))
        {
            assert_eq!(ctx.pcla.substitute_fixed(ctx.db, open), read, "{place}");
        }
        let star = applied(ctx, "Box", Box::new([TypeArg::Star]));
        assert_eq!(ctx.pcla.substitute_fixed(ctx.db, star), star);
    });
}

#[test]
fn a_variable_of_one_call_and_of_another_body_makes_nothing_known() {
    in_body(|ctx| {
        let (id, own) = (variable(ctx, "outer"), variable(ctx, "second"));
        let left = class(ctx, "Left");
        record(ctx, id, lower(boxed(ctx, local(ctx, own))));
        ctx.pcla.complete(&[(own, left)]);
        assert_eq!(fixed(ctx, own), None);
    });
}

#[test]
fn an_occurrence_keeps_its_own_nullability_when_it_is_replaced() {
    in_body(|ctx| {
        let (id, still_open) = (variable(ctx, "outer"), variable(ctx, "first"));
        let left = class(ctx, "Left");
        let var = open(ctx, id);
        record(ctx, id, lower(boxed(ctx, open(ctx, still_open))));
        let maybe = left.or_null(ctx.db);
        let java = platform(ctx, left);
        // (fixed to, as α, as α?, as α!). K2 reads `α!` as `α..α?`, whose ends
        // are the same type for a nullable solution.
        for (solution, plain, nullable, flexible) in [
            (left, left, maybe, java),
            (maybe, maybe, maybe, maybe),
            (java, java, maybe, java),
        ] {
            ctx.pcla.complete(&[(id, solution)]);
            for (occurrence, expected) in [
                (var, plain),
                (var.or_null(ctx.db), nullable),
                (platform(ctx, var), flexible),
                (boxed(ctx, var.or_null(ctx.db)), boxed(ctx, nullable)),
                (open(ctx, still_open), open(ctx, still_open)),
            ] {
                assert_eq!(
                    ctx.pcla.substitute_fixed(ctx.db, occurrence),
                    expected,
                    "{solution:?} at {occurrence:?}"
                );
            }
        }
    });
}

/// `α!` is the solution made flexible. What a Java annotation in warning mode
/// says of the solution stays as it was.
#[test]
fn a_platform_occurrence_keeps_the_warning_of_what_replaces_it() {
    in_body(|ctx| {
        let origin = WarningEnhancementOrigin::JavaAnnotation;
        let left = class(ctx, "Left");
        let warned = left.with_warning_enhancement(ctx.db, left.or_null(ctx.db), origin);
        let expected =
            platform(ctx, left).with_warning_enhancement(ctx.db, left.or_null(ctx.db), origin);
        let id = variable(ctx, "outer");
        let occurrence = platform(ctx, open(ctx, id));
        record(ctx, id, lower(left));

        ctx.pcla.push_input_view(vec![(id, warned)]);
        assert_eq!(ctx.pcla.receiver_lookup_type(ctx.db, occurrence), expected);
        ctx.pcla.pop_input_view();
        ctx.pcla.complete(&[(id, warned)]);
        assert_eq!(ctx.pcla.substitute_fixed(ctx.db, occurrence), expected);
    });
}

#[test]
fn the_innermost_view_of_a_callback_input_types_the_lookup() {
    in_body(|ctx| {
        let (left, right) = (class(ctx, "Left"), class(ctx, "Right"));
        let (id, other) = (variable(ctx, "outer"), variable(ctx, "first"));
        let (var, second) = (open(ctx, id), open(ctx, other));
        let read = |ctx: &InferenceContext<'_>, expected: [&str; 2]| {
            let types = [id, other].map(|id| {
                let ty = ctx.pcla.receiver_lookup_type(ctx.db, open(ctx, id));
                [("Left", class(ctx, "Left")), ("Right", class(ctx, "Right"))]
                    .iter()
                    .find_map(|&(name, class)| (ty == class).then_some(name))
                    .unwrap_or("open")
            });
            assert_eq!(types, expected);
        };
        read(ctx, ["open", "open"]);
        ctx.pcla.push_input_view(vec![(id, left), (other, left)]);
        read(ctx, ["Left", "Left"]);
        ctx.pcla.push_input_view(vec![(id, right)]);
        read(ctx, ["Right", "Left"]);
        // The value types keep the variables.
        assert_eq!(ctx.pcla.substitute_fixed(ctx.db, var), var);
        assert_eq!(ctx.pcla.substitute_fixed(ctx.db, second), second);
        ctx.pcla.pop_input_view();
        read(ctx, ["Left", "Left"]);
        ctx.pcla.pop_input_view();
        read(ctx, ["open", "open"]);
    });
}

#[test]
fn a_view_types_only_a_receiver_that_is_the_variable_itself() {
    in_body(|ctx| {
        let left = class(ctx, "Left");
        let var = open(ctx, variable(ctx, "outer"));
        let any = builtin(ctx.db, ctx.view, "Any");
        ctx.pcla
            .push_input_view(vec![(variable(ctx, "outer"), left)]);
        let intersection = |parts| not_null(ctx, TypeKind::Intersection(parts));
        let flexible = |lower, upper| not_null(ctx, TypeKind::Flexible { lower, upper });
        for (ty, expected) in [
            (var, left),
            (var.or_null(ctx.db), left.or_null(ctx.db)),
            (platform(ctx, var), platform(ctx, left)),
            (intersection(Box::new([var, any])), left),
            (
                flexible(var, var.or_null(ctx.db)),
                flexible(left, left.or_null(ctx.db)),
            ),
            (boxed(ctx, var), boxed(ctx, var)),
            (
                not_null(ctx, TypeKind::Array(var)),
                not_null(ctx, TypeKind::Array(var)),
            ),
            (left, left),
        ] {
            assert_eq!(
                ctx.pcla.receiver_lookup_type(ctx.db, ty),
                expected,
                "{ty:?}"
            );
        }
    });
}

#[test]
#[should_panic(expected = "callback member lookup view")]
fn a_view_is_popped_once() {
    in_body(|ctx| {
        ctx.pcla.push_input_view(Vec::new());
        ctx.pcla.pop_input_view();
        ctx.pcla.pop_input_view();
    });
}

/// A type shared by many parts is read once, so a deep one costs no more than
/// its height.
#[test]
fn a_type_with_many_shared_parts_is_searched_once() {
    in_body(|ctx| {
        let named = variable(ctx, "second");
        let mut ty = open(ctx, named);
        for _ in 0..64 {
            ty = function(ctx, None, Some(ty), Some(ty));
        }
        record(ctx, variable(ctx, "outer"), lower(ty));
        let left = class(ctx, "Left");
        ctx.pcla.complete(&[(named, left)]);
        assert_eq!(fixed(ctx, named), Some(left));
    });
}
