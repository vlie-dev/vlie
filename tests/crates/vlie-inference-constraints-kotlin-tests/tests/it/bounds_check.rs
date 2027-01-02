// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which type parameters a completed call violates the declared bounds of.

use crate::capture::{Call, Types, declared, equal, kotlin, lower, upper};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{CompletionMode, KotlinCompletionMode};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};

const CLASSES: &str = "
    interface Self<out S>
    class A : Self<A>
    class B : Self<B>
    interface I1
    interface I2
    class Rock
    class Box<T>
";

/// Completes a call whose variables have these bounds, variable by variable,
/// and gives the variables that violate a declared bound of theirs.
fn violating<'db, const N: usize>(
    types: Types<'db>,
    bounds: impl Fn(&Call<'db>, [InferVarId; N]) -> Vec<(usize, Bound<'db>)>,
) -> (Call<'db>, Vec<usize>) {
    let mut call = Call::new(types);
    let vars = [(); N].map(|()| call.var());
    for (index, bound) in bounds(&call, vars) {
        call.session.push_bound(vars[index], bound);
    }
    let mode = CompletionMode::Kotlin(KotlinCompletionMode::Full);
    call.session.solve(types.db, &KotlinPolicy, mode);
    let found = call.session.declared_bound_violations.iter();
    let index = |id| vars.iter().position(|var| *var == id);
    let found = found
        .map(|id| index(*id).expect("a variable of the call"))
        .collect();
    (call, found)
}

/// `A` and `B` are each a `Self` of themselves, but `T` is their common
/// supertype, which isn't.
#[test]
fn an_instantiation_outside_its_recursive_bound_is_a_violation() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (a, b) = (types.class("A"), types.class("B"));
    let (call, found) = violating(types, |call, [t]| {
        let of_itself = types.bare("Self", call.ty(t));
        vec![(0, declared(of_itself)), (0, lower(a)), (0, lower(b))]
    });
    assert!(call.session.inconsistent);
    assert_eq!(found, [0]);
    // The failure is the check of the solved type against its bound.
    let t = call.session.vars()[0]
        .instantiation
        .expect("a solved variable");
    let failure = call.session.failure.expect("the failed check");
    assert_eq!(failure.lhs, t);
    assert_eq!(failure.rhs, types.bare("Self", t));
    assert_eq!(failure.source, BoundSource::DeclaredBound);

    let (call, found) = violating(types, |call, [t]| {
        vec![(0, declared(types.bare("Self", call.ty(t)))), (0, lower(a))]
    });
    assert!(!call.session.inconsistent);
    assert_eq!(found, [0; 0]);
}

#[test]
fn a_parameter_that_violates_two_bounds_is_one_violation() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (i1, i2) = (types.class("I1"), types.class("I2"));
    let rock = types.class("Rock");
    let (call, found) = violating(types, |_, [_]| {
        vec![(0, declared(i1)), (0, declared(i2)), (0, lower(rock))]
    });
    assert!(call.session.inconsistent);
    assert_eq!(found, [0]);
}

/// Every parameter that violates a bound is found: those the solved types
/// show, and those that the first contradiction left behind it in the queue.
#[test]
fn every_violating_parameter_is_found() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (a, b) = (types.class("A"), types.class("B"));
    let (i1, i2) = (types.class("I1"), types.class("I2"));
    let rock = types.class("Rock");
    let (call, found) = violating(types, |call, vars: [_; 2]| {
        let of_itself = |index: usize| types.bare("Self", call.ty(vars[index]));
        let bounds = |index| {
            [
                (index, declared(of_itself(index))),
                (index, lower(a)),
                (index, lower(b)),
            ]
        };
        [bounds(0), bounds(1)].concat()
    });
    assert!(call.session.inconsistent);
    assert_eq!(found, [0, 1]);
    let first = call.session.vars()[0]
        .instantiation
        .expect("a solved variable");
    assert_eq!(call.session.failure.expect("the failed check").lhs, first);

    for said in [lower(rock), equal(rock)] {
        let (call, mut found) = violating(types, |_, [_, _, _]| {
            vec![
                (0, declared(i1)),
                (1, declared(i2)),
                (2, declared(i1)),
                (0, said),
                (1, said),
            ]
        });
        found.sort_unstable();
        assert!(call.session.inconsistent);
        assert_eq!(found, [0, 1], "{said:?}");
    }
}

