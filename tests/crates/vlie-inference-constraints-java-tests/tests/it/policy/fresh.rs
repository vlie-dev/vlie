// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Variables resolved as fresh type variables, and cycles of them (JLS
//! 18.4's second method, 4.10.5).

use vlie_inference_constraints::{
    Bound, CaptureOf, CompletionMode, InferencePolicy, InferenceSession, Resolution, StepSet,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::{Db, TestDb};
use vlie_type_model::{InferVarId, Type, TypeArg, TypeKind};

use super::{
    array, class, class_id, equal, generic, inner_of, intersection, lower, of, platform, session,
    solution, upper, workspace, zoo,
};

/// A session whose variables carry `bounds`, by the variable's position.
fn bounded<'db, const N: usize>(
    db: &'db dyn Db,
    bounds: impl Fn(&[Type<'db>; N]) -> Vec<(usize, Bound<'db>)>,
) -> (InferenceSession<'db>, [InferVarId; N]) {
    let (mut sess, ids, types) = session::<N>(db);
    for (i, bound) in bounds(&types).into_iter().rev() {
        sess.push_bound(ids[i], bound);
    }
    sess.incorporate(db, &JavaPolicy);
    assert!(!sess.inconsistent, "the bounds are consistent");
    (sess, ids)
}

fn fresh<'db>(db: &'db dyn Db, sess: &InferenceSession<'db>, id: InferVarId) -> Option<Type<'db>> {
    JavaPolicy.fresh_type_variable(db, sess, sess.var(id).expect("a variable of the session"))
}

fn cycle<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    id: InferVarId,
) -> Option<Vec<(InferVarId, Type<'db>)>> {
    JavaPolicy.fresh_cycle_instantiations(
        db,
        sess,
        sess.var(id).expect("a variable of the session"),
    )
}

/// `name<? extends bound>`.
fn extending<'db>(db: &'db dyn Db, name: &str, bound: Type<'db>) -> Type<'db> {
    generic(db, name, &[TypeArg::Covariant(bound)])
}

/// The resolved glb of two types neither of which is below the other.
fn glb_of<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> Type<'db> {
    let (sess, [v]) = bounded(db, |_: &[_; 1]| vec![(0, upper(a)), (0, upper(b))]);
    fresh(db, &sess, v).expect("two bounds")
}

/// `name<?>`.
fn any<'db>(db: &'db dyn Db, name: &str) -> Type<'db> {
    generic(db, name, &[TypeArg::Star])
}

#[test]
fn a_variable_its_bounds_do_not_name_takes_the_glb_of_the_proper_ones() {
    let db = zoo();
    let db = db.db();
    let (animal, dog, object) = (class(db, "Animal"), class(db, "Dog"), class(db, "Object"));
    let (sess, [none, proper, mixed, improper, below, _]) = bounded(db, |vars: &[_; 6]| {
        let other = vars[5];
        vec![
            (0, lower(dog)),
            (1, upper(animal)),
            (1, upper(dog)),
            (2, upper(of(db, "Comparable", &[other]))),
            (2, upper(animal)),
            (3, upper(of(db, "Box", &[other]))),
            (4, upper(other)),
        ]
    });
    for (id, expected) in [
        (none, object),
        (proper, dog),
        (mixed, animal),
        (improper, object),
        (below, object),
    ] {
        assert_eq!(fresh(db, &sess, id), Some(platform(db, expected)), "{id:?}");
    }

    let (empty, _) = TestDb::single_java("");
    let (sess, [a], _) = session(empty.db());
    assert_eq!(fresh(empty.db(), &sess, a), None, "no Object can be read");
}

#[test]
fn a_capture_variable_has_no_fresh_type_variable() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [a, other], [var, other_type]) = session(db);
    sess.mark_captured(
        a,
        CaptureOf {
            owner: class_id(db, "Box"),
            index: 0,
            wildcard: TypeArg::Star,
            declared: None,
            group: None,
        },
    );
    assert_eq!(fresh(db, &sess, a), None);
    sess.push_bound(a, upper(of(db, "Box", &[var])));
    sess.push_bound(other, upper(of(db, "Box", &[var])));
    sess.push_bound(a, upper(of(db, "Box", &[other_type])));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(fresh(db, &sess, a), None);
    assert_eq!(cycle(db, &sess, a), None);
    assert_eq!(cycle(db, &sess, other), None, "a cycle through a capture");
}

