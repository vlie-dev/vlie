// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What approximation makes of a captured type in each position of a type.

use super::{CLASSES, Types, kotlin};
use vlie_type_model::{Type, TypeArg, TypeKind};

/// A type, its approximation and what the case is.
type Case<'db> = (Type<'db>, Type<'db>, &'static str);

fn assert_supertypes<'db>(t: Types<'db>, cases: &[Case<'db>]) {
    for &(ty, expected, case) in cases {
        assert_eq!(t.to_super(ty), expected, "{case}");
    }
}

fn assert_subtypes<'db>(t: Types<'db>, cases: &[Case<'db>]) {
    for &(ty, expected, case) in cases {
        assert_eq!(t.to_sub(ty), expected, "{case}");
    }
}

#[test]
fn a_captured_type_goes_to_its_upper_bound_with_its_own_null() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let of_dog = t.captured_out(dog);
    let of_nullable_dog = t.captured_out(t.nullable(dog));
    assert_supertypes(
        t,
        &[
            (of_dog, dog, "CAP(out Dog)"),
            (t.nullable(of_dog), t.nullable(dog), "CAP(out Dog)?"),
            (t.platform(of_dog), t.platform(dog), "CAP(out Dog)!"),
            (
                t.platform(of_nullable_dog),
                t.nullable(dog),
                "CAP(out Dog?)! is known to hold null",
            ),
            (t.captured_in(dog), t.any_nullable(), "CAP(in Dog)"),
        ],
    );
}

#[test]
fn a_captured_type_goes_down_to_its_lower_bound_or_to_nothing() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let (of_dog, in_dog) = (t.captured_out(dog), t.captured_in(dog));
    assert_subtypes(
        t,
        &[
            (of_dog, t.nothing(), "CAP(out Dog)"),
            (
                t.nullable(of_dog),
                t.nullable(t.nothing()),
                "CAP(out Dog)? holds null alone",
            ),
            (t.platform(of_dog), t.nothing(), "CAP(out Dog)!"),
            (in_dog, dog, "CAP(in Dog)"),
            (t.nullable(in_dog), t.nullable(dog), "CAP(in Dog)?"),
            (
                t.platform(in_dog),
                dog,
                "CAP(in Dog)! has the non-null Dog below it",
            ),
        ],
    );
}

#[test]
fn a_captured_primitive_bound_becomes_the_nullable_kotlin_class() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let int = Type::new_primitive(t.db, vlie_type_model::PrimitiveType::Int);
    assert_eq!(
        t.to_super(t.nullable(t.captured_out(int))),
        t.nullable(t.builtin("Int"))
    );
}

#[test]
fn a_projected_or_declared_variance_argument_follows_its_variance_up() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let (of_dog, in_dog) = (t.captured_out(dog), t.captured_in(dog));
    assert_supertypes(
        t,
        &[
            (
                t.out("Box", of_dog),
                t.out("Box", dog),
                "Box<out CAP(out Dog)>",
            ),
            (
                t.in_("Box", in_dog),
                t.in_("Box", dog),
                "Box<in CAP(in Dog)>",
            ),
            (
                t.in_("Box", of_dog),
                t.star("Box"),
                "Box<in Nothing> is Box<*>",
            ),
            (
                t.bare("Producer", of_dog),
                t.bare("Producer", dog),
                "Producer<CAP(out Dog)>",
            ),
            (
                t.bare("Consumer", in_dog),
                t.bare("Consumer", dog),
                "Consumer<CAP(in Dog)>",
            ),
            (
                t.bare("Consumer", of_dog),
                t.bare("Consumer", t.nothing()),
                "Consumer<CAP(out Dog)>",
            ),
        ],
    );
}

