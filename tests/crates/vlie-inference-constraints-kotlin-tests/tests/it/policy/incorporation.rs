// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What Kotlin's bounds imply together, whatever order they come in.

use super::{CLASSES, above, below, same};
use crate::capture::{Call, Types, declared, equal, kotlin, lower, upper};
use rustc_hash::FxHashSet;
use vlie_inference_constraints::InferencePolicy;
use vlie_inference_constraints::bounds::{Bound, BoundKind, BoundSource};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{InferVarId, Type};

type Closure<'db> = Vec<FxHashSet<(BoundKind, Type<'db>)>>;

/// Every bound of each variable, in the order of the variables.
fn closure<'db>(call: &Call<'db>) -> Closure<'db> {
    let all = |var: &vlie_inference_constraints::InferVar<'db>| {
        var.bounds
            .all()
            .map(|bound| (bound.kind, bound.ty))
            .collect()
    };
    call.session.vars().iter().map(all).collect()
}

fn has_upper<'db>(call: &Call<'db>, var: InferVarId, ty: Type<'db>, source: BoundSource) -> bool {
    let var = call.session.var(var).expect("a variable of the session");
    var.bounds.upper.contains(&Bound::upper(ty, source))
}

/// `A <: B <: G = Dog` and `Box<G> <: D` give every variable the type `Dog`
/// has to do with, in whatever order they are told.
#[test]
fn the_closure_of_the_bounds_is_the_same_in_every_order() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let close = |order: [usize; 5]| {
        let mut call = Call::new(types);
        let vars @ [a, b, g, d] = [(); 4].map(|()| call.var());
        let [_, tb, tg, _] = vars.map(|var| call.ty(var));
        let initial = [
            (a, below(tb)),
            (b, below(tg)),
            (g, same(dog)),
            (d, above(types.bare("Box", tg))),
            (a, above(dog)),
        ];
        for index in order {
            let (var, bound) = initial[index];
            call.session.push_bound(var, bound);
        }
        call.session.incorporate(types.db, &KotlinPolicy);
        assert!(
            !call.session.inconsistent && !call.session.unsettled,
            "{order:?}"
        );
        closure(&call)
    };
    let forward = close([0, 1, 2, 3, 4]);
    for order in [[4, 3, 2, 1, 0], [2, 4, 0, 3, 1], [3, 0, 4, 2, 1]] {
        assert_eq!(close(order), forward, "{order:?}");
    }
    let mut call = Call::new(types);
    let first = call.var();
    let ta = call.ty(first);
    assert!(forward[0].contains(&(BoundKind::Upper, dog)), "A <: Dog");
    assert!(forward[1].contains(&(BoundKind::Lower, ta)), "A <: B");
    assert!(
        forward[3].contains(&(BoundKind::Lower, types.bare("Box", dog))),
        "Box<Dog> <: D"
    );
}

#[test]
fn a_contradiction_through_two_variables_is_found_in_both_orders() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    for reverse in [false, true] {
        let mut call = Call::new(types);
        let (a, b) = (call.var(), call.var());
        let mut bounds = [
            (a, lower(types.class("Dog"))),
            (a, declared(call.ty(b))),
            (b, upper(types.class("Cat"))),
        ];
        if reverse {
            bounds.reverse();
        }
        for (var, bound) in bounds {
            call.session.push_bound(var, bound);
        }
        call.session.incorporate(types.db, &KotlinPolicy);
        assert!(call.session.inconsistent, "reverse: {reverse}");
    }
}

/// What declared bounds say together is still declared, before and after the
/// variable between them is fixed.
#[test]
fn two_declared_bounds_imply_a_declared_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let mut call = Call::new(types);
    let (a, b) = (call.var(), call.var());
    call.session.push_bound(a, declared(dog));
    call.bound(b, [declared(call.ty(a))]);
    assert!(has_upper(&call, b, dog, BoundSource::DeclaredBound));
    call.session.fix(types.db, &KotlinPolicy, a, dog);
    let b = call.session.var(b).expect("a variable of the session");
    assert_eq!(b.bounds.upper, [declared(dog)]);
}

/// A declared bound that meets what the call says is information of the
/// call, and a violation of it is still the declaration's.
#[test]
fn a_declared_bound_that_meets_an_argument_is_marked_as_both() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let mut call = Call::new(types);
    let (a, b, c) = (call.var(), call.var(), call.var());
    call.session
        .push_bound(b, declared(types.bare("Box", call.ty(a))));
    call.session.push_bound(b, lower(types.bare("Box", dog)));
    call.bound(c, [upper(types.class("Cat"))]);
    let of_a = call.session.var(a).expect("a variable of the session");
    let source = BoundSource::IncorporatedFromDeclaredBound;
    assert!(of_a.bounds.equal.contains(&Bound::equal(dog, source)));
    // So `C`, which an argument bounds itself, comes first.
    let (next, _) = KotlinPolicy
        .next_to_fix(types.db, &call.session)
        .expect("open variables");
    assert_eq!(next, c);
}

/// `B : A?` relates two variables, so a conflict through it is the call's.
#[test]
fn a_declared_bound_between_two_variables_gives_bounds_of_the_call() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let mut call = Call::new(types);
    let (a, b) = (call.var(), call.var());
    call.session.push_bound(a, equal(dog));
    call.session
        .push_bound(b, declared(types.nullable(call.ty(a))));
    call.bound(b, [lower(cat)]);
    assert!(call.session.inconsistent);
    assert_eq!(
        call.session.failure.map(|failure| failure.source),
        Some(BoundSource::Incorporated)
    );

    let mut call = Call::new(types);
    let (t, u, v) = (call.var(), call.var(), call.var());
    let of_t = types.bare("Box", call.ty(t));
    call.session.push_bound(t, lower(dog));
    call.session.push_bound(u, declared(call.ty(t)));
    call.bound(v, [declared(of_t)]);
    call.session.fix(types.db, &KotlinPolicy, t, dog);
    assert!(has_upper(&call, u, dog, BoundSource::Incorporated), "U : T");
    assert!(
        has_upper(
            &call,
            v,
            types.bare("Box", dog),
            BoundSource::IncorporatedFromDeclaredBound
        ),
        "V : Box<T>"
    );
}

/// `U <: Dog` from its own declared bound and `U <: Dog` through `T` are two
/// facts: only the second one is information of the call, which puts `U`
/// before a variable that has the first kind alone.
#[test]
fn a_bound_of_the_call_stays_beside_the_same_declared_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (dog, cat) = (types.class("Dog"), types.class("Cat"));
    let mut call = Call::new(types);
    let (t, w, u) = (call.var(), call.var(), call.var());
    let from_declared = |ty| Bound::upper(ty, BoundSource::IncorporatedFromDeclaredBound);
    call.session.push_bound(t, lower(dog));
    call.session.push_bound(u, declared(call.ty(t)));
    call.session.push_bound(u, from_declared(dog));
    call.bound(w, [from_declared(cat)]);
    call.session.fix(types.db, &KotlinPolicy, t, dog);
    for source in [
        BoundSource::IncorporatedFromDeclaredBound,
        BoundSource::Incorporated,
    ] {
        assert!(has_upper(&call, u, dog, source), "{source:?}");
    }
    let (next, _) = KotlinPolicy
        .next_to_fix(types.db, &call.session)
        .expect("open variables");
    assert_eq!(next, u, "ahead of W, which is declared before it");
    call.session
        .push_bound(u, Bound::upper(dog, BoundSource::Incorporated));
    assert_eq!(
        call.session.pending_bounds().count(),
        0,
        "the bound is known already"
    );
}
