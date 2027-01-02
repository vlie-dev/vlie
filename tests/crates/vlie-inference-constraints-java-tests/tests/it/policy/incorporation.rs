// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incorporation and solving under the Java policy (JLS 18.3, 18.5.2).

use rustc_hash::FxHashSet;
use vlie_inference_constraints::BoundKind::{Lower, Upper};
use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, CompletionMode, Constraint, InferenceSession, Rel,
};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_salsa::Db;
use vlie_type_model::{InferVarFlavour, InferVarId, Type};

use super::{SOURCE, class, equal, lower, of, platform, session, solution, upper, zoo};

/// The bounds `α <: β`, `β <: γ`, `γ = Dog`, `Box<γ> <: δ` and
/// `Dog <: α`, pushed in `order` and incorporated.
fn incorporated<'db>(
    db: &'db dyn Db,
    order: [usize; 5],
) -> (InferenceSession<'db>, [InferVarId; 4]) {
    let (mut sess, ids, [_, b, c, _]) = session(db);
    let dog = class(db, "Dog");
    let initial = [
        (ids[0], upper(b)),
        (ids[1], upper(c)),
        (ids[2], equal(dog)),
        (ids[3], lower(of(db, "Box", &[c]))),
        (ids[0], lower(dog)),
    ];
    for i in order {
        let (id, bound) = initial[i];
        sess.push_bound(id, bound);
    }
    sess.incorporate(db, &JavaPolicy);
    assert!(
        !sess.inconsistent && !sess.unsettled,
        "the bounds are consistent in order {order:?}"
    );
    (sess, ids)
}

#[test]
fn incorporation_gives_one_bound_set_whatever_order_the_bounds_arrive_in() {
    // JLS 18.3 runs to a fixpoint, so the bound set it leaves can't depend on
    // the order its bounds arrived in.
    let db = zoo();
    let db = db.db();
    let bound_sets = |order| {
        let (sess, ids) = incorporated(db, order);
        ids.map(|id| {
            super::bounds_of(&sess, id)
                .into_iter()
                .collect::<FxHashSet<(BoundKind, Type<'_>)>>()
        })
    };
    let forward = bound_sets([0, 1, 2, 3, 4]);
    for order in [[4, 3, 2, 1, 0], [2, 4, 0, 3, 1], [3, 0, 4, 2, 1]] {
        assert_eq!(bound_sets(order), forward, "order {order:?}");
    }
    let (sess, [a, ..]) = incorporated(db, [0, 1, 2, 3, 4]);
    let dog = class(db, "Dog");
    assert!(
        forward[0].contains(&(Upper, dog)),
        "`α <: β <: γ = Dog` gives `α <: Dog`"
    );
    assert!(
        forward[1].contains(&(Lower, sess.var_type(db, a))),
        "`α <: β` is kept on `β`"
    );
    assert!(
        forward[3].contains(&(Lower, of(db, "Box", &[dog]))),
        "`γ = Dog` is substituted into `Box<γ> <: δ`"
    );
}

#[test]
fn the_solutions_of_a_component_make_the_type_that_waits_for_them() {
    // `of(Tuple.of(1, "a"))` is a `Pair<Integer, String>`.
    let db = zoo();
    let db = db.db();
    let (mut sess, [element, first, second], [_, a, b]) = session(db);
    let (integer, string) = (class(db, "Integer"), class(db, "String"));
    sess.push_bound(element, lower(of(db, "Pair", &[a, b])));
    sess.push_bound(first, lower(integer));
    sess.push_bound(second, lower(string));
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    assert_eq!(solution(&sess, first), Some(platform(db, integer)));
    assert_eq!(solution(&sess, second), Some(platform(db, string)));
    assert_eq!(
        solution(&sess, element),
        Some(platform(db, of(db, "Pair", &[integer, string])))
    );
}

#[test]
fn a_variable_above_several_uninformed_ones_is_object_with_them() {
    // `pick(make(), make())` for `<T> T pick(T, T)` and `<U> U make()`.
    let db = zoo();
    let db = db.db();
    let object = platform(db, class(db, "Object"));
    for (result, arguments) in [(0, [1, 2]), (2, [0, 1])] {
        let (mut sess, ids, types) = session::<3>(db);
        for argument in arguments {
            sess.push_bound(ids[argument], upper(types[result]));
        }
        sess.incorporate(db, &JavaPolicy);
        sess.solve(db, &JavaPolicy, CompletionMode::Full);
        assert!(!sess.inconsistent, "the result is variable {result}");
        for t in types {
            assert_eq!(
                sess.substitute(db, t),
                object,
                "the result is variable {result}"
            );
        }
    }
}

#[test]
fn the_late_result_of_a_nested_call_charges_the_bound_of_the_enclosing_one() {
    // `<V extends Box<Dog>> .. bounded(lateT(x -> raw))`: the raw result is
    // converted to the enclosing call's bound, so that call is unchecked.
    let db = zoo();
    let db = db.db();
    let (raw, dog) = (class(db, "Box"), class(db, "Dog"));
    let (mut sess, [v], [v_type]) = session(db);
    let declared = Bound::upper(of(db, "Box", &[dog]), BoundSource::DeclaredBound);
    sess.push_bound(v, declared);
    sess.incorporate(db, &JavaPolicy);

    let compatible = |lhs, rhs| Constraint {
        lhs,
        rhs,
        rel: Rel::Compatible,
        source: SOURCE,
    };
    sess.current_owner = 1;
    let a = sess.new_var(InferVarFlavour::Invocation);
    let t = sess.new_var(InferVarFlavour::Invocation);
    let t_type = sess.var_type(db, t);
    sess.push_bound(a, Bound::equal(dog, BoundSource::Explicit));
    let body = vec![compatible(raw, t_type)];
    sess.add_stuck(db, &JavaPolicy, vec![a], vec![t], body);
    sess.incorporate(db, &JavaPolicy);
    assert!(!sess.is_unchecked(1));

    sess.current_owner = 0;
    assert!(sess.add_constraint(db, &JavaPolicy, compatible(t_type, v_type)));
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert_eq!([0, 1].map(|owner| sess.is_unchecked(owner)), [true, false]);
}
