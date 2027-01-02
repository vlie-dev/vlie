// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The fork points of Kotlin's constraints through a whole solve: which branch
//! a call commits, what it fails for when none holds, and how far the search
//! goes.

use std::cell::Cell;

use crate::capture::{Call, Types, declared, kotlin, lower};
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{
    CompletionMode, Constraint, InferVar, InferencePolicy, InferenceSession, KotlinCompletionMode,
    Reduced, Rel, Resolution, StepSet,
};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_salsa::{Db, FileId, TestDb};
use vlie_type_model::{InferVarId, Type, TypeKind};

const SOURCE: &str = "
    fun <S> multi() where S : A<Beta>, S : B {}
    fun <S, T, U> cyclic() where S : T, S : U, U : S {}
    fun <S, T> chain() where S : T, T : A<Beta>, T : B {}
    fun <T> host() {}
    class Alpha
    open class Beta
    class SubBeta : Beta()
    class Other
    interface A<E>
    interface B : A<Alpha>
    open class Animal
    class Rock
    class Plant
    interface OfRock : A<Rock>
    interface OfPlant : A<Plant>
    class List<T>
";

const FULL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Full);
const PARTIAL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);

/// The most branches one connected component of fork points tries.
const ATTEMPTS: usize = 256;

/// The declared type parameter `index` of the `slot`th declaration of the
/// fixture, the function `name`.
fn parameter<'db>(fixture: &'db (TestDb, FileId), slot: u32, name: &str, index: u16) -> Type<'db> {
    let types = Types::of(fixture);
    let owner = vlie_declaration_index::source_method_type_param_owner(
        types.db,
        fixture.1,
        &vlie_declaration_types::ItemLoc::top_level(slot),
        0,
        name,
    );
    types.non_null(TypeKind::TypeParam { owner, index })
}

fn add<'db>(
    call: &mut Call<'db>,
    types: Types<'db>,
    lhs: Type<'db>,
    rel: Rel,
    rhs: Type<'db>,
    argument: u16,
) -> bool {
    let c = Constraint {
        lhs,
        rhs,
        rel,
        source: BoundSource::Argument(argument),
    };
    call.session.add_constraint(types.db, &KotlinPolicy, c)
}

/// Passes `argument` for a parameter of type `A<var>`, which has to fork.
fn forks<'db>(
    call: &mut Call<'db>,
    types: Types<'db>,
    argument: Type<'db>,
    var: InferVarId,
    index: u16,
) {
    let parameter = types.bare("A", call.ty(var));
    let pending: Vec<_> = call.session.pending_bounds().collect();
    assert!(add(call, types, argument, Rel::Subtype, parameter, index));
    assert!(call.session.has_pending_work());
    // What is pending is the fork, since no branch gives a bound yet.
    assert!(call.session.pending_bounds().eq(pending));
}

/// `A<first> & A<second>`, of which the solver tries `A<second>` first.
fn either<'db>(types: Types<'db>, first: Type<'db>, second: Type<'db>) -> Type<'db> {
    types.both(types.bare("A", first), types.bare("A", second))
}

/// The Kotlin policy, which counts the constraints it reduces between types
/// that come from the call: each branch tried is one.
#[derive(Default)]
struct Counting(Cell<usize>);

impl<'db> InferencePolicy<'db> for Counting {
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        KotlinPolicy.initial_bounds(db, var, declared)
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        // What incorporation derives is never a plain `Subtype`.
        self.0
            .set(self.0.get() + usize::from(c.rel == Rel::Subtype));
        KotlinPolicy.reduce(db, sess, c, out)
    }

    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        KotlinPolicy.next_to_fix(db, sess)
    }

    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        KotlinPolicy.resolve(db, sess, var, steps)
    }

    fn approximate(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        KotlinPolicy.approximate(db, sess, var, t)
    }

    fn check_solved_bounds(&self, db: &'db dyn Db, sess: &mut InferenceSession<'db>) {
        KotlinPolicy.check_solved_bounds(db, sess);
    }

    fn incorporate_fixation(
        &self,
        db: &'db dyn Db,
        sess: &mut InferenceSession<'db>,
        id: InferVarId,
        bound: Bound<'db>,
    ) {
        KotlinPolicy.incorporate_fixation(db, sess, id, bound);
    }
}

/// Solves `call` and gives how many branches that tried.
fn tried<'db>(call: &mut Call<'db>, types: Types<'db>, mode: CompletionMode) -> usize {
    let policy = Counting::default();
    call.session.solve(types.db, &policy, mode);
    policy.0.get()
}

