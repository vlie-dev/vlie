// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How approximation ends where captured types lead back to themselves, and
//! how much work nested types take.

use super::{CLASSES, Types, kotlin};
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeArg};

/// The capture of `Self<*>` whose upper bound is what `bound` makes of it.
fn recursive<'db>(t: Types<'db>, bound: impl Fn(Type<'db>) -> Type<'db>) -> Type<'db> {
    let owner = t.id("Self");
    let itself = Type::capture_self_placeholder(t.db, owner, 0);
    t.capture(owner, 0, bound(itself), None)
}

#[test]
fn a_capture_inside_its_own_bound_is_a_star_argument() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    for (bound, expected, case) in [
        (
            recursive(t, |c| t.bare("Self", c)),
            t.star("Self"),
            "invariant",
        ),
        (
            recursive(t, |c| t.bare("Self", t.nullable(c))),
            t.star("Self"),
            "nullable",
        ),
        (
            recursive(t, |c| t.out("Box", c)),
            t.star("Box"),
            "out projection",
        ),
        (
            recursive(t, |c| t.in_("Box", c)),
            t.star("Box"),
            "in projection",
        ),
        (
            recursive(t, |c| t.bare("Producer", c)),
            t.star("Producer"),
            "declared out",
        ),
        (
            recursive(t, |c| t.bare("Consumer", c)),
            t.star("Consumer"),
            "declared in",
        ),
    ] {
        assert_eq!(t.to_super(bound), expected, "{case}");
    }
}

#[test]
fn a_capture_inside_its_own_bound_has_no_narrower_type_below() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (nothing, any) = (t.nothing(), t.any_nullable());
    // The outer `Consumer` turns the direction, so what it holds goes down.
    for (bound, expected, case) in [
        (
            recursive(t, |c| t.bare("Consumer", t.bare("Producer", c))),
            t.bare("Producer", nothing),
            "declared out",
        ),
        (
            recursive(t, |c| t.bare("Consumer", t.bare("Producer", t.nullable(c)))),
            t.bare("Producer", t.nullable(nothing)),
            "nullable",
        ),
        (
            recursive(t, |c| t.bare("Consumer", t.bare("Consumer", c))),
            t.bare("Consumer", any),
            "declared in",
        ),
        (
            recursive(t, |c| t.bare("Consumer", t.out("Box", c))),
            t.out("Box", nothing),
            "out projection",
        ),
        (
            recursive(t, |c| t.bare("Consumer", t.in_("Box", c))),
            t.in_("Box", any),
            "in projection",
        ),
        (
            recursive(t, |c| t.bare("Consumer", t.bare("Box", c))),
            nothing,
            "invariant",
        ),
    ] {
        assert_eq!(t.to_super(bound), t.bare("Consumer", expected), "{case}");
    }
}

#[test]
fn a_capture_inside_its_own_bound_outside_an_argument_goes_to_the_extremes() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (nothing, any) = (t.nothing(), t.any_nullable());
    assert_eq!(t.to_super(recursive(t, |c| t.array(c))), t.array(any));
    assert_eq!(
        t.to_super(recursive(t, |c| t.function(c, c))),
        t.function(nothing, any)
    );
    assert_eq!(
        t.to_super(recursive(t, |c| t.function(t.nullable(c), c))),
        t.function(t.nullable(nothing), any)
    );
}

#[test]
fn a_recursive_capture_with_a_lower_bound_has_nothing_below_itself() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let owner = t.id("Self");
    let itself = Type::capture_self_placeholder(t.db, owner, 0);
    let bound = t.function(itself, t.class("Dog"));
    let captured = t.capture(owner, 0, bound, Some(t.class("Cat")));
    assert_eq!(
        t.to_super(captured),
        t.function(t.nothing(), t.class("Dog")),
        "the lower bound is not unfolded inside the upper one"
    );
}

