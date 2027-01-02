// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution of a variable from its bounds, step by step (JLS 18.4).

use vlie_inference_constraints::{
    Bound, CaptureOf, InferencePolicy, InferenceSession, Resolution, StepSet,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{
    CaptureSite, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use super::{class, class_id, equal, lower, of, of_kind, platform, session, upper, workspace, zoo};

const STEPS: [StepSet; 3] = [StepSet::Eq, StepSet::EqLower, StepSet::All];

/// `Ok(None)` when no bound applies yet, `Err` when the bounds contradict.
type Resolved<'db> = Result<Option<Type<'db>>, &'static str>;

fn resolve<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    id: InferVarId,
    steps: StepSet,
) -> Resolved<'db> {
    let var = sess.var(id).expect("a variable of the session");
    match JavaPolicy.resolve(db, sess, var, steps) {
        Resolution::Solved(t) => Ok(Some(t)),
        Resolution::NoBound => Ok(None),
        Resolution::Failed => Err("contradictory"),
    }
}

/// What `bounds` on one variable resolve it to at each step set.
fn by_step<'db>(db: &'db dyn Db, bounds: &[Bound<'db>]) -> [Resolved<'db>; 3] {
    let (sess, [a], _) = session_with(db, bounds);
    STEPS.map(|steps| resolve(db, &sess, a, steps))
}

fn session_with<'db>(
    db: &'db dyn Db,
    bounds: &[Bound<'db>],
) -> (InferenceSession<'db>, [InferVarId; 1], [Type<'db>; 1]) {
    let (mut sess, ids, types) = session::<1>(db);
    for bound in bounds {
        sess.push_bound(ids[0], *bound);
    }
    sess.incorporate(db, &JavaPolicy);
    (sess, ids, types)
}

#[test]
fn each_step_set_admits_one_more_kind_of_bound() {
    let db = zoo();
    let db = db.db();
    let animal = class(db, "Animal");
    let found = Ok(Some(platform(db, animal)));
    assert_eq!(by_step(db, &[equal(animal)]), [found; 3]);
    assert_eq!(by_step(db, &[lower(animal)]), [Ok(None), found, found]);
    assert_eq!(by_step(db, &[upper(animal)]), [Ok(None), Ok(None), found]);
}

#[test]
fn an_equality_goes_before_a_lower_bound_and_that_before_an_upper_one() {
    let db = zoo();
    let db = db.db();
    let (object, animal, dog) = (class(db, "Object"), class(db, "Animal"), class(db, "Dog"));
    let is = |t| Ok(Some(platform(db, t)));
    assert_eq!(
        by_step(db, &[upper(object), lower(dog), equal(animal)]),
        [is(animal); 3]
    );
    assert_eq!(
        by_step(db, &[upper(object), lower(dog)]),
        [Ok(None), is(dog), is(dog)]
    );
}

#[test]
fn several_lower_bounds_give_their_least_upper_bound() {
    let db = zoo();
    let db = db.db();
    let bounds = ["Dog", "Cat", "Dog"].map(|name| lower(class(db, name)));
    let animal = Ok(Some(platform(db, class(db, "Animal"))));
    assert_eq!(by_step(db, &bounds), [Ok(None), animal, animal]);
}

#[test]
fn a_bottom_lower_bound_says_nothing() {
    // A lambda body that only throws (JLS 15.27.3).
    let db = zoo();
    let db = db.db();
    let never = lower(Type::new(db, TypeKind::Never, Nullability::NotNull));
    let is = |t| Ok(Some(platform(db, t)));
    let animal = class(db, "Animal");
    assert_eq!(
        by_step(db, &[never, upper(animal)]),
        [Ok(None), Ok(None), is(animal)]
    );
    assert_eq!(
        by_step(db, &[never, lower(animal)]),
        [Ok(None), is(animal), is(animal)]
    );
    assert_eq!(
        by_step(db, &[never]),
        [Ok(None), Ok(None), is(class(db, "Object"))]
    );
}

#[test]
fn a_variable_no_bound_informs_is_object_when_object_can_be_read() {
    let db = zoo();
    let db = db.db();
    let object = Ok(Some(platform(db, class(db, "Object"))));
    assert_eq!(by_step(db, &[]), [Ok(None), Ok(None), object]);

    let (empty, _) = TestDb::single_java("");
    assert_eq!(by_step(empty.db(), &[]), [Ok(None); 3]);
}

