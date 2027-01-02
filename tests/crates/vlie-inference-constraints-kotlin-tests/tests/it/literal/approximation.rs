// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an integer literal settles to once its variable resolves.

use super::CLASSES;
use crate::capture::{Call, Types, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::Bound;
use vlie_inference_constraints::{InferencePolicy, Resolution, StepSet};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{
    CaptureBounds, CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

/// What `ty` is for a variable with `bounds`.
fn settled<'db>(
    t: Types<'db>,
    bounds: impl IntoIterator<Item = Bound<'db>>,
    ty: Type<'db>,
) -> Type<'db> {
    let mut call = Call::new(t);
    let var = call.var();
    for bound in bounds {
        call.bound(var, [bound]);
    }
    call.approximate(var, ty)
}

/// What a variable with `bounds` is once its call is solved.
fn solved<'db>(
    t: Types<'db>,
    bounds: impl IntoIterator<Item = Bound<'db>>,
    case: &str,
) -> Option<Type<'db>> {
    let mut call = Call::new(t);
    let var = call.var();
    for bound in bounds {
        call.session.push_bound(var, bound);
    }
    let solution = call.solve(var);
    assert!(!call.session.inconsistent, "{case}");
    solution
}

#[test]
fn a_constant_takes_the_type_of_the_first_upper_bound_that_holds_it() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (int, long, byte) = (t.int(), t.long(), t.byte());
    let (one, three_hundred) = (t.literal(1), t.literal(300));
    let of_operator = t.constant(None, false);
    let number = t.builtin("Number");
    let cases: [(Type<'_>, &[Type<'_>], Type<'_>, &str); 13] = [
        (one, &[], int, "no bound"),
        (one, &[long], long, "Long"),
        (one, &[byte], byte, "Byte"),
        (one, &[t.nullable(long)], long, "Long?"),
        (one, &[t.platform(long)], long, "Long!"),
        (
            one,
            &[t.flexible(long, t.nullable(long))],
            long,
            "(Long..Long?)",
        ),
        (one, &[number], int, "Number holds no constant itself"),
        (one, &[number, long], long, "Number and Long"),
        (one, &[t.nullable(long), long], long, "Long? and Long"),
        (three_hundred, &[byte], int, "300 is no Byte"),
        (
            three_hundred,
            &[t.number(PrimitiveType::Short)],
            t.number(PrimitiveType::Short),
            "300 is a Short",
        ),
        (of_operator, &[byte], int, "an operator gives no Byte"),
        (of_operator, &[long], long, "an operator gives a Long"),
    ];
    for (constant, bounds, expected, case) in cases {
        let bounds = bounds.iter().copied().map(upper);
        assert_eq!(settled(t, bounds, constant), expected, "{case}");
    }
}

#[test]
fn an_unsigned_constant_takes_unsigned_types_alone() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (one, large) = (t.constant(Some(1), true), t.constant(Some(256), true));
    for (constant, bound, expected, case) in [
        (one, None, "UInt", "no bound"),
        (one, Some("ULong"), "ULong", "ULong"),
        (one, Some("UByte"), "UByte", "UByte"),
        (one, Some("Long"), "UInt", "Long holds no unsigned constant"),
        (large, Some("UByte"), "UInt", "256u is no UByte"),
    ] {
        let bounds = bound.map(|name| upper(t.builtin(name)));
        assert_eq!(settled(t, bounds, constant), t.builtin(expected), "{case}");
    }
}

#[test]
fn a_bound_with_an_open_variable_settles_no_constant() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let mut call = Call::new(t);
    let (var, other) = (call.var(), call.var());
    let open = call.ty(other);
    call.bound(var, [upper(open), upper(t.long())]);
    assert_eq!(call.approximate(var, t.literal(1)), t.long());
    let mut call = Call::new(t);
    let (var, other) = (call.var(), call.var());
    let open = call.ty(other);
    call.bound(var, [upper(open)]);
    assert_eq!(call.approximate(var, t.literal(1)), t.int());
}

