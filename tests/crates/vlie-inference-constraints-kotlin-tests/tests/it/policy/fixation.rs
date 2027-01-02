// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a variable's instantiation says of the variables its bounds name.

use super::{CLASSES, above, same};
use crate::capture::{Call, Types, declared, kotlin, lower};
use vlie_inference_constraints::InferencePolicy;
use vlie_inference_constraints::bounds::{Bound, BoundKind, BoundSource};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{InferVarId, Type};

/// What `KotlinPolicy` takes of the instantiation `ty` of `var` into its
/// bounds: the equality bounds of `var` after it.
fn incorporated<'db>(
    call: &mut Call<'db>,
    types: Types<'db>,
    var: InferVarId,
    ty: Type<'db>,
) -> Vec<Type<'db>> {
    KotlinPolicy.incorporate_fixation(types.db, &mut call.session, var, same(ty));
    let var = call.session.var(var).expect("a variable of the session");
    var.bounds.equal.iter().map(|bound| bound.ty).collect()
}

/// A proper lower bound can fix the outer call first and the fixation must
/// then constrain the variable in the nested call's compound result.
#[test]
fn an_instantiation_solves_the_variable_inside_another_bound() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let box_dog = types.bare("Box", dog);
    let mut call = Call::new(types);
    let (outer, nested) = (call.var(), call.var());
    let of_nested = types.bare("Box", call.ty(nested));
    call.session
        .push_bound(outer, Bound::lower(box_dog, BoundSource::Argument(0)));
    call.session
        .push_bound(outer, Bound::lower(of_nested, BoundSource::Argument(1)));
    assert_eq!(call.solve(outer), Some(box_dog));
    assert_eq!(call.solve(nested), Some(dog));
    assert!(!call.session.inconsistent);
}

#[test]
fn an_instantiation_is_taken_into_the_bounds_when_another_variable_waits_for_it() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let box_dog = types.bare("Box", dog);
    let mut call = Call::new(types);
    let (t, s) = (call.var(), call.var());
    call.bound(t, [lower(types.bare("Box", call.ty(s)))]);
    assert_eq!(incorporated(&mut call, types, t, box_dog), [box_dog]);
    let s = call.session.var(s).expect("a variable of the session");
    let found: Vec<_> = s.bounds.all().map(|bound| (bound.kind, bound.ty)).collect();
    assert_eq!(found, [(BoundKind::Equal, dog)], "Box<S> <: Box<Dog>");
}

/// Ground bounds took part in choosing the instantiation already.
#[test]
fn an_instantiation_no_other_variable_waits_for_stays_out_of_the_bounds() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let dog = types.class("Dog");
    let box_dog = types.bare("Box", dog);

    let mut ground = Call::new(types);
    let t = ground.var();
    ground.bound(t, [lower(box_dog)]);
    assert_eq!(incorporated(&mut ground, types, t, box_dog), []);

    // `T : Box<T>` names no variable but `T`.
    let mut recursive = Call::new(types);
    let t = recursive.var();
    recursive.bound(t, [declared(types.bare("Box", recursive.ty(t)))]);
    assert_eq!(incorporated(&mut recursive, types, t, box_dog), []);

    // `S` was fixed before, so nothing waits.
    let mut fixed = Call::new(types);
    let (t, s) = (fixed.var(), fixed.var());
    fixed.session.fix(types.db, &KotlinPolicy, s, dog);
    fixed.bound(t, [lower(types.bare("Box", fixed.ty(s)))]);
    assert_eq!(incorporated(&mut fixed, types, t, box_dog), []);
}

/// An unknown type, a type that isn't solved itself, and a failed system have
/// nothing to say.
#[test]
fn an_instantiation_that_says_nothing_certain_stays_out_of_the_bounds() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let box_dog = types.bare("Box", types.class("Dog"));
    let waiting = || {
        let mut call = Call::new(types);
        let (t, s) = (call.var(), call.var());
        call.bound(t, [above(types.bare("Box", call.ty(s)))]);
        (call, t, s)
    };
    let (mut call, t, _) = waiting();
    let unknown = types.bare("Box", Type::new_error(types.db));
    assert_eq!(incorporated(&mut call, types, t, unknown), []);

    let (mut call, t, s) = waiting();
    let open = types.bare("Producer", call.ty(s));
    assert_eq!(incorporated(&mut call, types, t, open), []);

    let (mut call, t, _) = waiting();
    call.session.inconsistent = true;
    assert_eq!(incorporated(&mut call, types, t, box_dog), []);

    let (mut call, _, _) = waiting();
    let foreign = InferVarId::new(900);
    KotlinPolicy.incorporate_fixation(types.db, &mut call.session, foreign, same(box_dog));
    assert!(
        !call.session.has_pending_work(),
        "not a variable of the call"
    );
}