#[test]
fn a_projected_or_declared_variance_argument_follows_its_variance_down() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let (of_dog, in_dog) = (t.captured_out(dog), t.captured_in(dog));
    let of_nothing = t.captured_out(t.nothing());
    assert_subtypes(
        t,
        &[
            (
                t.out("Box", in_dog),
                t.out("Box", dog),
                "Box<out CAP(in Dog)>",
            ),
            (
                t.in_("Box", of_dog),
                t.in_("Box", dog),
                "Box<in CAP(out Dog)>",
            ),
            (
                t.in_("Box", of_nothing),
                t.in_("Box", t.nothing()),
                "Box<in CAP(out Nothing)> keeps its projection, as Box<*> is above it",
            ),
            (
                t.bare("Producer", of_dog),
                t.bare("Producer", t.nothing()),
                "Producer<CAP(out Dog)>",
            ),
            (
                t.bare("Consumer", of_dog),
                t.bare("Consumer", dog),
                "Consumer<CAP(out Dog)>",
            ),
        ],
    );
}

#[test]
fn a_bare_invariant_argument_becomes_the_narrowest_projection_above() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, any) = (t.class("Dog"), t.any_nullable());
    let boxed = t.id("Box");
    let java_object = t.applied(
        vlie_salsa::TypeId::new(
            t.db,
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::from_segments("java.lang", &["Object"]),
        ),
        [],
    );
    let in_nothing = |upper| t.capture(boxed, 2, upper, Some(t.nothing()));
    assert_supertypes(
        t,
        &[
            (
                t.bare("Box", t.captured_out(dog)),
                t.out("Box", dog),
                "Box<CAP(out Dog)>",
            ),
            (
                t.bare("Box", t.captured_out(any)),
                t.star("Box"),
                "Box<CAP(*)>",
            ),
            (
                t.bare("Box", t.captured_out(t.builtin("Any"))),
                t.out("Box", t.builtin("Any")),
                "Box<CAP(out Any)> holds no null",
            ),
            (
                t.bare("Box", t.captured_out(java_object)),
                t.star("Box"),
                "Box<CAP(out Object)>",
            ),
            (
                t.bare("Box", t.captured_in(dog)),
                t.in_("Box", dog),
                "Box<CAP(in Dog)>",
            ),
            (
                t.bare("Box", in_nothing(dog)),
                t.out("Box", dog),
                "Box<CAP(in Nothing)> under an upper bound",
            ),
            (
                t.bare("Box", in_nothing(any)),
                t.star("Box"),
                "Box<CAP(in Nothing)>",
            ),
            (
                t.bare("Box", t.bare("Producer", t.captured_out(any))),
                t.out("Box", t.bare("Producer", any)),
                "Box<Producer<CAP(*)>>",
            ),
        ],
    );
}

#[test]
fn an_argument_the_class_declares_no_parameter_for_is_invariant() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let of = |arg| t.applied(t.missing(), [arg]);
    assert_eq!(
        t.to_super(of(TypeArg::Invariant(t.captured_out(dog)))),
        of(TypeArg::Covariant(dog))
    );
}

#[test]
fn no_subtype_but_nothing_has_another_bare_invariant_argument() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let boxed = t.bare("Box", t.captured_in(dog));
    assert_subtypes(
        t,
        &[
            (boxed, t.nothing(), "Box<CAP(in Dog)>"),
            (
                t.nullable(boxed),
                t.nullable(t.nothing()),
                "Box<CAP(in Dog)>?",
            ),
            (
                t.applied(
                    t.id("Pair"),
                    [
                        TypeArg::Invariant(dog),
                        TypeArg::Invariant(t.captured_in(dog)),
                    ],
                ),
                t.nothing(),
                "Pair<Dog, CAP(in Dog)>",
            ),
            (
                t.applied(
                    t.id("Pair"),
                    [
                        TypeArg::Invariant(dog),
                        TypeArg::Covariant(t.captured_in(dog)),
                    ],
                ),
                t.applied(
                    t.id("Pair"),
                    [TypeArg::Invariant(dog), TypeArg::Covariant(dog)],
                ),
                "Pair<Dog, out CAP(in Dog)> keeps the argument without a capture",
            ),
        ],
    );
}

