// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which variable is solved next (JLS 18.4, javac's `GraphSolver`).

use vlie_inference_constraints::{
    Bound, CaptureOf, CompletionMode, InferencePolicy, InferenceSession, StepSet,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::Db;
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use super::{class, class_id, equal, lower, of, session, solution, upper, view, zoo};

fn next<'db>(db: &'db dyn Db, sess: &InferenceSession<'db>) -> Option<InferVarId> {
    JavaPolicy.next_to_fix(db, sess).map(|(id, steps)| {
        assert_eq!(
            steps,
            StepSet::Eq,
            "every variable starts at the first step"
        );
        id
    })
}

/// A session whose variables carry `bounds`, by the variable's position.
fn bounded<'db, const N: usize>(
    db: &'db dyn Db,
    bounds: impl Fn(&[Type<'db>; N]) -> Vec<(usize, Bound<'db>)>,
) -> (InferenceSession<'db>, [InferVarId; N]) {
    let (mut sess, ids, types) = session::<N>(db);
    for (i, bound) in bounds(&types) {
        sess.push_bound(ids[i], bound);
    }
    sess.incorporate(db, &JavaPolicy);
    assert!(!sess.inconsistent, "the bounds are consistent");
    (sess, ids)
}

#[test]
fn nothing_is_next_without_an_open_variable() {
    let db = zoo();
    let db = db.db();
    assert_eq!(next(db, &InferenceSession::new(view(db))), None);
    let (mut sess, [a], _) = session(db);
    sess.fix(db, &JavaPolicy, a, class(db, "Dog"));
    assert_eq!(next(db, &sess), None);
}

#[test]
fn a_variable_waits_for_those_its_bounds_name() {
    // `PriorityQueue.of(Tuple.of(1, "a"), ..)`: the element type takes the
    // tuple that `T1` and `T2` make.
    let db = zoo();
    let db = db.db();
    let (dog, cat) = (class(db, "Dog"), class(db, "Cat"));
    let (mut sess, [element, first, second]) = bounded(db, |[_, first, second]| {
        vec![
            (0, lower(of(db, "Pair", &[*first, *second]))),
            (0, upper(class(db, "Object"))),
            (1, lower(dog)),
            (2, lower(cat)),
        ]
    });
    let mut order = Vec::new();
    for solution in [dog, cat, of(db, "Pair", &[dog, cat])] {
        let id = next(db, &sess).expect("three variables are open");
        order.push(id);
        sess.fix(db, &JavaPolicy, id, solution);
    }
    assert_eq!(order, [first, second, element]);
}

#[test]
fn a_bounded_variable_goes_before_one_nothing_informs() {
    let db = zoo();
    let db = db.db();
    let dog = class(db, "Dog");
    let (mut sess, [unbounded, first, second]) =
        bounded(db, |_| vec![(2, lower(dog)), (1, upper(dog))]);
    assert_eq!(next(db, &sess), Some(first), "the first declared of two");
    sess.fix(db, &JavaPolicy, first, dog);
    assert_eq!(next(db, &sess), Some(second));
    sess.fix(db, &JavaPolicy, second, dog);
    assert_eq!(next(db, &sess), Some(unbounded));
}

#[test]
fn the_best_informed_variable_of_a_cycle_goes_first() {
    // Two variables below each other's `Box`, so each depends on the other.
    let db = zoo();
    let db = db.db();
    let (dog, object) = (class(db, "Dog"), class(db, "Object"));
    let never = Type::new(db, TypeKind::Never, Nullability::NotNull);
    type Case<'db> = (&'static str, Vec<Bound<'db>>, Vec<Bound<'db>>, usize);
    let cases: [Case<'_>; 7] = [
        ("neither informed", vec![], vec![], 0),
        ("both informed alike", vec![lower(dog)], vec![lower(dog)], 0),
        ("an upper bound", vec![], vec![upper(object)], 1),
        (
            "a lower over an upper",
            vec![upper(object)],
            vec![lower(dog)],
            1,
        ),
        (
            "an equality over a lower",
            vec![lower(dog)],
            vec![equal(object)],
            1,
        ),
        (
            "the first equality",
            vec![equal(object)],
            vec![lower(dog)],
            0,
        ),
        (
            "a bottom bound is none",
            vec![lower(never)],
            vec![upper(object)],
            1,
        ),
    ];
    for (label, of_first, of_second, expected) in cases {
        let (sess, ids) = bounded(db, |[first, second]| {
            let cycle = [
                (0, lower(of(db, "Box", &[*second]))),
                (1, lower(of(db, "Box", &[*first]))),
            ];
            let first = of_first.iter().map(|b| (0, *b));
            let second = of_second.iter().map(|b| (1, *b));
            cycle.into_iter().chain(first).chain(second).collect()
        });
        assert_eq!(next(db, &sess), Some(ids[expected]), "{label}");
    }
}