#[test]
fn a_null_among_the_lower_bounds_makes_the_settled_type_nullable() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let nullable_int = t.nullable(t.builtin("Int"));
    let (never, null) = (t.nothing(), Type::null_type(t.db));
    let nothing_class = t.applied(
        vlie_declaration_index::kotlin_builtin_type_id_in_view(t.db, t.view, "Nothing")
            .expect("kotlin.Nothing"),
        [],
    );
    for (bound, expected, case) in [
        (null, nullable_int, "null"),
        (
            t.nullable(nothing_class),
            nullable_int,
            "a value declared Nothing?",
        ),
        (t.flexible(never, null), nullable_int, "(Nothing..Nothing?)"),
        (never, t.int(), "Nothing"),
        (nothing_class, t.int(), "a value declared Nothing"),
        (t.flexible(never, never), t.int(), "(Nothing..Nothing)"),
        (
            t.nullable(t.builtin("String")),
            t.int(),
            "a nullable type is no null",
        ),
    ] {
        assert_eq!(settled(t, [lower(bound)], t.literal(1)), expected, "{case}");
    }
    assert_eq!(
        settled(t, [lower(null), upper(t.nullable(t.long()))], t.literal(1)),
        t.nullable(t.builtin("Long")),
        "the null joins the type of the upper bound"
    );
}

#[test]
fn an_equality_says_whether_the_settled_type_holds_null() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let one = t.literal(1);
    let null = Type::null_type(t.db);
    assert_eq!(settled(t, [equal(one), lower(null)], one), t.int());
}

#[test]
fn a_literal_stays_until_the_solution_is_approximated() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let one = t.literal(1);
    let mut call = Call::new(t);
    let var = call.var();
    call.bound(var, [lower(one)]);
    let variable = call.session.var(var).expect("the variable");
    let resolved = KotlinPolicy.resolve(t.db, &call.session, variable, StepSet::EqLower);
    assert!(matches!(resolved, Resolution::Solved(ty) if ty == one));
    assert_eq!(call.solve(var), Some(t.int()));
}

#[test]
fn a_call_solves_to_the_type_its_target_gives_the_constant() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (one, one_unsigned) = (t.literal(1), t.constant(Some(1), true));
    let null = Type::null_type(t.db);
    let boxed = |ty| t.bare("Box", ty);
    let nullable = |name| t.nullable(t.builtin(name));
    let cases: [(&[Type<'_>], Option<Type<'_>>, Type<'_>, &str); 8] = [
        (&[one], Some(t.long()), t.long(), "val x: Long = id(1)"),
        (
            &[one],
            Some(t.builtin("Number")),
            t.int(),
            "val x: Number = id(1)",
        ),
        (&[one_unsigned], None, t.builtin("UInt"), "id(1u)"),
        (
            &[one_unsigned],
            Some(t.builtin("ULong")),
            t.builtin("ULong"),
            "val x: ULong = id(1u)",
        ),
        (&[one, null], None, nullable("Int"), "pick(1, null)"),
        (
            &[one, null],
            Some(nullable("Long")),
            nullable("Long"),
            "val x: Long? = pick(1, null)",
        ),
        (&[boxed(one)], None, boxed(t.int()), "id(Box(1))"),
        (
            &[t.int(), one],
            None,
            t.int(),
            "a typed Int beside a constant",
        ),
    ];
    for (arguments, target, expected, case) in cases {
        let bounds = arguments.iter().copied().map(lower);
        assert_eq!(
            solved(t, bounds.chain(target.map(upper)), case),
            Some(expected),
            "{case}"
        );
    }
}

/// Every place a literal can have in a type, with what stands beside it.
fn places<'db>(t: Types<'db>, ty: Type<'db>) -> Vec<(Type<'db>, &'static str)> {
    let string = t.builtin("String");
    let pair = |first, second| t.applied(t.id("Pair"), [first, second]);
    let function = |receiver, param, ret, suspend| {
        t.non_null(TypeKind::Function {
            receiver,
            params: Box::new([string, param]),
            ret,
            suspend,
        })
    };
    vec![
        (pair(TypeArg::Star, TypeArg::Invariant(ty)), "bare argument"),
        (pair(TypeArg::Covariant(ty), TypeArg::Star), "out argument"),
        (
            pair(TypeArg::Contravariant(ty), TypeArg::Star),
            "in argument",
        ),
        (
            t.non_null(TypeKind::Applied {
                base: t.id("Box"),
                args: Box::new([TypeArg::Invariant(string)]),
                outer: Some(t.bare("Box", ty)),
            }),
            "enclosing type",
        ),
        (t.array(ty), "array element"),
        (function(Some(ty), string, string, false), "receiver"),
        (function(None, ty, string, true), "parameter"),
        (function(Some(string), string, ty, false), "return type"),
        (t.both(string, ty), "intersection"),
        (t.flexible(ty, string), "lower end"),
        (t.flexible(string, ty), "upper end"),
        (
            t.capture(t.id("Box"), 3, ty, None),
            "upper bound of a capture",
        ),
        (
            t.capture(t.id("Box"), 3, string, Some(ty)),
            "lower bound of a capture",
        ),
    ]
}