/// A contradiction between two arguments stops the call before its declared
/// bounds are looked at, so none of them is blamed.
#[test]
fn a_contradiction_of_the_arguments_alone_is_no_bound_violation() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (i1, i2) = (types.class("I1"), types.class("I2"));
    let rock = types.class("Rock");
    let (call, found) = violating(types, |_, [_, _]| {
        // The bounds are taken from the last to the first.
        vec![
            (1, declared(i2)),
            (1, lower(rock)),
            (0, lower(rock)),
            (0, upper(i1)),
        ]
    });
    assert!(call.session.inconsistent);
    assert_eq!(
        call.session
            .failure
            .map(|failure| failure.source.is_from_declared_bound()),
        Some(false)
    );
    assert_eq!(found, [0; 0]);
}

/// What another declared bound implies, and what an upper bound of the call
/// says, is no type that the call gives the parameter.
#[test]
fn only_a_type_the_call_gives_a_parameter_violates_its_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (i1, i2) = (types.class("I1"), types.class("I2"));
    let rock = types.class("Rock");
    let implied = |ty| Bound::equal(ty, BoundSource::IncorporatedFromDeclaredBound);
    for second in [vec![upper(i2)], vec![implied(rock)], vec![]] {
        let (call, found) = violating(types, |_, [_, _]| {
            let mut bounds = vec![(1, declared(i1))];
            bounds.extend(second.iter().map(|bound| (1, *bound)));
            bounds.extend([(0, declared(i2)), (0, lower(rock))]);
            bounds
        });
        assert!(call.session.inconsistent);
        assert_eq!(found, [0], "{second:?}");
    }
}

/// `T : Any` doesn't take a captured `I1? & I2?`, which holds null, and takes
/// `I1? & I2`, which doesn't.
#[test]
fn a_captured_intersection_violates_a_non_null_bound_when_all_its_parts_hold_null() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (i1, i2) = (types.class("I1"), types.class("I2"));
    let (i1_null, i2_null) = (types.nullable(i1), types.nullable(i2));
    let any = types.builtin("Any");
    let parts =
        |parts, nullability| Type::new(types.db, TypeKind::Intersection(parts), nullability);
    let nullable = parts(Box::new([i1_null, i2_null]), Nullability::Nullable);
    let non_null = parts(Box::new([i1_null, i2]), Nullability::NotNull);
    for (bound, expected) in [(nullable, vec![0]), (non_null, vec![])] {
        let capture = types.capture(types.id("Box"), 0, bound, None);
        let (call, found) = violating(types, |_, [_]| {
            vec![(0, declared(any)), (0, lower(capture))]
        });
        assert_eq!(call.session.inconsistent, !expected.is_empty(), "{bound:?}");
        assert_eq!(found, expected, "{bound:?}");
    }
}

/// Nothing is known to violate a bound with an unknown part, nor a type with
/// one to violate any bound that depends on that part.
#[test]
fn a_bound_or_a_type_with_an_unknown_part_is_no_violation() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let rock = types.class("Rock");
    let i1 = types.class("I1");
    let unknown = Type::new_error(types.db);
    let of_unknown = types.bare("Box", unknown);
    let of_rock = types.bare("Box", rock);
    for (bound, said) in [
        (unknown, rock),
        (of_unknown, of_rock),
        (of_rock, of_unknown),
    ] {
        let (call, found) = violating(types, |_, [_]| vec![(0, declared(bound)), (0, lower(said))]);
        assert!(!call.session.inconsistent, "{bound:?}");
        assert_eq!(found, [0; 0], "{bound:?}");
    }
    let (_, found) = violating(types, |_, [_]| {
        vec![(0, declared(i1)), (0, lower(of_unknown))]
    });
    assert_eq!(found, [0], "a `Box` of anything is no `I1`");
}

/// A variable that is fixed when the contradiction is found is checked by
/// what it was fixed to, against bounds that name other variables too.
#[test]
fn a_fixed_variable_is_checked_after_an_early_stop() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (a, b) = (types.class("A"), types.class("B"));
    let (i1, rock) = (types.class("I1"), types.class("Rock"));
    let mut call = Call::new(types);
    let [t, u, other] = [(); 3].map(|()| call.var());
    let bound = declared(types.bare("Self", call.ty(t)));
    call.bound(t, [bound, lower(a), lower(b)]);
    let bound = declared(types.bare("Self", call.ty(u)));
    call.bound(u, [bound, lower(a)]);
    assert!(!call.session.inconsistent);
    let common = types.builtin("Any");
    call.session.fix(types.db, &KotlinPolicy, u, a);
    call.session.fix(types.db, &KotlinPolicy, t, common);
    call.bound(other, [declared(i1), lower(rock)]);
    assert!(call.session.inconsistent);
    let mode = CompletionMode::Kotlin(KotlinCompletionMode::Full);
    call.session.solve(types.db, &KotlinPolicy, mode);
    let mut found = call.session.declared_bound_violations.clone();
    found.sort_unstable_by_key(|id| call.session.vars().iter().position(|var| var.id == *id));
    assert_eq!(found, [t, other]);
}
