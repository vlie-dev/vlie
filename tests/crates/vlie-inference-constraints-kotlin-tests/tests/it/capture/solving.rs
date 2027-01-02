// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a call with captured argument types solves its type variable to.

use super::{CLASSES, Call, Types, declared, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::Bound;
use vlie_type_model::{Type, TypeKind};

/// Solves `fun <T> f(..): returned` whose variable has `bound`.
fn solved<'db>(
    t: Types<'db>,
    returned: impl Fn(Type<'db>) -> Type<'db>,
    bound: Bound<'db>,
    case: &str,
) -> Option<Type<'db>> {
    let mut call = Call::new(t);
    let var = call.var();
    call.session.set_return_type(returned(call.ty(var)));
    call.session.push_bound(var, bound);
    let solution = call.solve(var);
    assert!(!call.session.inconsistent, "{case}");
    solution
}

#[test]
fn a_lower_bound_solves_to_its_supertype_by_position() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, animal) = (t.class("Dog"), t.class("Animal"));
    let unit = Type::new_unit(t.db);
    let (of_dog, in_dog) = (t.captured_out(dog), t.captured_in(dog));
    let star = t.captured_out(t.any_nullable());
    let receiver = |receiver| {
        t.non_null(TypeKind::Function {
            receiver: Some(receiver),
            params: Box::default(),
            ret: unit,
            suspend: false,
        })
    };
    for (bound, expected, case) in [
        (of_dog, dog, "CAP(out Dog)"),
        (t.nullable(of_dog), t.nullable(dog), "CAP(out Dog)?"),
        (star, t.any_nullable(), "CAP(*)"),
        (
            t.bare("Producer", of_dog),
            t.bare("Producer", dog),
            "Producer<CAP(out Dog)>",
        ),
        (
            t.out("Box", of_dog),
            t.out("Box", dog),
            "Box<out CAP(out Dog)>",
        ),
        (t.array(of_dog), t.array(dog), "Array<CAP(out Dog)>"),
        (
            t.function(unit, of_dog),
            t.function(unit, dog),
            "(Unit) -> CAP(out Dog)",
        ),
        (
            t.bare("Consumer", in_dog),
            t.bare("Consumer", dog),
            "Consumer<CAP(in Dog)>",
        ),
        (t.in_("Box", of_dog), t.star("Box"), "Box<in CAP(out Dog)>"),
        (receiver(in_dog), receiver(dog), "CAP(in Dog).() -> Unit"),
        (
            t.function(in_dog, unit),
            t.function(dog, unit),
            "(CAP(in Dog)) -> Unit",
        ),
        (
            t.function(of_dog, unit),
            t.function(t.nothing(), unit),
            "(CAP(out Dog)) -> Unit",
        ),
        (
            t.bare("Box", of_dog),
            t.out("Box", dog),
            "Box<CAP(out Dog)>",
        ),
        (t.bare("Box", star), t.star("Box"), "Box<CAP(*)>"),
        (
            t.bare("Box", t.captured_in(animal)),
            t.in_("Box", animal),
            "Box<CAP(in Animal)>",
        ),
        (
            t.bare("Box", t.bare("Box", of_dog)),
            t.out("Box", t.out("Box", dog)),
            "Box<Box<CAP(out Dog)>>",
        ),
        (
            t.bare("Box", t.bare("Box", t.captured_in(animal))),
            t.out("Box", t.in_("Box", animal)),
            "Box<Box<CAP(in Animal)>>",
        ),
        (
            t.in_("Key", t.bare("Box", of_dog)),
            t.star("Key"),
            "Key<in Box<CAP(out Dog)>>",
        ),
    ] {
        assert_eq!(
            solved(t, |var| var, lower(bound), case),
            Some(expected),
            "{case}"
        );
    }
}

#[test]
fn an_upper_bound_solves_a_contravariant_result_to_its_subtype() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let (of_dog, in_dog) = (t.captured_out(dog), t.captured_in(dog));
    for (bound, expected, case) in [
        (in_dog, dog, "CAP(in Dog)"),
        (of_dog, t.nothing(), "CAP(out Dog)"),
        (t.nullable(of_dog), t.nullable(t.nothing()), "CAP(out Dog)?"),
        (t.array(in_dog), t.array(dog), "Array<CAP(in Dog)>"),
        (t.bare("Box", of_dog), t.nothing(), "Box<CAP(out Dog)>"),
        (
            t.bare("Consumer", of_dog),
            t.bare("Consumer", dog),
            "Consumer<CAP(out Dog)>",
        ),
    ] {
        assert_eq!(
            solved(t, |var| t.bare("Consumer", var), upper(bound), case),
            Some(expected),
            "{case}"
        );
    }
}

#[test]
fn an_equality_solves_to_the_captured_type_itself() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let captured = t.captured_out(t.class("Dog"));
    let mut call = Call::new(t);
    let var = call.var();
    call.session.push_bound(var, declared(t.class("Animal")));
    call.session.push_bound(var, equal(captured));
    assert_eq!(call.solve(var), Some(captured));
    assert!(!call.session.inconsistent);
}