#[test]
fn a_recursive_bound_is_read_as_a_wildcard_bounded_by_itself() {
    // `<T extends Box<T>> T make()` makes a `Box<? extends Box<?>>`, and so on
    // for each place the variable can stand in its bound (JLS 4.10.5).
    let db = zoo();
    let db = db.db();
    let object = class(db, "Object");
    type Case<'db> = (
        &'static str,
        fn(&'db dyn Db, Type<'db>) -> Type<'db>,
        Type<'db>,
    );
    let inner = inner_of(db, TypeArg::Covariant(inner_of(db, TypeArg::Star)));
    let of_arrays = extending(
        db,
        "Box",
        array(db, extending(db, "Box", array(db, object))),
    );
    let nested = extending(
        db,
        "Box",
        extending(db, "Crate", extending(db, "Box", any(db, "Crate"))),
    );
    let below = extending(db, "Box", array(db, any(db, "Box")));
    let of_boxes = extending(db, "Box", array(db, extending(db, "Box", below)));
    let cases: [Case<'_>; 8] = [
        (
            "Box<T>",
            |db, t| of(db, "Box", &[t]),
            extending(db, "Box", any(db, "Box")),
        ),
        (
            "Box<? extends T>",
            |db, t| extending(db, "Box", t),
            extending(db, "Box", any(db, "Box")),
        ),
        (
            "Box<? super T>",
            |db, t| generic(db, "Box", &[TypeArg::Contravariant(t)]),
            any(db, "Box"),
        ),
        (
            "Pair<Dog, T>",
            |db, t| of(db, "Pair", &[class(db, "Dog"), t]),
            generic(
                db,
                "Pair",
                &[
                    TypeArg::Invariant(class(db, "Dog")),
                    TypeArg::Covariant(generic(
                        db,
                        "Pair",
                        &[TypeArg::Invariant(class(db, "Dog")), TypeArg::Star],
                    )),
                ],
            ),
        ),
        (
            "Box<Crate<T>>",
            |db, t| of(db, "Box", &[of(db, "Crate", &[t])]),
            nested,
        ),
        (
            "Box<Box<T>[]>",
            |db, t| of(db, "Box", &[array(db, of(db, "Box", &[t]))]),
            of_boxes,
        ),
        (
            "Box<T[]>",
            |db, t| of(db, "Box", &[array(db, t)]),
            of_arrays,
        ),
        (
            "Outer<T>.Inner",
            |db, t| inner_of(db, TypeArg::Invariant(t)),
            inner,
        ),
    ];
    for (label, bound, expected) in cases {
        let (sess, [a]) = bounded(db, |[t]| vec![(0, upper(bound(db, *t)))]);
        assert_eq!(fresh(db, &sess, a), Some(platform(db, expected)), "{label}");
        let info = sess.var(a).expect("declared above");
        match JavaPolicy.resolve(db, &sess, info, StepSet::All) {
            Resolution::Solved(t) => assert_eq!(t, platform(db, expected), "{label}"),
            other => panic!("{label} resolves: {other:?}"),
        }
        assert_eq!(cycle(db, &sess, a), None, "{label} is no cycle of two");
    }
}

