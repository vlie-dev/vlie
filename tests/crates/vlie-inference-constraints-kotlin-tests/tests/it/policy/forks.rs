// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where the left side of a constraint is below its right side in several
//! ways: an intersection, and a type variable with several bounds.

use super::{CLASSES, SOURCE, bounds, constraint, reduced, same};
use crate::capture::{Call, Types, kotlin};
use vlie_inference_constraints::Rel;
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{Type, TypeKind};

const PARAMETERS: &str = "
    interface Reads<T>
    open class Sub<T> : Reads<T>
    class Dogs : Reads<Dog>
    class Cats : Reads<Cat>
    class Several<P, Q, R, M, X, Y, Z>
        where P : Reads<Dog>, P : Cats,
              Q : P, Q : Box<Dog>,
              R : Reads<Dog>, R : Box<Cat>,
              M : Missing, M : Reads<Dog>,
              X : Y, Y : Z, Z : X
";

fn source() -> String {
    format!("{CLASSES}\n{PARAMETERS}")
}

/// The left sides of the branches of the one fork point `lhs <: rhs` records,
/// and no bound beside it.
fn branches<'db>(
    call: &Call<'db>,
    types: Types<'db>,
    lhs: Type<'db>,
    rhs: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let out = reduced(call, types, lhs, Rel::Subtype, rhs)?;
    assert!(out.bounds.is_empty(), "{out:?}");
    let [fork] = &out.forks[..] else {
        panic!("one fork point: {out:?}");
    };
    assert_eq!((fork.origin.lhs, fork.origin.rhs), (lhs, rhs));
    for branch in &fork.branches {
        assert_eq!((branch.rhs, branch.rel), (rhs, Rel::Subtype));
        assert_eq!(branch.source, SOURCE);
    }
    Some(fork.branches.iter().map(|branch| branch.lhs).collect())
}

/// K2 tries the parts of an intersection from the last to the first, so what
/// a smart cast added comes before the declared type.
#[test]
fn an_intersection_forks_over_its_fitting_parts_from_last_to_first() {
    let fixture = kotlin(&source());
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let reads = types.bare("Reads", call.ty(var));
    let (dogs, cats) = (types.class("Dogs"), types.class("Cats"));
    let animals = types.bare("Sub", types.class("Animal"));
    let dog = types.class("Dog");

    assert_eq!(
        branches(&call, types, types.both(dogs, cats), reads),
        Some(vec![cats, dogs])
    );
    // A nested intersection counts as its parts.
    assert_eq!(
        branches(
            &call,
            types,
            types.both(types.both(dogs, dog), types.both(animals, cats)),
            reads
        ),
        Some(vec![cats, animals, dogs]),
        "`Dog` is no `Reads`"
    );
    // One fitting part is the only way, so it decides at once.
    for parts in [types.both(dogs, dog), types.both(dog, dogs)] {
        assert_eq!(
            bounds(&call, types, parts, Rel::Subtype, reads),
            Some(vec![(var, same(dog))]),
            "{parts:?}"
        );
    }
    let neither = types.both(dog, types.class("Cat"));
    assert_eq!(bounds(&call, types, neither, Rel::Subtype, reads), None);
}

/// `T & Any` is one type, not two that could each be below the other side.
#[test]
fn a_definitely_non_null_part_of_an_intersection_stays_whole() {
    let fixture = kotlin(&format!("{}\nclass Shelf<S : Reads<Dog>?>", source()));
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let reads = types.bare("Reads", call.ty(var));
    let element = types.definitely_non_null(types.parameter("Shelf", 0));
    let cats = types.class("Cats");
    assert_eq!(
        branches(&call, types, types.both(element, cats), reads),
        Some(vec![cats, element])
    );
}