fn fixed<'db>(call: &Call<'db>, var: InferVarId) -> Option<Type<'db>> {
    let var = call.session.var(var).expect("a variable of the call");
    var.instantiation
}

/// A smart cast to `B` of a value declared `A<T>`: the rigid `T` of the
/// enclosing function fits nothing but itself.
#[test]
fn an_intersection_takes_the_part_the_other_argument_goes_with() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let rigid = parameter(&fixture, 3, "host", 0);
    let (of_rigid, b) = (types.bare("A", rigid), types.class("B"));
    let [alpha, other] = ["Alpha", "Other"].map(|name| types.class(name));
    for (case, parts, argument, expected) in [
        ("the first tried holds", (of_rigid, b), alpha, Some(alpha)),
        ("the second tried holds", (b, of_rigid), alpha, Some(alpha)),
        ("`T` from the first", (b, of_rigid), rigid, Some(rigid)),
        ("`T` from the second", (of_rigid, b), rigid, Some(rigid)),
        ("neither holds", (of_rigid, b), other, None),
    ] {
        let mut call = Call::new(types);
        let f = call.var();
        forks(&mut call, types, types.both(parts.0, parts.1), f, 0);
        let tf = call.ty(f);
        assert!(add(&mut call, types, argument, Rel::Subtype, tf, 1));
        let solved = call.solve(f);
        assert_eq!(call.session.inconsistent, expected.is_none(), "{case}");
        if let Some(expected) = expected {
            assert_eq!(solved, Some(expected), "{case}");
            assert!(call.session.failure.is_none(), "{case}");
        } else {
            // The argument is what no part goes with, not a declared bound.
            let failure = call.session.failure.expect("a failure");
            assert_eq!(failure.source, BoundSource::Incorporated, "{case}");
            assert_eq!((failure.lhs, failure.rhs), (other, alpha), "{case}");
        }
    }
}

#[test]
fn an_intersection_takes_its_last_part_when_all_hold() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta] = ["Alpha", "Beta"].map(|name| types.class(name));
    for (first, second) in [(alpha, beta), (beta, alpha)] {
        let mut call = Call::new(types);
        let f = call.var();
        forks(&mut call, types, either(types, first, second), f, 0);
        assert_eq!(call.solve(f), Some(second));
        assert!(!call.session.inconsistent);
    }
}

#[test]
fn a_declared_bound_that_rules_every_part_out_is_what_the_call_fails_for() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [animal, plant] = ["Animal", "Plant"].map(|name| types.class(name));
    for limited in [true, false] {
        let mut call = Call::new(types);
        let f = call.var();
        if limited {
            call.bound(f, [declared(animal)]);
        } else {
            call.bound(f, [lower(animal)]);
        }
        let parts = types.both(types.class("OfRock"), types.class("OfPlant"));
        forks(&mut call, types, parts, f, 0);
        call.solve(f);
        assert!(call.session.inconsistent);
        let failure = call.session.failure.expect("a failure");
        assert_eq!(failure.source.is_from_declared_bound(), limited);
        let expected = if limited {
            (plant, animal)
        } else {
            (animal, plant)
        };
        assert_eq!((failure.lhs, failure.rhs), expected);
    }
}

#[test]
fn a_type_parameter_takes_the_bound_the_other_argument_goes_with() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    for (slot, name) in [(0, "multi"), (2, "chain")] {
        // `chain` has the bounds of its sibling `T`.
        let s = parameter(&fixture, slot, name, 0);
        for argument in ["Alpha", "Beta"] {
            let argument = types.class(argument);
            let mut call = Call::new(types);
            let f = call.var();
            forks(&mut call, types, s, f, 0);
            let tf = call.ty(f);
            assert!(add(&mut call, types, argument, Rel::Subtype, tf, 1));
            assert_eq!(call.solve(f), Some(argument), "{name}");
            assert!(!call.session.inconsistent, "{name}");
        }
    }
}

/// `where S : T, S : U, U : S` has no class bound to be below anything by
/// (REQ-9889).
#[test]
fn type_parameters_that_bound_each_other_in_a_circle_do_not_fork() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    for index in [0, 2] {
        let s = parameter(&fixture, 1, "cyclic", index);
        let mut call = Call::new(types);
        let f = call.var();
        let parameter = types.bare("A", call.ty(f));
        assert!(!add(&mut call, types, s, Rel::Subtype, parameter, 0));
        assert!(call.session.inconsistent && !call.session.unsettled);
        assert!(!call.session.has_pending_work());
    }
}