#[test]
fn an_array_of_the_variable_has_an_unknown_element_when_object_cannot_be_read() {
    let (mut db, _) = TestDb::single_java("class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let (sess, [a]) = bounded(db, |[t]| vec![(0, upper(of(db, "Box", &[array(db, *t)])))]);
    let unknown = array(db, Type::new_error(db));
    let expected = extending(db, "Box", array(db, extending(db, "Box", unknown)));
    assert_eq!(fresh(db, &sess, a), Some(platform(db, expected)));
}

#[test]
fn every_bound_of_a_recursive_variable_bounds_its_wildcard() {
    // `<T extends Left<T> & Right<T>>`: what an element gives has both types.
    let db = workspace("interface Left<T> {} interface Right<T> {} interface Plain {}");
    let db = db.db();
    let both = |left, right| platform(db, intersection(db, &[left, right]));
    let below = both(any(db, "Left"), any(db, "Right"));
    let expected = both(extending(db, "Left", below), extending(db, "Right", below));
    for order in [["Left", "Right"], ["Right", "Left"]] {
        let (sess, [a]) = bounded(db, |[t]| {
            order.map(|name| (0, upper(of(db, name, &[*t])))).to_vec()
        });
        assert_eq!(fresh(db, &sess, a), Some(expected), "{order:?}");
    }
}

#[test]
fn a_variable_of_the_cycle_that_only_object_bounds_is_an_unbounded_wildcard() {
    let db = zoo();
    let db = db.db();
    for of_second in [None, Some(upper(class(db, "Object")))] {
        let (sess, [a, _]) = bounded(db, |[first, second]| {
            let mut bounds = vec![
                (0, upper(of(db, "Box", &[*second]))),
                (1, lower(of(db, "Box", &[*first]))),
            ];
            bounds.extend(of_second.map(|b| (1, b)));
            bounds
        });
        assert_eq!(
            fresh(db, &sess, a),
            Some(platform(db, any(db, "Box"))),
            "{of_second:?}"
        );
    }
}

/// `<A extends Box<B>, B extends Crate<A>>`, with `extra` beside it.
fn mutual<'db>(
    db: &'db dyn Db,
    extra: &[(usize, Bound<'db>)],
) -> (InferenceSession<'db>, [InferVarId; 2]) {
    bounded(db, |[a, b]| {
        let mut bounds = vec![
            (0, upper(of(db, "Box", &[*b]))),
            (1, upper(of(db, "Crate", &[*a]))),
        ];
        bounds.extend_from_slice(extra);
        bounds
    })
}

#[test]
fn a_cycle_is_instantiated_together_starting_from_the_variable_asked_for() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [a, b]) = mutual(db, &[]);
    let of_a = platform(db, extending(db, "Box", any(db, "Crate")));
    let of_b = platform(db, extending(db, "Crate", any(db, "Box")));
    assert_eq!(cycle(db, &sess, a), Some(vec![(a, of_a), (b, of_b)]));
    assert_eq!(cycle(db, &sess, b), Some(vec![(b, of_b), (a, of_a)]));

    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    assert_eq!(solution(&sess, a), Some(of_a));
    assert_eq!(solution(&sess, b), Some(of_b));
}

#[test]
fn a_cycle_of_three_is_found_through_each_member() {
    let db = zoo();
    let db = db.db();
    let (sess, ids) = bounded(db, |[a, b, c, outside]| {
        vec![
            (0, upper(of(db, "Box", &[*b]))),
            (1, upper(of(db, "Pair", &[*c, *outside]))),
            (2, upper(of(db, "Box", &[*a]))),
        ]
    });
    let found = cycle(db, &sess, ids[0]).expect("a cycle of three");
    let members: Vec<InferVarId> = found.iter().map(|(id, _)| *id).collect();
    assert_eq!(members, ids[..3]);
}

#[test]
fn a_cycle_a_member_of_which_is_bounded_otherwise_is_not_instantiated_together() {
    let db = zoo();
    let db = db.db();
    let object = class(db, "Object");
    for (label, which) in [("itself", 0), ("another", 1)] {
        let below = class(db, "RawBox");
        let (sess, ids) = mutual(db, &[(which, lower(below))]);
        assert_eq!(cycle(db, &sess, ids[0]), None, "a lower bound on {label}");
    }
    let (sess, [a, _]) = bounded(db, |[a, b]| {
        vec![
            (0, upper(of(db, "Box", &[*b]))),
            (1, equal(of(db, "Box", &[*a]))),
            (1, upper(of(db, "Box", &[*a]))),
        ]
    });
    assert_eq!(cycle(db, &sess, a), None, "an equality on another");
    let (sess, [none, chain, _]) = bounded(db, |[_, _, end]| {
        vec![(1, upper(of(db, "Box", &[*end]))), (2, upper(object))]
    });
    assert_eq!(cycle(db, &sess, none), None, "no bound at all");
    assert_eq!(cycle(db, &sess, chain), None, "no way back");
}

#[test]
fn a_solved_variable_closes_no_cycle() {
    let db = zoo();
    let db = db.db();
    let (mut sess, [a, b], [first, second]) = session(db);
    sess.push_bound(b, upper(of(db, "Box", &[first])));
    sess.incorporate(db, &JavaPolicy);
    sess.fix(db, &JavaPolicy, b, of(db, "Box", &[class(db, "Dog")]));
    let bound = of(db, "Crate", &[second]);
    sess.push_bound(a, upper(bound));
    sess.incorporate(db, &JavaPolicy);
    assert_eq!(fresh(db, &sess, a), Some(platform(db, bound)));
    assert_eq!(cycle(db, &sess, a), None);
}