#[test]
fn a_type_variable_forks_over_the_bounds_that_fit_in_their_order() {
    let fixture = kotlin(&source());
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let t = call.ty(var);
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let reads = types.bare("Reads", t);
    let [p, q, r, m] = [0, 1, 2, 3].map(|index| types.parameter("Several", index));

    let of_dogs = types.bare("Reads", dog);
    let cats = types.class("Cats");
    assert_eq!(
        branches(&call, types, p, reads),
        Some(vec![of_dogs, cats]),
        "P"
    );
    // `Q : P` has the bounds of `P` after its own, and only those fit.
    assert_eq!(
        branches(&call, types, q, reads),
        Some(vec![of_dogs, cats]),
        "Q"
    );
    let one = [
        (q, types.bare("Box", t), dog, "Q : Box<Dog>"),
        (r, types.bare("Box", t), cat, "R : Box<Cat>"),
        (r, reads, dog, "R : Reads<Dog>"),
    ];
    for (lhs, rhs, argument, name) in one {
        assert_eq!(
            bounds(&call, types, lhs, Rel::Subtype, rhs),
            Some(vec![(var, same(argument))]),
            "{name}"
        );
    }
    for rhs in [types.bare("Producer", t), types.array(t)] {
        assert_eq!(
            bounds(&call, types, r, Rel::Subtype, rhs),
            None,
            "no bound of R is below {rhs:?}"
        );
    }
    // A bound that can't be read might be the one that fits.
    for rhs in [reads, types.bare("Producer", t)] {
        assert_eq!(
            bounds(&call, types, m, Rel::Subtype, rhs),
            Some(vec![]),
            "M <: {rhs:?}"
        );
    }
    // A type variable is equal to no class, whatever its bounds.
    assert_eq!(bounds(&call, types, p, Rel::Equal, reads), None);
}

/// A nullable bound fits a nullable type only.
#[test]
fn a_nullable_bound_of_a_type_variable_is_below_a_nullable_type_only() {
    let fixture = kotlin(&format!(
        "{}\nclass Shelf<S> where S : Reads<Dog>?, S : Box<Cat>?",
        source()
    ));
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let reads = types.bare("Reads", call.ty(var));
    let s = types.parameter("Shelf", 0);
    assert_eq!(bounds(&call, types, s, Rel::Subtype, reads), None);
    assert_eq!(
        bounds(&call, types, s, Rel::Subtype, types.nullable(reads)),
        Some(vec![(var, same(types.class("Dog")))])
    );
}

/// Kotlin reports type parameters that bound each other in a circle, and
/// inference still has to end for them.
#[test]
fn type_variables_that_bound_each_other_in_a_circle_are_below_no_class() {
    let fixture = kotlin(&source());
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    for (index, name) in [(4, "X"), (5, "Y"), (6, "Z")] {
        assert_eq!(
            bounds(
                &call,
                types,
                types.parameter("Several", index),
                Rel::Subtype,
                types.bare("Box", call.ty(var))
            ),
            None,
            "{name}"
        );
    }
}

/// The two ways to one bound through two siblings are one way.
#[test]
fn a_bound_reached_through_two_siblings_is_one_way_to_fit() {
    let fixture = kotlin(&format!(
        "{}\nclass Shelf<S, L, R> where S : L, S : R, L : Reads<Dog>, R : Reads<Dog>",
        source()
    ));
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let reads = types.bare("Reads", call.ty(var));
    assert_eq!(
        bounds(
            &call,
            types,
            types.parameter("Shelf", 0),
            Rel::Subtype,
            reads
        ),
        Some(vec![(var, same(types.class("Dog")))])
    );
}

/// The type parameter a declaration doesn't have bounds nothing, as the one
/// that stands for a capture inside its own bound.
#[test]
fn a_type_variable_without_a_declaration_says_nothing() {
    let fixture = kotlin(&source());
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let var = call.var();
    let owner = types.id("Several");
    let undeclared = types.non_null(TypeKind::TypeParam { owner, index: 99 });
    assert_eq!(
        bounds(
            &call,
            types,
            undeclared,
            Rel::Subtype,
            types.bare("Box", call.ty(var))
        ),
        Some(vec![])
    );
}

/// The fork point waits until the other arguments say which branch holds.
#[test]
fn a_fork_point_takes_the_branch_that_another_argument_allows() {
    let fixture = kotlin(&source());
    let types = Types::of(&fixture);
    for (argument, expected) in [("Dog", "Dog"), ("Cat", "Cat")] {
        let mut call = Call::new(types);
        let var = call.var();
        let c = constraint(
            types.parameter("Several", 0),
            Rel::Subtype,
            types.bare("Reads", call.ty(var)),
        );
        assert!(call.session.add_constraint(types.db, &KotlinPolicy, c));
        call.bound(var, [super::above(types.class(argument))]);
        assert!(call.session.has_pending_work(), "{argument}");
        assert_eq!(call.solve(var), Some(types.class(expected)), "{argument}");
        assert!(!call.session.inconsistent && !call.session.has_pending_work());
    }
}
