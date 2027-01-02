// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a call fixes in each completion mode, and what it leaves open.

use super::{CLASSES, pair};
use crate::capture::{Call, Types, declared, kotlin, lower, upper};
use vlie_inference_constraints::bounds::BoundSource;
use vlie_inference_constraints::{CompletionMode, Constraint, KotlinCompletionMode, Rel};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_type_model::{InferVarId, Type, TypeKind};

const MODES: [KotlinCompletionMode; 4] = [
    KotlinCompletionMode::Full,
    KotlinCompletionMode::Partial,
    KotlinCompletionMode::UntilFirstLambda,
    KotlinCompletionMode::PclaPostponedCall,
];

fn complete<'db>(call: &mut Call<'db>, types: Types<'db>, mode: KotlinCompletionMode) {
    call.session
        .solve(types.db, &KotlinPolicy, CompletionMode::Kotlin(mode));
}

fn fixed<'db>(call: &Call<'db>, var: InferVarId) -> Option<Type<'db>> {
    let var = call.session.var(var).expect("a variable of the session");
    var.instantiation
}

/// An argument `Reads<Cat> & Dogs` for a `Reads<T>`, which is one in two
/// ways, and another argument of the type `said` for a `T`.
fn forked<'db>(call: &mut Call<'db>, types: Types<'db>, said: &str) -> InferVarId {
    let var = call.var();
    let parts = types.both(types.bare("Reads", types.class("Cat")), types.class("Dogs"));
    let t = call.ty(var);
    for (lhs, rhs) in [(parts, types.bare("Reads", t)), (types.class(said), t)] {
        let c = Constraint {
            lhs,
            rhs,
            rel: Rel::Subtype,
            source: BoundSource::Argument(0),
        };
        assert!(call.session.add_constraint(types.db, &KotlinPolicy, c));
    }
    var
}

/// The fork takes the branch that the other argument allows, except in a
/// partial completion, where the enclosing call may still say more.
#[test]
fn a_fork_is_decided_in_every_mode_but_the_partial_one() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    for mode in MODES {
        for said in ["Dog", "Cat"] {
            let mut call = Call::new(types);
            let var = forked(&mut call, types, said);
            complete(&mut call, types, mode);
            assert!(!call.session.inconsistent, "{mode:?}");
            let partial = mode == KotlinCompletionMode::Partial;
            assert_eq!(call.session.has_pending_work(), partial, "{mode:?}");
            if !partial {
                assert_eq!(fixed(&call, var), Some(types.class(said)), "{mode:?}");
            }
        }
    }
}

#[test]
fn a_fork_without_a_branch_that_holds_contradicts_in_every_mode() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    for mode in MODES {
        let mut call = Call::new(types);
        forked(&mut call, types, "Other");
        complete(&mut call, types, mode);
        assert!(call.session.inconsistent, "{mode:?}");
    }
}

/// The variables of a call of each kind, and what a mode fixes them to.
#[test]
fn each_mode_fixes_the_variables_it_knows_enough_of() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, cat, dog) = (
        types.class("Animal"),
        types.class("Cat"),
        types.class("Dog"),
    );
    let unknown = Type::new_error(types.db);
    for mode in MODES {
        let mut call = Call::new(types);
        let [unrelated, result, linked, bounded, open] = [(); 5].map(|()| call.var());
        let ret = types.bare("Box", call.ty(result));
        call.session.set_return_type(ret);
        call.bound(unrelated, [lower(dog)]);
        call.bound(result, [lower(cat)]);
        let link = upper(call.ty(result));
        call.bound(linked, [link, lower(cat)]);
        call.bound(bounded, [declared(animal)]);
        complete(&mut call, types, mode);
        assert!(!call.session.inconsistent, "{mode:?}");
        // What the result names, or is linked to, waits for the enclosing
        // call in a partial completion. Only a full one decides what no
        // argument speaks of.
        let for_result = (mode != KotlinCompletionMode::Partial).then_some(cat);
        let full = mode == KotlinCompletionMode::Full;
        let expected = [
            (unrelated, Some(dog)),
            (result, for_result),
            (linked, for_result),
            (bounded, full.then_some(animal)),
            (open, full.then_some(unknown)),
        ];
        for (var, expected) in expected {
            assert_eq!(fixed(&call, var), expected, "{mode:?}, {var:?}");
        }
    }
}

/// Before the first lambda is analyzed, what only lambdas return stays open,
/// unless its upper bound is a function type, which a lambda in turn needs.
/// What a lambda takes is fixed. No position in the result changes that.
#[test]
fn the_result_of_a_waiting_lambda_stays_open_until_the_lambda_is_analyzed() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let (animal, cat) = (types.class("Animal"), types.class("Cat"));
    let function = types.function(cat, animal);
    for in_consumers in [false, true] {
        let mut call = Call::new(types);
        let [input, plain, callback, open] = [(); 4].map(|()| call.var());
        if in_consumers {
            let of = |var| types.bare("Consumer", call.ty(var));
            let ret = pair(types, of(input), pair(types, of(plain), of(callback)));
            call.session.set_return_type(ret);
        }
        for output in [plain, callback] {
            call.session.mark_postponed_output(output);
        }
        call.bound(input, [lower(cat), upper(animal)]);
        call.bound(plain, [upper(animal)]);
        call.bound(callback, [upper(function)]);
        complete(&mut call, types, KotlinCompletionMode::UntilFirstLambda);
        assert!(!call.session.inconsistent);
        let expected = [
            (input, Some(cat)),
            (plain, None),
            (callback, Some(function)),
            (open, None),
        ];
        for (var, expected) in expected {
            assert_eq!(
                fixed(&call, var),
                expected,
                "{var:?}, in consumers: {in_consumers}"
            );
        }
    }
}

/// A variable that nothing constrains is unknown after a full completion,
/// and what was fixed to it is unknown in that part alone.
#[test]
fn an_unconstrained_variable_is_an_unknown_type() {
    let fixture = kotlin(CLASSES);
    let types = Types::of(&fixture);
    let mut call = Call::new(types);
    let [open, boxed] = [(); 2].map(|()| call.var());
    call.bound(boxed, [lower(types.bare("Box", call.ty(open)))]);
    complete(&mut call, types, KotlinCompletionMode::Full);
    assert!(!call.session.inconsistent);
    assert!(fixed(&call, open).is_some_and(|ty| matches!(ty.kind(types.db), TypeKind::Error)));
    let boxed = fixed(&call, boxed).expect("a solved variable");
    assert_eq!(
        call.session.substitute(types.db, boxed),
        types.bare("Box", Type::new_error(types.db))
    );
}