#[test]
fn every_kind_of_unchanged_part_stays_beside_a_changed_one() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, cat) = (t.class("Dog"), t.class("Cat"));
    let member = t.non_null(TypeKind::Applied {
        base: t.id("Box"),
        args: Box::new([TypeArg::Star]),
        outer: Some(t.bare("Box", cat)),
    });
    for (kept, case) in [
        (dog, "class"),
        (t.in_("Box", dog), "in projection"),
        (t.out("Box", dog), "out projection"),
        (t.bare("Consumer", dog), "declared variance"),
        (t.bare("Box", dog), "invariant argument"),
        (member, "member class"),
        (t.array(dog), "array"),
        (t.function(dog, cat), "function"),
        (t.both(dog, cat), "intersection"),
        (t.flexible(dog, t.nullable(dog)), "flexible"),
        (t.nothing(), "Nothing"),
    ] {
        let with = |arg| {
            t.applied(
                t.id("Pair"),
                [TypeArg::Invariant(kept), TypeArg::Covariant(arg)],
            )
        };
        let captured = t.captured_out(dog);
        assert_eq!(t.to_super(with(captured)), with(dog), "{case}");
        let in_place = |arg| {
            t.applied(
                t.id("Pair"),
                [TypeArg::Contravariant(kept), TypeArg::Covariant(arg)],
            )
        };
        assert_eq!(
            t.to_super(in_place(captured)),
            in_place(dog),
            "{case} under `in` is no star"
        );
    }
}

#[test]
fn an_enclosing_type_is_approximated_with_its_member_class() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let member = |outer, arg| {
        t.non_null(TypeKind::Applied {
            base: t.id("Key"),
            args: Box::new([TypeArg::Invariant(arg)]),
            outer: Some(outer),
        })
    };
    let captured = t.captured_in(dog);
    assert_eq!(
        t.to_super(member(t.bare("Box", captured), dog)),
        member(t.in_("Box", dog), dog)
    );
    assert_eq!(
        t.to_sub(member(t.out("Box", captured), dog)),
        member(t.out("Box", dog), dog)
    );
    for (outer, case) in [
        (t.bare("Box", captured), "Box<CAP>.Key<Dog>"),
        (t.nullable(t.bare("Box", captured)), "Box<CAP>?.Key<Dog>"),
    ] {
        assert_eq!(
            t.to_sub(member(outer, dog)),
            t.nothing(),
            "no type below the outer of {case} holds a member"
        );
    }
}

#[test]
fn an_array_element_keeps_the_direction_of_the_array() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let array = t.nullable(t.array(t.captured_in(dog)));
    assert_eq!(
        t.to_super(array),
        t.nullable(t.array(t.any_nullable())),
        "to a supertype"
    );
    assert_eq!(t.to_sub(array), t.nullable(t.array(dog)), "to a subtype");
}

/// `suspend receiver.(params) -> ret`, or null.
fn nullable_function<'db>(
    t: Types<'db>,
    receiver: Option<Type<'db>>,
    params: [Type<'db>; 2],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    t.nullable(t.non_null(TypeKind::Function {
        receiver,
        params: Box::new(params),
        ret,
        suspend,
    }))
}

#[test]
fn a_function_type_turns_its_receiver_and_parameters_around() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, cat, any) = (t.class("Dog"), t.class("Cat"), t.any_nullable());
    let function =
        |receiver, params, ret, suspend| nullable_function(t, receiver, params, ret, suspend);
    let captured = t.captured_in(dog);
    // One changed part at a time shows that each is looked at, and that the
    // others keep their places.
    for suspend in [false, true] {
        assert_supertypes(
            t,
            &[
                (
                    function(Some(captured), [cat, t.array(cat)], cat, suspend),
                    function(Some(dog), [cat, t.array(cat)], cat, suspend),
                    "receiver",
                ),
                (
                    function(Some(cat), [captured, t.array(cat)], cat, suspend),
                    function(Some(cat), [dog, t.array(cat)], cat, suspend),
                    "first parameter",
                ),
                (
                    function(None, [cat, captured], t.array(cat), suspend),
                    function(None, [cat, dog], t.array(cat), suspend),
                    "second parameter",
                ),
                (
                    function(None, [cat, t.array(cat)], captured, suspend),
                    function(None, [cat, t.array(cat)], any, suspend),
                    "return type",
                ),
            ],
        );
        assert_eq!(
            t.to_sub(function(Some(captured), [cat, captured], captured, suspend)),
            function(Some(any), [cat, any], dog, suspend),
            "to a subtype"
        );
    }
}