/// `F` is `Alpha` or `Beta`, `G` is `Beta` or `Other`, and they are one.
#[test]
fn two_arguments_that_share_a_type_are_decided_together() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta, other] = ["Alpha", "Beta", "Other"].map(|name| types.class(name));
    // Whichever of its parts each argument tries first.
    for (first, second) in [
        ((alpha, beta), (beta, other)),
        ((beta, alpha), (beta, other)),
        ((beta, alpha), (other, beta)),
        ((alpha, beta), (other, beta)),
    ] {
        let mut call = Call::new(types);
        let [f, g] = [(); 2].map(|()| call.var());
        forks(&mut call, types, either(types, first.0, first.1), f, 0);
        forks(&mut call, types, either(types, second.0, second.1), g, 1);
        let [tf, tg] = [f, g].map(|var| call.ty(var));
        assert!(add(&mut call, types, tf, Rel::Equal, tg, 2));
        assert_eq!(call.solve(f), Some(beta));
        assert_eq!(fixed(&call, g), Some(beta));
        assert!(!call.session.inconsistent);
    }
}

/// `V := List<W>` leaves the two forks without a variable in common but for
/// what stands behind `V`: `V` is `List<Alpha>` or `List<Beta>` and tries
/// `Beta` first, which `W` being `Alpha` or `Other` rules out.
#[test]
fn arguments_connected_through_a_fixed_type_are_decided_together() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta, other] = ["Alpha", "Beta", "Other"].map(|name| types.class(name));
    let list = |of| types.bare("List", of);
    let mut call = Call::new(types);
    let [v, w] = [(); 2].map(|()| call.var());
    forks(
        &mut call,
        types,
        either(types, list(alpha), list(beta)),
        v,
        0,
    );
    forks(&mut call, types, either(types, alpha, other), w, 1);
    let of_w = list(call.ty(w));
    call.session.fix(types.db, &KotlinPolicy, v, of_w);
    assert_eq!(call.solve(w), Some(alpha));
    assert!(!call.session.inconsistent, "{:?}", call.session.failure);
}

/// Ten arguments of which one fits in no way: eleven branches, and not the
/// two to the tenth of one system.
#[test]
fn independent_arguments_are_decided_one_by_one() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta, other] = ["Alpha", "Beta", "Other"].map(|name| types.class(name));
    let mut call = Call::new(types);
    let vars = [(); 10].map(|()| call.var());
    for (var, index) in vars.into_iter().zip(0..) {
        forks(&mut call, types, either(types, alpha, beta), var, index);
    }
    let last = call.ty(vars[9]);
    assert!(add(&mut call, types, other, Rel::Subtype, last, 10));
    assert_eq!(tried(&mut call, types, FULL), 9 + 2);
    assert!(call.session.inconsistent && !call.session.unsettled);
    let failure = call.session.failure.expect("a failure");
    assert_eq!((failure.lhs, failure.rhs), (other, beta));
    assert_eq!(failure.source, BoundSource::Incorporated);
}

/// More arguments of one type than the search has attempts (REQ-8499): that
/// no combination was found says nothing against the call.
#[test]
fn a_call_with_too_many_forks_to_try_is_not_rejected() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta] = ["Alpha", "Beta"].map(|name| types.class(name));
    for (arguments, mode, decided) in [
        (ATTEMPTS, FULL, true),
        (ATTEMPTS + 1, FULL, false),
        (ATTEMPTS, PARTIAL, true),
        (ATTEMPTS + 1, PARTIAL, false),
    ] {
        let case = (arguments, mode, decided);
        let mut call = Call::new(types);
        let f = call.var();
        let parameter = types.bare("A", call.ty(f));
        call.session.set_return_type(parameter);
        for _ in 0..arguments {
            forks(&mut call, types, either(types, alpha, beta), f, 0);
        }
        call.bound(f, [lower(beta)]);
        assert_eq!(tried(&mut call, types, mode), ATTEMPTS, "{case:?}");
        assert!(!call.session.inconsistent && !call.session.unsettled);
        assert!(call.session.failure.is_none(), "{case:?}");
        let expected = (mode == FULL).then_some(beta);
        assert_eq!(fixed(&call, f), expected, "{case:?}");
        // `Partial` decides no fork, and keeps them for the enclosing call.
        assert_eq!(call.session.has_pending_work(), mode == PARTIAL);
        // A fork that was decided leaves the equality it was decided to.
        let f = call.session.var(f).expect("a variable of the call");
        let equalities = f.bounds.equal.len();
        assert_eq!(equalities, usize::from(decided && mode == FULL), "{case:?}");
    }
}