#[test]
fn a_bound_that_names_the_cycle_informs_no_variable_of_it() {
    let db = zoo();
    let db = db.db();
    let boxed = |t| of(db, "Box", &[t]);
    let object = class(db, "Object");
    let (sess, [_, second]) = bounded(db, |[first, second]| {
        vec![
            (0, equal(boxed(*second))),
            (1, lower(boxed(*first))),
            (1, upper(object)),
        ]
    });
    assert_eq!(next(db, &sess), Some(second), "an equality");
    for make in [lower, upper] {
        let (sess, [first, _]) = bounded(db, |[first, second]| {
            vec![(0, lower(boxed(*second))), (1, make(boxed(*first)))]
        });
        assert_eq!(next(db, &sess), Some(first), "the first of equals");
    }
}

#[test]
fn a_cycle_goes_before_a_variable_that_depends_on_it() {
    let db = zoo();
    let db = db.db();
    let (sess, [_, first, _]) = bounded(db, |[_, first, second]| {
        vec![
            (0, lower(of(db, "Box", &[*second]))),
            (0, lower(class(db, "Dog"))),
            (1, lower(of(db, "Box", &[*second]))),
            (2, lower(of(db, "Box", &[*first]))),
        ]
    });
    assert_eq!(next(db, &sess), Some(first));
}

#[test]
fn a_bound_on_itself_holds_no_variable_back() {
    let db = zoo();
    let db = db.db();
    let (sess, [a, _]) = bounded(db, |[a, _]| vec![(0, upper(of(db, "Comparable", &[*a])))]);
    assert_eq!(next(db, &sess), Some(a));
}

fn capture_of<'db>(db: &'db dyn Db, wildcard: TypeArg<'db>) -> CaptureOf<'db> {
    CaptureOf {
        owner: class_id(db, "Box"),
        index: 0,
        wildcard,
        declared: None,
        group: None,
    }
}

#[test]
fn a_capture_variable_waits_for_what_its_wildcard_names() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [captured, a], [_, var]) = session(db);
    sess.mark_captured(captured, capture_of(db, TypeArg::Covariant(var)));
    sess.push_bound(captured, upper(class(db, "Object")));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(next(db, &sess), Some(a));
}

#[test]
fn a_capture_variable_waits_for_dependencies_through_a_fixed_alias() {
    let db = zoo();
    let db = db.db();
    for in_wildcard in [true, false] {
        let (mut sess, [captured, a, b], [_, ta, tb]) = session(db);
        let dog = class(db, "Dog");
        let mut metadata = capture_of(db, TypeArg::Covariant(if in_wildcard { ta } else { dog }));
        metadata.declared = (!in_wildcard).then_some(ta);
        sess.mark_captured(captured, metadata);
        sess.push_bound(captured, upper(class(db, "Object")));
        sess.incorporate(db, &JavaPolicy);
        sess.fix(db, &JavaPolicy, a, tb);
        assert_eq!(next(db, &sess), Some(b));
    }
}

#[test]
fn a_variable_named_by_the_bound_of_a_capture_waits_for_it() {
    // JLS 18.4 turns the dependency round for a capture variable.
    let db = zoo();
    let db = db.db();
    let (mut sess, [a, captured], [var, _]) = session(db);
    sess.mark_captured(captured, capture_of(db, TypeArg::Star));
    sess.push_bound(captured, upper(of(db, "Box", &[var])));
    sess.push_bound(a, lower(class(db, "Dog")));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(next(db, &sess), Some(captured));
}

#[test]
fn what_a_waiting_lambda_returns_goes_after_what_it_takes() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [output, input], _) = session(db);
    sess.push_bound(output, lower(class(db, "Dog")));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(next(db, &sess), Some(output), "nothing waits yet");
    sess.add_stuck(db, &JavaPolicy, vec![input], vec![output], Vec::new());
    assert_eq!(next(db, &sess), Some(input));
}

#[test]
fn a_variable_left_to_the_enclosing_call_holds_none_back() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [open, a], [var, _]) = session(db);
    sess.solve(db, &JavaPolicy, CompletionMode::Applicability);
    assert_eq!(solution(&sess, open), None);
    assert_eq!(next(db, &sess), None, "both were left open");
    let b = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(b, lower(of(db, "Box", &[var])));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(next(db, &sess), Some(b));
    assert_eq!(solution(&sess, a), None);
}
