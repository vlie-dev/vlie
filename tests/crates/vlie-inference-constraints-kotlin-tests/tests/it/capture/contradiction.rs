// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a captured type stays because its approximation breaks a constraint
//! the captured type satisfies.

use super::{CLASSES, Call, Types, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::{Bound, BoundKind, BoundSource};
use vlie_inference_constraints::{Constraint, Rel};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{Type, TypeArg};

const TWO: &str = "
    open class Animal
    class Dog : Animal()
    class Box<T>
    class Two<out A, B>
    class Sink<in A, B>
";

/// `class<ty, Missing>`, where no class is named `Missing`.
fn beside_unresolved<'db>(t: Types<'db>, class: &str, ty: Type<'db>) -> Type<'db> {
    let missing = t.applied(t.missing(), []);
    t.applied(
        t.id(class),
        [TypeArg::Invariant(ty), TypeArg::Invariant(missing)],
    )
}

#[test]
fn a_captured_type_stays_where_its_supertype_breaks_an_upper_bound() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let captured = t.captured_out(t.class("Dog"));
    for (bound, expected, case) in [
        (captured, captured, "CAP <: T <: CAP"),
        (t.class("Dog"), t.class("Dog"), "CAP <: T <: Dog"),
        (t.class("Animal"), t.class("Dog"), "CAP <: T <: Animal"),
    ] {
        let mut call = Call::new(t);
        let var = call.var();
        call.bound(var, [lower(captured), upper(bound)]);
        assert_eq!(call.approximate(var, captured), expected, "{case}");
    }
}

/// The capture of a Java type may hold null, and the `Dog` below it doesn't.
#[test]
fn a_captured_type_stays_where_its_subtype_breaks_a_lower_bound() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let captured = t.captured_in(t.class("Dog"));
    let (platform, nullable) = (t.platform(captured), t.nullable(captured));
    for (bound, expected, case) in [
        (platform, platform, "Nothing? <: T <: CAP!"),
        (
            nullable,
            t.nullable(t.class("Dog")),
            "Nothing? <: T <: CAP?",
        ),
    ] {
        let mut call = Call::new(t);
        let var = call.var();
        call.bound(var, [lower(Type::null_type(t.db)), upper(bound)]);
        assert!(!call.session.inconsistent, "{case}");
        assert_eq!(call.approximate(var, bound), expected, "{case}");
    }
}

/// A bound that names the variable is read with each type in place of it:
/// `CAP <: Self<CAP>` holds and `Self<*> <: Self<Self<*>>` doesn't.
#[test]
fn a_self_bound_keeps_the_capture_that_satisfies_it() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let owner = t.id("Self");
    let itself = Type::capture_self_placeholder(t.db, owner, 0);
    let captured = t.capture(owner, 0, t.bare("Self", itself), None);
    let mut call = Call::new(t);
    let var = call.var();
    let bound = t.bare("Self", call.ty(var));
    call.bound(
        var,
        [
            Bound::upper(bound, BoundSource::DeclaredBound),
            lower(captured),
        ],
    );
    assert_eq!(call.approximate(var, captured), captured);
    assert_eq!(call.solve(var), Some(captured));
    assert!(!call.session.inconsistent);
}

#[test]
fn a_bound_the_captured_type_breaks_too_does_not_keep_it() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let captured = t.captured_out(t.class("Dog"));
    let mut call = Call::new(t);
    let var = call.var();
    call.bound(var, [upper(t.class("Cat")), lower(captured)]);
    assert!(call.session.inconsistent, "CAP(out Dog) is no Cat");
    assert_eq!(call.approximate(var, captured), t.class("Dog"));
}

/// A trial on a failed system tells nothing, so only the bounds of the variable
/// itself are looked at once the system has failed.
#[test]
fn a_failed_system_is_not_tried_again() {
    let fixture = kotlin(TWO);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_out(t.class("Dog")));
    for failed in [false, true] {
        let mut call = Call::new(t);
        let (fixed, var) = (call.var(), call.var());
        let of_var = beside_unresolved(t, "Two", call.ty(var));
        call.bound(fixed, [equal(of_var)]);
        let of_capture = beside_unresolved(t, "Two", captured);
        call.session.fix(t.db, &KotlinPolicy, fixed, of_capture);
        call.bound(var, [lower(captured)]);
        call.session.inconsistent = failed;
        let expected = if failed { dog } else { captured };
        assert_eq!(
            call.approximate(var, captured),
            expected,
            "failed: {failed}"
        );
    }
}