/// Eight forks that hold both ways and one that a declared bound rules out,
/// all of one component: every combination tried fails for the declared bound,
/// and yet most are never tried.
#[test]
fn a_search_that_stops_early_blames_no_declared_bound() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta, animal] = ["Alpha", "Beta", "Animal"].map(|name| types.class(name));
    for (holding, mode, stops) in [
        (8, FULL, true),
        (8, PARTIAL, true),
        (3, FULL, false),
        (3, PARTIAL, false),
    ] {
        let case = (holding, mode);
        let mut call = Call::new(types);
        let [shared, limited] = [(); 2].map(|()| call.var());
        call.bound(limited, [declared(animal)]);
        let above = call.ty(shared);
        for index in 0..holding {
            let var = call.var();
            let ty = call.ty(var);
            assert!(add(&mut call, types, ty, Rel::Subtype, above, index));
            forks(&mut call, types, either(types, alpha, beta), var, index);
        }
        let ty = call.ty(limited);
        assert!(add(&mut call, types, ty, Rel::Subtype, above, 20));
        let parts = types.both(types.class("OfRock"), types.class("OfPlant"));
        forks(&mut call, types, parts, limited, 21);
        let branches = tried(&mut call, types, mode);
        // Two branches, two after each of them, and so on.
        let all = (2 << (holding + 1)) - 2;
        assert_eq!(branches, if stops { ATTEMPTS } else { all }, "{case:?}");
        assert_eq!(call.session.inconsistent, !stops, "{case:?}");
        assert!(!call.session.unsettled, "{case:?}");
        let blamed = call
            .session
            .failure
            .map(|failure| failure.source.is_from_declared_bound());
        assert_eq!(blamed, (!stops).then_some(true), "{case:?}");
    }
}

/// The call's own argument `U` is fixed between two probes of the forks over
/// its return type, which stays for the enclosing call to decide.
#[test]
fn an_applicability_check_decides_no_fork_however_often_it_probes() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta, other] = ["Alpha", "Beta", "Other"].map(|name| types.class(name));
    let mut call = Call::new(types);
    let [u, f] = [(); 2].map(|()| call.var());
    let parameter = types.bare("A", call.ty(f));
    call.session.set_return_type(parameter);
    call.bound(u, [lower(alpha)]);
    forks(&mut call, types, either(types, beta, alpha), f, 1);
    forks(&mut call, types, either(types, beta, other), f, 2);
    // `Alpha` with `Other` and `Beta`, then `Beta` with `Other` and `Beta`:
    // six branches a probe, and a probe before and after `U`.
    assert_eq!(tried(&mut call, types, PARTIAL), 2 * 6);
    assert!(!call.session.inconsistent && !call.session.unsettled);
    assert_eq!([u, f].map(|var| fixed(&call, var)), [Some(alpha), None]);
    assert!(call.session.has_pending_work());
    let var = call.session.var(f).expect("a variable of the call");
    assert_eq!(var.bounds.all().count(), 0);

    assert_eq!(call.solve(f), Some(beta));
    assert!(!call.session.inconsistent && !call.session.has_pending_work());
}

/// `SubBeta <: F` alone would fix `F` to `SubBeta`, which is neither `Alpha`
/// nor `Beta`; K2 doesn't fix a variable a fork still constrains.
#[test]
fn an_applicability_check_fixes_no_variable_a_fork_constrains() {
    let fixture = kotlin(SOURCE);
    let types = Types::of(&fixture);
    let [alpha, beta, sub] = ["Alpha", "Beta", "SubBeta"].map(|name| types.class(name));
    let mut call = Call::new(types);
    let f = call.var();
    forks(&mut call, types, either(types, alpha, beta), f, 0);
    call.bound(f, [lower(sub)]);
    tried(&mut call, types, PARTIAL);
    assert_eq!(fixed(&call, f), None);
    assert!(!call.session.inconsistent, "{:?}", call.session.failure);
    assert_eq!(call.solve(f), Some(beta));
    assert!(!call.session.inconsistent);
}
