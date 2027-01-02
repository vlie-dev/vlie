// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declared bounds that say enough to infer a type parameter by: those of
//! a class that bounds its own type parameter by itself.

use vlie_inference_constraints_kotlin::is_self_typed_bound;
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::capture::{Types, kotlin};

const CLASSES: &str = "
    interface Plain
    interface Box<T>
    interface Self<S : Self<S>>
    interface Nullable<S : Nullable<S>?>
    interface Second<A, S : Second<A, S>>
    interface Nested<S : Nested<Box<S>>>
    interface Leaf : Self<Leaf>
    interface Ordered<S : Comparable<S>>
    interface Other<S : Self<S>>
    interface Apart<S> where S : Apart<*>, S : Comparable<S>
    interface Both<S> where S : Comparable<S>, S : Both<S>
    interface Swapped<A : Swapped<B, A>, B>
    interface Sibling<A, B : Sibling<A, A>>
";

/// kotlinc infers `T` from `fun <T : Bound> f(): Box<T>` alone for these
/// bounds and reports that it can't for the others.
#[test]
fn a_class_promises_a_type_when_it_bounds_its_own_parameter_by_itself() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let of = |name: &str, count: usize| {
        let args = vec![TypeArg::Star; count];
        types.non_null(TypeKind::Applied {
            base: types.id(name),
            args: args.into_boxed_slice(),
            outer: None,
        })
    };
    let cases = [
        ("Self", 1, true),
        ("Nullable", 1, true),
        ("Second", 2, true),
        ("Nested", 1, true),
        ("Both", 1, true),
        ("Swapped", 2, true),
        ("Plain", 0, false),
        ("Box", 1, false),
        ("Leaf", 0, false),
        ("Ordered", 1, false),
        ("Other", 1, false),
        ("Apart", 1, false),
        ("Sibling", 2, false),
    ];
    for (name, count, expected) in cases {
        let found = is_self_typed_bound(types.db, types.view, of(name, count));
        assert_eq!(found, expected, "{name}");
    }
}

/// A captured type and an intersection promise what a supertype of theirs
/// does. A type argument promises nothing for the type that has it.
#[test]
fn a_type_is_self_typed_through_its_supertypes_alone() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (own, plain) = (types.star("Self"), types.class("Plain"));
    let boxed = types.bare("Box", own);
    let captured = |upper, lower| types.capture(types.id("Box"), 0, upper, lower);
    let cases: [(Type<'_>, bool, &str); 12] = [
        (types.nullable(own), true, "Self<*>?"),
        (types.bare("Self", plain), true, "Self<Plain>"),
        (types.platform(own), true, "Self<*>!"),
        (
            types.flexible(own, types.nullable(own)),
            true,
            "(Self<*>..Self<*>?)",
        ),
        (captured(own, None), true, "a capture of `out Self<*>`"),
        (
            captured(types.any_nullable(), Some(own)),
            false,
            "a capture of `in Self<*>`",
        ),
        (
            captured(boxed, None),
            false,
            "a capture of `out Box<Self<*>>`",
        ),
        (types.both(plain, own), true, "Plain & Self<*>"),
        (types.both(plain, boxed), false, "Plain & Box<Self<*>>"),
        (boxed, false, "Box<Self<*>>"),
        (types.array(own), false, "Self<*>[]"),
        (types.function(own, own), false, "(Self<*>) -> Self<*>"),
    ];
    for (ty, expected, case) in cases {
        let found = is_self_typed_bound(types.db, types.view, ty);
        assert_eq!(found, expected, "{case}");
    }
}

/// An enclosing declaration's `U : Comparable<U>` is a type of its own, so
/// `T : U` has one to take. A `U` that no bound names is not enough.
#[test]
fn a_type_parameter_is_enough_when_a_bound_of_its_own_names_it() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let cases = [
        ("Self", 0, true),
        ("Ordered", 0, true),
        ("Apart", 0, true),
        ("Second", 1, true),
        ("Second", 0, false),
        ("Box", 0, false),
        ("Swapped", 1, false),
        ("Sibling", 1, false),
    ];
    for (owner, index, expected) in cases {
        let parameter = types.non_null(TypeKind::TypeParam {
            owner: types.id(owner),
            index,
        });
        let found = is_self_typed_bound(types.db, types.view, parameter);
        assert_eq!(found, expected, "parameter {index} of {owner}");
    }
    let missing = types.non_null(TypeKind::TypeParam {
        owner: types.missing(),
        index: 0,
    });
    assert!(!is_self_typed_bound(types.db, types.view, missing));
}

#[test]
fn self_type_classification_walks_deep_and_shared_supertypes() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    for (leaf, expected) in [(types.star("Self"), true), (types.class("Plain"), false)] {
        let owner = types.id("Box");
        let deep = (0..20_000).fold(leaf, |upper, _| types.capture(owner, 0, upper, None));
        let shared = (0..32).fold(deep, |part, _| types.both(part, part));
        assert_eq!(is_self_typed_bound(types.db, types.view, shared), expected);
    }
}