/// The equality keeps the captures, which only the literal step looks into.
#[test]
fn a_literal_inside_a_type_settles_to_its_default_in_every_place() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (signed, unsigned) = (t.literal(1), t.constant(Some(1), true));
    for (constant, default) in [(signed, t.int()), (unsigned, t.builtin("UInt"))] {
        let expected = places(t, default);
        for ((ty, place), (expected, _)) in places(t, constant).into_iter().zip(expected) {
            // The bound that gives a literal on its own another type doesn't
            // reach the literals inside one.
            let bounds = [equal(ty), upper(t.long())];
            assert_eq!(settled(t, bounds, ty), expected, "{place}");
            assert_eq!(
                settled(t, [equal(ty)], t.nullable(ty)),
                t.nullable(expected),
                "{place} of a nullable type"
            );
        }
    }
}

#[test]
fn a_literal_in_the_bound_of_a_sibling_capture_settles() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let owner = t.id("Pair");
    let group = |ty| {
        let names = |index| Type::capture_self_placeholder(t.db, owner, index);
        let bound = |index, upper| CaptureBounds {
            index,
            upper,
            lower: None,
        };
        let second = t.applied(
            owner,
            [TypeArg::Invariant(names(0)), TypeArg::Invariant(ty)],
        );
        Type::capture_group(
            t.db,
            owner,
            CaptureSite::Receiver,
            &[bound(0, t.bare("Box", names(1))), bound(1, second)],
            Nullability::NotNull,
        )[0]
    };
    let captured = group(t.literal(1));
    assert_eq!(settled(t, [equal(captured)], captured), group(t.int()));
}

#[test]
fn a_type_without_a_literal_is_the_same_type() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    for (ty, place) in places(t, t.long()) {
        assert_eq!(settled(t, [equal(ty)], ty), ty, "{place}");
    }
}

#[test]
fn a_literal_deeper_than_the_native_stack_settles() {
    const DEPTH: usize = 2_000;
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let nested = |leaf| (0..DEPTH).fold(leaf, |ty, _| t.bare("Box", ty));
    assert_eq!(
        solved(t, [lower(nested(t.literal(1)))], "nested"),
        Some(nested(t.int()))
    );
}

/// A type with 2^40 paths to one literal ends only when each distinct part is
/// visited once.
#[test]
fn a_shared_part_settles_once() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let shared = |leaf| {
        (0..40).fold(leaf, |ty, _| {
            t.applied(
                t.id("Pair"),
                [TypeArg::Invariant(ty), TypeArg::Invariant(ty)],
            )
        })
    };
    assert_eq!(
        solved(t, [lower(shared(t.literal(1)))], "shared"),
        Some(shared(t.int()))
    );
}