/// The captures of `Two<*, *>` name each other, so each one's bound is read
/// with the other in place.
#[test]
fn captures_of_one_type_that_bound_each_other_leave_no_placeholder() {
    let fixture = kotlin(
        "class Producer<out T>
         class Two<A : Producer<B>, B : Producer<A>>",
    );
    let t = Types::of(&fixture);
    let owner = t.id("Two");
    let bound_by = |index, other| CaptureBounds {
        index,
        upper: t.bare(
            "Producer",
            Type::capture_self_placeholder(t.db, owner, other),
        ),
        lower: None,
    };
    let captures = Type::capture_group(
        t.db,
        owner,
        CaptureSite::Receiver,
        &[bound_by(0, 1), bound_by(1, 0)],
        Nullability::NotNull,
    );
    // A : Producer<B>, B : Producer<A>, and A is being unfolded already.
    let expected = t.bare("Producer", t.star("Producer"));
    for capture in captures {
        assert_eq!(t.to_super(capture), expected);
        assert_eq!(
            t.to_super(t.nullable(capture)),
            t.nullable(expected),
            "the null of one occurrence is not the other capture's"
        );
    }
}

#[test]
fn another_capture_of_the_same_parameter_is_unfolded() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (boxed, dog) = (t.id("Box"), t.class("Dog"));
    let inner = t.capture(boxed, 0, dog, None);
    let outer = t.capture(boxed, 1, t.bare("Box", inner), None);
    assert_eq!(
        t.to_super(t.bare("Box", outer)),
        t.out("Box", t.out("Box", dog))
    );
    let inner = t.capture(boxed, 0, t.any_nullable(), Some(dog));
    let outer = t.capture(boxed, 1, t.any_nullable(), Some(t.bare("Producer", inner)));
    assert_eq!(t.to_sub(outer), t.bare("Producer", dog));
}

#[test]
fn captures_nested_deeper_than_four_are_not_unfolded() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (boxed, dog) = (t.id("Box"), t.class("Dog"));
    let nested = |depth: u16| {
        (0..depth).fold(dog, |bound, slot| {
            t.bare("Box", t.capture(boxed, slot, bound, None))
        })
    };
    let projected =
        |depth: u16, innermost| (0..depth).fold(innermost, |bound, _| t.out("Box", bound));
    assert_eq!(t.to_super(nested(4)), projected(4, dog));
    assert_eq!(t.to_super(nested(5)), projected(4, t.star("Box")));
    assert_eq!(t.to_super(nested(6)), projected(4, t.star("Box")));

    let nested = |depth: u16| {
        (0..depth).fold(dog, |bound, slot| {
            t.bare(
                "Producer",
                t.capture(boxed, slot, t.any_nullable(), Some(bound)),
            )
        })
    };
    let produced =
        |depth: u16, innermost| (0..depth).fold(innermost, |bound, _| t.bare("Producer", bound));
    assert_eq!(t.to_sub(nested(4)), produced(4, dog));
    assert_eq!(t.to_sub(nested(5)), produced(5, t.nothing()));
}

#[test]
fn structure_deeper_than_the_native_stack_is_approximated() {
    const DEPTH: usize = 20_000;
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let nested = |leaf| (0..DEPTH).fold(leaf, |ty, _| t.bare("Producer", ty));
    assert_eq!(t.to_super(nested(t.captured_out(dog))), nested(dog));
}

/// A type with 2^40 paths to one leaf ends only when each distinct part is
/// approximated once, also inside a capture's bound.
#[test]
fn a_shared_part_is_approximated_once_outside_and_inside_a_capture() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let shared = |leaf| {
        (0..40).fold(leaf, |ty, _| {
            let twice = [TypeArg::Covariant(ty), TypeArg::Covariant(ty)];
            t.applied(t.id("Pair"), twice)
        })
    };
    let captured = t.captured_out(dog);
    assert_eq!(t.to_super(shared(captured)), shared(dog));
    let around = t.capture(t.id("Key"), 0, shared(captured), None);
    assert_eq!(t.to_super(around), shared(dog));
}

/// What a capture's bound goes to outside that capture is not what it goes to
/// inside, where the capture is a star.
#[test]
fn an_approximation_inside_a_capture_is_not_reused_outside() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let captured = recursive(t, |c| t.bare("Producer", t.bare("Self", c)));
    let bound = captured.captured_upper(t.db).expect("a capture");
    let pair = |first, second| {
        t.applied(
            t.id("Pair"),
            [TypeArg::Covariant(first), TypeArg::Covariant(second)],
        )
    };
    let unfolded = t.bare("Producer", t.star("Self"));
    let outside = t.bare("Producer", t.out("Self", unfolded));
    assert_eq!(t.to_super(pair(captured, bound)), pair(unfolded, outside));
    assert_eq!(t.to_super(pair(bound, captured)), pair(outside, unfolded));
}