/// `U` is open, and `CAP <: Producer<U>`-like constraints reach it through the
/// bound that names both variables.
#[test]
fn a_bound_with_another_open_variable_is_tried_with_both_types() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_out(t.class("Dog")));
    let (of_capture, of_dog) = (t.bare("Producer", captured), t.bare("Producer", dog));
    for (other_bound, expected, case) in [
        (upper(captured), of_capture, "Dog <: U <: CAP"),
        (upper(dog), of_dog, "Dog <: U <: Dog"),
    ] {
        let mut call = Call::new(t);
        let (var, other) = (call.var(), call.var());
        let of_other = t.bare("Producer", call.ty(other));
        call.bound(other, [other_bound]);
        call.bound(var, [upper(of_other), lower(of_capture)]);
        assert!(!call.session.inconsistent, "{case}");
        assert_eq!(call.approximate(var, of_capture), expected, "{case}");
    }
}

/// Fixing a variable to a type with an unresolved part adds no equality, so
/// the trial reads the variable's own bounds again.
#[test]
fn a_type_with_an_unresolved_part_is_tried_against_its_own_bounds() {
    let fixture = kotlin(TWO);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_out(t.class("Dog")));
    let of_capture = beside_unresolved(t, "Two", captured);
    for (other_bound, expected) in [
        (captured, of_capture),
        (dog, beside_unresolved(t, "Two", dog)),
    ] {
        let mut call = Call::new(t);
        let (var, other) = (call.var(), call.var());
        let of_other = beside_unresolved(t, "Two", call.ty(other));
        call.bound(other, [upper(other_bound)]);
        call.bound(var, [upper(of_other), lower(of_capture)]);
        assert_eq!(call.approximate(var, of_capture), expected);
    }
}

/// A variable fixed before this one was checked against bounds that named this
/// one while it was open. The unresolved part keeps the fixation from telling
/// this variable of the type.
#[test]
fn a_bound_of_a_fixed_variable_is_checked_against_what_it_was_fixed_to() {
    let fixture = kotlin(TWO);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_out(t.class("Dog")));
    for kind in [BoundKind::Lower, BoundKind::Upper, BoundKind::Equal] {
        for (fixed_arg, expected) in [(captured, captured), (dog, dog)] {
            let mut call = Call::new(t);
            let (other, var) = (call.var(), call.var());
            // Each bound makes `T` a subtype of what stands for it in the
            // type the other variable was fixed to.
            let class = if kind == BoundKind::Upper {
                "Sink"
            } else {
                "Two"
            };
            let of = |ty| beside_unresolved(t, class, ty);
            let bound = Bound {
                kind,
                ty: of(call.ty(var)),
                source: BoundSource::Argument(0),
            };
            call.bound(other, [bound]);
            call.session.fix(t.db, &KotlinPolicy, other, of(fixed_arg));
            call.bound(var, [lower(captured)]);
            assert_eq!(
                call.approximate(var, captured),
                expected,
                "{kind:?} bound, fixed with {fixed_arg:?}"
            );
        }
    }
}

#[test]
fn a_variable_fixed_to_a_type_with_this_one_keeps_its_bounds() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, captured) = (t.class("Dog"), t.captured_out(t.class("Dog")));
    for bound_arg in [captured, dog] {
        let mut call = Call::new(t);
        let (other, var) = (call.var(), call.var());
        call.bound(other, [upper(t.bare("Producer", bound_arg))]);
        let of_var = t.bare("Producer", call.ty(var));
        // A direct fixation, as one made before the variable got its bounds.
        call.session.fix(t.db, &KotlinPolicy, other, of_var);
        call.bound(var, [lower(captured)]);
        assert_eq!(
            call.approximate(var, captured),
            bound_arg,
            "Producer<T> <: Producer<{bound_arg:?}>"
        );
    }
}

/// An intersection on the left can satisfy `Key<T>` through either component,
/// so the constraint stays a fork until the system is solved.
#[test]
fn a_captured_type_stays_where_its_supertype_fits_no_branch_of_a_fork() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, cat, animal) = (t.class("Dog"), t.class("Cat"), t.class("Animal"));
    let captured = t.bare("Box", t.captured_out(dog));
    let projected = t.out("Box", dog);
    for (branches, expected, case) in [
        ([captured, cat], captured, "the captured type alone fits"),
        ([captured, projected], projected, "both types fit"),
        ([animal, cat], projected, "neither type fits"),
    ] {
        let mut call = Call::new(t);
        let var = call.var();
        call.bound(var, [lower(captured)]);
        let [first, second] = branches.map(|branch| t.bare("Key", branch));
        let fork = Constraint {
            lhs: t.both(first, second),
            rhs: t.bare("Key", call.ty(var)),
            rel: Rel::Subtype,
            source: BoundSource::Argument(1),
        };
        assert!(call.session.add_constraint(t.db, &KotlinPolicy, fork));
        assert!(call.session.has_pending_work(), "{case}");
        assert_eq!(call.approximate(var, captured), expected, "{case}");
    }
}