#[test]
fn a_primitive_is_no_instantiation() {
    // A Java argument is boxed before it bounds a variable.
    let db = zoo();
    let db = db.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let failed = Err("contradictory");
    assert_eq!(by_step(db, &[equal(int)]), [failed; 3]);
    assert_eq!(by_step(db, &[lower(int)]), [Ok(None), failed, failed]);
    assert_eq!(by_step(db, &[upper(int)]), [Ok(None), Ok(None), failed]);
}

#[test]
fn a_resolved_type_has_the_platform_nullness_at_every_depth() {
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    let nullable = Type::new(db, dog.kind(db).clone(), Nullability::Nullable);
    let resolved = by_step(db, &[equal(of(db, "Box", &[nullable]))])[0];
    let Ok(Some(t)) = resolved else {
        panic!("the equality decides: {resolved:?}");
    };
    assert_eq!(t.nullability(db), Nullability::Unknown);
    let TypeKind::Applied { args, .. } = t.kind(db) else {
        panic!("a class type: {t:?}");
    };
    let plain = Type::new(db, dog.kind(db).clone(), Nullability::Unknown);
    assert_eq!(**args, [TypeArg::Invariant(plain)]);
}

#[test]
fn an_equality_with_an_open_variable_waits_for_a_proper_lower_bound() {
    // `α = β` beside `α :> Dog` makes `α` a `Dog`, which `β` then equals.
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    let never = Type::new(db, TypeKind::Never, Nullability::NotNull);
    for (steps, expected) in [
        (StepSet::Eq, Ok(None)),
        (StepSet::EqLower, Ok(Some(platform(db, dog)))),
    ] {
        let (mut sess, [a, _], [_, other]) = session(db);
        sess.push_bound(a, equal(other));
        sess.push_bound(a, lower(dog));
        sess.incorporate(db, &JavaPolicy);
        assert_eq!(resolve(db, &sess, a, steps), expected, "{steps:?}");
    }
    for uninforming in [None, Some(lower(never)), Some(upper(dog))] {
        let (mut sess, [a, _], [_, other]) = session(db);
        sess.push_bound(a, equal(other));
        if let Some(bound) = uninforming {
            sess.push_bound(a, bound);
        }
        sess.incorporate(db, &JavaPolicy);
        assert_eq!(
            resolve(db, &sess, a, StepSet::Eq),
            Ok(Some(other)),
            "{uninforming:?}"
        );
    }
}

#[test]
fn an_equality_resolves_a_variable_its_own_bound_names() {
    // `T = β` beside `T extends Box<T>`.
    let db = zoo();
    let db = db.db();
    let (mut sess, [a, _], [var, other]) = session(db);
    sess.push_bound(a, equal(other));
    sess.push_bound(a, upper(of(db, "Box", &[var])));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(
        STEPS.map(|steps| resolve(db, &sess, a, steps)),
        [Ok(Some(other)); 3]
    );
}