#[test]
fn a_lower_bound_resolves_a_recursive_variable_without_a_fresh_one() {
    let db = zoo();
    let db = db.db();
    let integer = class(db, "Integer");
    let (mut sess, [a]) = bounded(db, |[t]| {
        vec![(0, upper(of(db, "Comparable", &[*t]))), (0, lower(integer))]
    });
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert_eq!(solution(&sess, a), Some(platform(db, integer)));
}

#[test]
fn a_proper_bound_that_contradicts_the_recursive_one_is_retried_as_fresh() {
    // `T := Runner` is no `Comparable<Runner>`, so `T` is a fresh type
    // variable below both (JLS 18.4's second method).
    let db = zoo();
    let db = db.db();
    let runner = class(db, "Runner");
    let (mut sess, [a]) = bounded(db, |[t]| {
        vec![(0, upper(runner)), (0, upper(of(db, "Comparable", &[*t])))]
    });
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    let solved = solution(&sess, a).expect("solved");
    let below = glb_of(db, any(db, "Comparable"), runner);
    assert_eq!(
        solved,
        glb_of(db, extending(db, "Comparable", below), runner)
    );
}

#[test]
fn a_variable_below_a_recursive_one_takes_its_type() {
    // `<A extends B, B extends Box<A>>`.
    let db = zoo();
    let db = db.db();
    for reversed in [false, true] {
        let (mut sess, ids, types) = session::<2>(db);
        let (a, b) = if reversed { (1, 0) } else { (0, 1) };
        sess.push_bound(ids[a], upper(types[b]));
        sess.push_bound(ids[b], upper(of(db, "Box", &[types[a]])));
        sess.solve(db, &JavaPolicy, CompletionMode::Full);
        assert!(!sess.inconsistent, "reversed: {reversed}");
        let expected = platform(db, extending(db, "Box", any(db, "Box")));
        for t in types {
            assert_eq!(sess.substitute(db, t), expected, "reversed: {reversed}");
        }
    }
}

#[test]
fn a_cycle_through_a_variable_bound_waits_for_the_last_step() {
    // `B :> A` in `<A extends B, B extends Box<A>>` is no type from below.
    let db = zoo();
    let db = db.db();
    let (sess, [a, b]) = bounded(db, |[a, b]| {
        vec![(0, upper(*b)), (1, upper(of(db, "Box", &[*a])))]
    });
    let var = sess.var(b).expect("declared above");
    for steps in [StepSet::Eq, StepSet::EqLower] {
        assert!(
            matches!(
                JavaPolicy.resolve(db, &sess, var, steps),
                Resolution::NoBound
            ),
            "{steps:?}"
        );
    }
    match JavaPolicy.resolve(db, &sess, var, StepSet::All) {
        Resolution::Solved(t) => assert_eq!(sess.var_of(db, t), Some(a)),
        other => panic!("`A` stands for it when the two do not hold together: {other:?}"),
    }
    let projection = platform(db, extending(db, "Box", any(db, "Box")));
    let together = cycle(db, &sess, b).expect("a cycle of two");
    assert!(together.iter().all(|(_, t)| *t == projection));
    assert_eq!(together.len(), 2);
}

#[test]
fn a_chain_of_variables_is_no_cycle() {
    // `<A extends B, B extends Animal>`.
    let db = zoo();
    let db = db.db();
    let animal = class(db, "Animal");
    let (mut sess, [a, b]) = bounded(db, |[_, b]| vec![(0, upper(*b)), (1, upper(animal))]);
    assert_eq!(cycle(db, &sess, a), None);
    assert_eq!(cycle(db, &sess, b), None);
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    for id in [a, b] {
        let solved = solution(&sess, id).expect("solved");
        assert_eq!(sess.substitute(db, solved), platform(db, animal));
    }
}

#[test]
fn a_bound_that_shares_its_parts_is_projected_in_linear_time() {
    let db = zoo();
    let db = db.db();
    let shared = |mut t| {
        for _ in 0..28 {
            t = of(db, "Pair", &[t, t]);
        }
        t
    };
    let (sess, [a]) = bounded(db, |[t]| vec![(0, upper(shared(*t)))]);
    let projected = fresh(db, &sess, a).expect("a fresh type variable");
    let mut depth = 0;
    let mut t = projected;
    while let TypeKind::Applied { args, .. } = t.kind(db) {
        let [TypeArg::Covariant(x), TypeArg::Covariant(y)] = **args else {
            break;
        };
        assert_eq!(x, y);
        t = x;
        depth += 1;
    }
    assert_eq!(depth, 28 + 27, "the variable itself is expanded once");
}