#[test]
fn both_ends_of_a_flexible_type_go_the_same_way() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let dog = t.class("Dog");
    let (of_dog, in_dog) = (t.captured_out(dog), t.captured_in(dog));
    assert_supertypes(
        t,
        &[
            (
                t.flexible(of_dog, t.nullable(of_dog)),
                t.flexible(dog, t.nullable(dog)),
                "(CAP(out Dog)..CAP(out Dog)?)",
            ),
            (
                t.flexible(dog, t.captured_out(t.class("Animal"))),
                t.flexible(dog, t.class("Animal")),
                "the upper end alone",
            ),
            (
                t.flexible(of_dog, t.class("Animal")),
                t.flexible(dog, t.class("Animal")),
                "the lower end alone",
            ),
        ],
    );
    assert_eq!(
        t.to_sub(t.flexible(in_dog, t.nullable(in_dog))),
        t.flexible(dog, t.nullable(dog))
    );
}

#[test]
fn an_intersection_approximates_each_component() {
    let fixture = kotlin(CLASSES);
    let t = Types::of(&fixture);
    let (dog, animal) = (t.class("Dog"), t.class("Animal"));
    let (boxed, key) = (t.star("Box"), t.star("Key"));
    let captured = t.captured_out(boxed);
    assert_supertypes(
        t,
        &[
            (t.both(captured, key), t.both(boxed, key), "CAP & Key<*>"),
            (t.both(key, captured), t.both(key, boxed), "Key<*> & CAP"),
            (
                t.nullable(t.both(captured, key)),
                t.nullable(t.both(boxed, key)),
                "(CAP & Key<*>)?",
            ),
        ],
    );
    assert_subtypes(
        t,
        &[
            (
                t.both(t.captured_in(dog), animal),
                t.both(dog, animal),
                "CAP(in Dog) & Animal",
            ),
            (
                t.both(key, captured),
                t.nothing(),
                "a component without a subtype leaves none",
            ),
            (
                t.nullable(t.both(captured, captured)),
                t.nullable(t.nothing()),
                "a nullable intersection still holds null",
            ),
        ],
    );
}

#[test]
fn a_definitely_non_null_capture_goes_to_its_non_null_bound() {
    let source = format!("{CLASSES}\nclass Unbounded<U>\nclass NonNull<V : Any>");
    let fixture = kotlin(&source);
    let t = Types::of(&fixture);
    let parameter = |owner| {
        t.non_null(TypeKind::TypeParam {
            owner: t.id(owner),
            index: 0,
        })
    };
    let (string, any) = (t.builtin("String"), t.builtin("Any"));
    let (unbounded, non_null) = (parameter("Unbounded"), parameter("NonNull"));
    for (bound, expected, case) in [
        (string, string, "String"),
        (any, any, "Any"),
        (
            unbounded,
            t.both(unbounded, any),
            "a parameter that holds null",
        ),
        (non_null, non_null, "a parameter that holds none"),
    ] {
        let captured = t.captured_out(t.nullable(bound));
        assert_supertypes(
            t,
            &[
                (t.both(captured, any), expected, case),
                (t.both(any, captured), expected, case),
            ],
        );
    }
    let captured = t.captured_out(t.nullable(string));
    assert_supertypes(
        t,
        &[
            (
                t.nullable(t.both(captured, any)),
                t.nullable(t.both(t.nullable(string), any)),
                "a nullable intersection doesn't exclude null",
            ),
            (
                t.both(captured, t.any_nullable()),
                t.both(t.nullable(string), t.any_nullable()),
                "Any? doesn't exclude null",
            ),
            (
                t.both(t.any_nullable(), captured),
                t.both(t.any_nullable(), t.nullable(string)),
                "Any? before the capture doesn't either",
            ),
        ],
    );
}