#[test]
fn a_proper_bound_is_preferred_to_one_that_names_a_variable() {
    let db = zoo();
    let db = db.db();
    let object = class(db, "Object");
    let dogs = of(db, "Box", &[class(db, "Dog")]);
    for (make, steps) in [
        (equal as fn(Type<'_>) -> Bound<'_>, StepSet::Eq),
        (lower, StepSet::EqLower),
        (upper, StepSet::All),
    ] {
        let (mut sess, [a, _], [_, other]) = session(db);
        let improper = of(db, "Box", &[other]);
        sess.push_bound(a, make(improper));
        sess.incorporate(db, &JavaPolicy);
        assert_eq!(
            resolve(db, &sess, a, steps),
            Ok(Some(improper.with_nullability_stripped(db))),
            "nothing proper bounds it at {steps:?}"
        );
        sess.push_bound(
            a,
            make(if steps == StepSet::EqLower {
                object
            } else {
                dogs
            }),
        );
        sess.incorporate(db, &JavaPolicy);
        let expected = if steps == StepSet::EqLower {
            object
        } else {
            dogs
        };
        assert_eq!(
            resolve(db, &sess, a, steps),
            Ok(Some(platform(db, expected))),
            "{steps:?}"
        );
    }
}

#[test]
fn a_thrown_variable_is_a_runtime_exception_where_its_bounds_allow() {
    let db = zoo();
    let db = db.db();
    let t = |name| class(db, name);
    let is = |name| Ok(Some(platform(db, class(db, name))));
    let nullable = Type::new(db, t("Exception").kind(db).clone(), Nullability::Nullable);
    for (bounds, expected) in [
        (vec![], [Ok(None), Ok(None), is("RuntimeException")]),
        (
            vec![upper(t("Throwable")), upper(t("Exception"))],
            [Ok(None), Ok(None), is("RuntimeException")],
        ),
        (
            vec![upper(nullable)],
            [Ok(None), Ok(None), is("RuntimeException")],
        ),
        (vec![upper(t("Dog"))], [Ok(None), Ok(None), is("Dog")]),
        (
            vec![upper(t("Throwable")), lower(t("Exception"))],
            [Ok(None), is("Exception"), is("Exception")],
        ),
        (vec![equal(t("Exception"))], [is("Exception"); 3]),
    ] {
        let (mut sess, [a], _) = session_with(db, &bounds);
        sess.mark_throws(a);
        assert_eq!(
            STEPS.map(|steps| resolve(db, &sess, a, steps)),
            expected,
            "{bounds:?}"
        );
    }
}

#[test]
fn a_thrown_variable_reads_its_proper_bounds_alone() {
    let db = zoo();
    let db = db.db();
    let runtime = platform(db, class(db, "RuntimeException"));
    for make in [upper as fn(Type<'_>) -> Bound<'_>, lower] {
        let (mut sess, [a, _], [_, other]) = session(db);
        sess.mark_throws(a);
        sess.push_bound(a, make(of(db, "Box", &[other])));
        sess.incorporate(db, &JavaPolicy);
        assert_eq!(resolve(db, &sess, a, StepSet::All), Ok(Some(runtime)));
    }
    // `<E extends Exception & Comparable<E>>`.
    let (mut sess, [a], [var]) = session(db);
    sess.mark_throws(a);
    sess.push_bound(a, upper(class(db, "Exception")));
    sess.push_bound(a, upper(of(db, "Comparable", &[var])));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(resolve(db, &sess, a, StepSet::All), Ok(Some(runtime)));
}

#[test]
fn a_thrown_variable_keeps_its_bound_when_no_runtime_exception_can_be_read() {
    let (mut db, _) = TestDb::single_java("class Problem {}");
    db.seal_workspace();
    let db = db.db();
    let problem = class(db, "Problem");
    let (mut sess, [a], _) = session_with(db, &[upper(problem)]);
    sess.mark_throws(a);
    assert_eq!(
        resolve(db, &sess, a, StepSet::All),
        Ok(Some(platform(db, problem)))
    );
}

#[test]
fn a_capture_variable_resolves_to_its_own_capture_in_the_last_step() {
    let db =
        workspace("class Animal {} class Dog extends Animal {} class Box<T extends Animal> {}");
    let db = db.db();
    let (animal, dog) = (class(db, "Animal"), class(db, "Dog"));
    let owner = class_id(db, "Box");
    for (wildcard, upper_bound, lower_bound) in [
        (TypeArg::Covariant(dog), dog, None),
        (TypeArg::Contravariant(dog), animal, Some(dog)),
        (TypeArg::Star, animal, None),
    ] {
        let (mut sess, [a], [var]) = session(db);
        let label = format!("{wildcard:?}");
        sess.mark_captured(
            a,
            CaptureOf {
                owner,
                index: 0,
                wildcard,
                declared: Some(animal),
                group: None,
            },
        );
        sess.push_bound(a, upper(of(db, "Comparable", &[var])));
        sess.incorporate(db, &JavaPolicy);
        let captured = of_kind(
            db,
            TypeKind::Captured {
                owner,
                index: 0,
                upper: upper_bound,
                lower: lower_bound,
                site: CaptureSite::Resolution(a),
                siblings: Box::default(),
            },
        );
        assert_eq!(
            STEPS.map(|steps| resolve(db, &sess, a, steps)),
            [Ok(None), Ok(None), Ok(Some(platform(db, captured)))],
            "{label}"
        );
    }
}
