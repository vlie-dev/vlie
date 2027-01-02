// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The greatest lower bound of a variable's upper bounds (JLS 5.1.10), read
//! from the resolution it gives.

use rustc_hash::FxHashSet;
use vlie_inference_constraints::{InferencePolicy, Resolution, StepSet};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use super::{array, class, generic, of, platform, session, type_variable, upper, workspace, zoo};

/// What a variable resolves to when `uppers` bound it, in this order.
fn glb<'db>(db: &'db dyn Db, uppers: &[Type<'db>]) -> Type<'db> {
    let (mut sess, [a], _) = session(db);
    // The queue takes the last bound first.
    for t in uppers.iter().rev() {
        sess.push_bound(a, upper(*t));
    }
    sess.incorporate(db, &JavaPolicy);
    let carried: Vec<Type<'db>> = sess
        .var(a)
        .expect("declared above")
        .bounds
        .upper
        .iter()
        .map(|b| b.ty)
        .collect();
    assert_eq!(carried, uppers, "the bounds stand in the order given");
    match JavaPolicy.resolve(
        db,
        &sess,
        sess.var(a).expect("declared above"),
        StepSet::All,
    ) {
        Resolution::Solved(t) => t,
        other => panic!("{uppers:?} have a greatest lower bound: {other:?}"),
    }
}

/// The glb of two types, which is the same whichever comes first.
fn glb_of_pair<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> Type<'db> {
    let t = glb(db, &[a, b]);
    assert_eq!(glb(db, &[b, a]), t, "{a:?} and {b:?} in either order");
    t
}

fn all_of<'db, const N: usize>(db: &'db dyn Db, types: [Type<'db>; N]) -> FxHashSet<Type<'db>> {
    types.into_iter().map(|t| platform(db, t)).collect()
}

fn parts<'db>(db: &'db dyn Db, t: Type<'db>) -> FxHashSet<Type<'db>> {
    match t.kind(db) {
        TypeKind::Intersection(parts) => parts.iter().copied().collect(),
        _ => [t].into_iter().collect(),
    }
}

#[test]
fn a_bound_below_every_other_is_the_glb() {
    let db = zoo();
    let db = db.db();
    let t = |name| class(db, name);
    let (animal, duck, object) = (t("Animal"), t("Duck"), t("Object"));
    assert_eq!(glb(db, &[animal]), platform(db, animal));
    for other in [animal, t("Runner"), object] {
        assert_eq!(glb_of_pair(db, duck, other), platform(db, duck));
    }
    assert_eq!(
        glb_of_pair(db, t("Runner"), object),
        platform(db, t("Runner"))
    );
    assert_eq!(
        glb(db, &[object, t("Runner"), animal, t("Swimmer"), duck]),
        platform(db, duck)
    );
}

#[test]
fn unrelated_bounds_give_one_intersection_in_every_order() {
    let db = zoo();
    let db = db.db();
    let [a, b, c] = ["Animal", "Runner", "Swimmer"].map(|name| class(db, name));
    let all = glb(db, &[a, b, c]);
    assert!(matches!(all.kind(db), TypeKind::Intersection(_)));
    assert_eq!(parts(db, all), all_of(db, [a, b, c]));
    for order in [[a, c, b], [b, a, c], [b, c, a], [c, a, b], [c, b, a]] {
        assert_eq!(glb(db, &order), all, "{order:?}");
    }
}

#[test]
fn nullness_makes_no_second_bound() {
    let db = zoo();
    let db = db.db();
    let animal = class(db, "Animal");
    for nullness in [Nullability::Unknown, Nullability::Nullable] {
        let again = Type::new(db, animal.kind(db).clone(), nullness);
        assert_eq!(glb_of_pair(db, animal, again), platform(db, animal));
    }
}

#[test]
fn a_type_variable_is_a_type_of_its_own() {
    // `glb(Box<?>, Box<E>)` is `Box<E>`, and `glb(Animal, B)` is `B` for
    // `B extends Animal`; a variable that `Animal` doesn't bound stays beside it.
    let db = workspace("class Animal {} class Box<T> {} class Owner<E, B extends Animal> {}");
    let db = db.db();
    let (e, b) = (type_variable(db, "Owner", 0), type_variable(db, "Owner", 1));
    let animal = class(db, "Animal");
    let any = generic(db, "Box", &[TypeArg::Star]);
    let of_e = of(db, "Box", &[e]);
    assert_eq!(glb_of_pair(db, any, of_e), platform(db, of_e));
    assert_eq!(glb_of_pair(db, animal, b), platform(db, b));
    for (a, b) in [(e, animal), (e, b)] {
        assert_eq!(parts(db, glb_of_pair(db, a, b)), all_of(db, [a, b]));
    }
}

#[test]
fn array_bounds_meet_by_their_elements() {
    let db = zoo();
    let db = db.db();
    let (animals, dogs) = (array(db, class(db, "Animal")), array(db, class(db, "Dog")));
    assert_eq!(glb_of_pair(db, animals, dogs), platform(db, dogs));
}

#[test]
fn a_type_that_shares_its_parts_is_read_in_linear_time() {
    // `Pair<X, X>` nested 28 deep spells 2^28 arguments.
    let db = zoo();
    let db = db.db();
    let runner = class(db, "Runner");
    let shared = (0..28).fold(class(db, "Dog"), |t, _| of(db, "Pair", &[t, t]));
    assert_eq!(
        parts(db, glb_of_pair(db, shared, runner)),
        all_of(db, [shared, runner])
    );
}
