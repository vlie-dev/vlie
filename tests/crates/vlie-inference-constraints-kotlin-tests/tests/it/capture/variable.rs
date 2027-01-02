// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether the captured type a variable resolves to goes up or down.

use super::{CLASSES, Call, Types, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_type_model::Type;

/// A call of a function that returns what `returned` makes of its variable,
/// which has `bounds`.
fn approximated<'db, const N: usize>(
    t: Types<'db>,
    returned: impl Fn(Type<'db>) -> Type<'db>,
    bounds: [Bound<'db>; N],
    ty: Type<'db>,
) -> Type<'db> {
    let mut call = Call::new(t);
    let var = call.var();
    call.session.set_return_type(returned(call.ty(var)));
    call.bound(var, bounds);
    call.approximate(var, ty)
}

#[test]
fn a_type_from_lower_bounds_goes_up() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_in(t.class("Dog")));
    let any = t.any_nullable();
    assert_eq!(
        approximated(t, |var| var, [lower(captured)], captured),
        any,
        "covariant result"
    );
    assert_eq!(
        approximated(
            t,
            |var| t.bare("Consumer", var),
            [lower(captured)],
            captured
        ),
        any,
        "contravariant result without an upper bound"
    );
    assert_eq!(
        approximated(t, |var| var, [lower(captured), upper(any)], dog),
        dog,
        "a type without a capture stays"
    );
}

#[test]
fn a_type_from_upper_bounds_goes_down() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_in(t.class("Dog")));
    for contravariant in [false, true] {
        let returned = |var| {
            if contravariant {
                t.bare("Consumer", var)
            } else {
                var
            }
        };
        assert_eq!(
            approximated(t, returned, [upper(captured)], captured),
            dog,
            "the only bound of a result, contravariant: {contravariant}"
        );
        let captured = t.nullable(captured);
        assert_eq!(
            approximated(
                t,
                returned,
                [lower(Type::null_type(t.db)), upper(captured)],
                captured
            ),
            t.nullable(dog),
            "a null beside the bound, contravariant: {contravariant}"
        );
    }
}

/// The capture of `Self<*>` is the type that `Self` promises, so K2 keeps it
/// for a variable that it bounds from above. Any other capture goes down.
#[test]
fn a_self_typed_upper_bound_is_kept_whatever_gives_it() {
    let fixture = kotlin(&format!("{CLASSES}\ninterface Ordered<O : Comparable<O>>"));
    let t = Types::of(&fixture);
    let owner = t.id("Self");
    let itself = Type::capture_self_placeholder(t.db, owner, 0);
    let promised = t.capture(owner, 0, t.bare("Self", itself), None);
    let inside = t.capture(t.id("Box"), 0, t.star("Self"), None);
    let ordered = t.id("Ordered");
    let comparable = t.bare("Box", Type::capture_self_placeholder(t.db, ordered, 0));
    let comparable = t.capture(ordered, 0, comparable, None);
    let dog = t.captured_out(t.class("Dog"));
    let cases = [
        (promised, promised, "the capture of `Self<*>`"),
        (inside, inside, "the capture of `out Self<*>`"),
        (
            t.both(t.bare("Self", promised), promised),
            t.both(t.bare("Self", promised), promised),
            "`Self<CAP> & CAP`",
        ),
        (t.bare("Self", dog), t.bare("Self", dog), "`Self<CAP>`"),
        (dog, t.nothing(), "the capture of `out Dog`"),
        (t.bare("Box", promised), t.nothing(), "`Box<CAP>`"),
        (
            comparable,
            t.nothing(),
            "a capture that another class bounds",
        ),
    ];
    for source in [
        BoundSource::DeclaredBound,
        BoundSource::IncorporatedFromDeclaredBound,
        BoundSource::Argument(0),
    ] {
        for (bound, expected, case) in cases {
            assert_eq!(
                approximated(t, |var| var, [Bound::upper(bound, source)], bound),
                expected,
                "{case}, {source:?}"
            );
        }
    }
}

#[test]
fn an_equality_keeps_its_captured_type() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let boxed = t.bare("Box", t.captured_out(t.class("Dog")));
    assert_eq!(approximated(t, |var| var, [equal(boxed)], boxed), boxed);
}

#[test]
fn the_solved_bound_of_a_self_typed_capture_keeps_its_identity() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let owner = t.id("Self");
    let itself = Type::capture_self_placeholder(t.db, owner, 0);
    let captured = t.capture(owner, 0, t.bare("Self", itself), None);
    let upper_type = t.bare("Self", captured);
    let inherited = BoundSource::IncorporatedFromDeclaredBound;

    let mut call = Call::new(t);
    let var = call.var();
    call.session.set_return_type(call.ty(var));
    call.bound(
        var,
        [
            Bound::upper(captured, inherited),
            Bound::upper(upper_type, inherited),
        ],
    );
    // CAP <: Self<CAP>, so the two bounds meet in CAP itself.
    assert_eq!(call.solve(var), Some(captured));
    assert!(!call.session.inconsistent);
}
