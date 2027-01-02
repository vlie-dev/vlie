// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much work a session does, and where it gives up.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::{Bound, CompletionMode, InferenceSession};
use vlie_salsa::{Db, TestDb};
use vlie_type_model::InferVarFlavour;

use crate::scripted::{CALL, STEP_LIMIT, Scripted, array, below, class, same, session};

#[test]
fn a_queue_that_does_not_settle_within_the_limit_leaves_the_session_unsettled() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    for (queued, unsettled) in [
        (STEP_LIMIT, false),
        (STEP_LIMIT + 1, true),
        // What is left of the queue is dropped.
        (STEP_LIMIT + 2, true),
    ] {
        let mut sess = InferenceSession::new(ClassViewKey::POOL);
        for _ in 0..queued {
            let id = sess.new_var(InferVarFlavour::Invocation);
            sess.push_bound(id, Bound::lower(t, CALL));
        }
        sess.incorporate(db, &Scripted::default());
        assert_eq!(sess.unsettled, unsettled, "{queued}");
        // An unsettled session has no answer, which isn't a contradiction.
        assert!(!sess.inconsistent && sess.failure.is_none(), "{queued}");
        assert!(!sess.has_pending_work(), "{queued}");
        let held = sess.vars().iter().filter(|v| !v.bounds.is_empty()).count();
        assert_eq!(held, STEP_LIMIT as usize, "{queued}");
    }
}

#[test]
fn each_drain_has_the_whole_limit() {
    let db = TestDb::new();
    let db = db.db();
    let t = class(db, "T");
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    for _ in 0..2 {
        for _ in 0..=STEP_LIMIT / 2 {
            let id = sess.new_var(InferVarFlavour::Invocation);
            sess.push_bound(id, Bound::lower(t, CALL));
        }
        sess.incorporate(db, &Scripted::default());
        assert!(!sess.unsettled);
    }
}

#[test]
fn an_unsettled_session_schedules_resolves_and_checks_nothing() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, [a, b], [ta, tb]) = session(db);
    let policy = Scripted::default();
    let t = class(db, "T");
    sess.push_bound(a, Bound::lower(t, CALL));
    sess.add_stuck(db, &policy, vec![a], vec![b], vec![below(ta, tb)]);
    sess.unsettled = true;
    sess.solve(db, &policy, CompletionMode::Full);
    assert!(policy.resolved.take().is_empty());
    assert!(policy.take_reduced().is_empty());
    assert_eq!(policy.solved_checks.get(), 0);
    assert!(sess.vars().iter().all(|v| v.instantiation.is_none()));
}

/// The reductions a system of `depth` nested calls takes, `build { build { ..
/// } }`, where level `i` gives its result `αi` what level `i + 1` results in
/// and reads `βi = αi[]` from its receiver. In a `related` system each level
/// also passes what it read on to the level inside it.
fn nested_call_reductions(db: &dyn Db, depth: usize, related: bool) -> usize {
    let policy = Scripted::default();
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    let mut var = || {
        let id = sess.new_var(InferVarFlavour::Invocation);
        sess.var_type(db, id)
    };
    let levels: Vec<_> = (0..depth).map(|_| [(); 2].map(|()| var())).collect();
    let value = class(db, "Value");
    for (i, &[result, read]) in levels.iter().enumerate() {
        let inner = levels.get(i + 1).map_or(value, |next| next[0]);
        assert!(sess.add_constraint(db, &policy, below(inner, result)));
        assert!(sess.add_constraint(db, &policy, same(read, array(db, result))));
        if related && let Some(next) = levels.get(i + 1) {
            assert!(sess.add_constraint(db, &policy, same(next[1], read)));
        }
    }
    sess.solve(db, &policy, CompletionMode::Full);
    assert!(!sess.inconsistent && !sess.unsettled);
    for [result, read] in levels {
        let of = |t| sess.substitute(db, t);
        assert_eq!((of(result), of(read)), (value, array(db, value)));
    }
    policy.take_reduced().len()
}

/// Twice the nesting may take eight times the reductions, as each variable is
/// related to each other one through each one between them, and not the square
/// of them, as re-deriving the inner calls for each outer one would.
#[test]
fn nested_calls_take_polynomially_many_reductions() {
    let db = TestDb::new();
    for related in [false, true] {
        let [small, large] = [6, 12].map(|n| nested_call_reductions(db.db(), n, related));
        assert!(small > 0);
        assert!(
            large <= 8 * small,
            "related: {related}, six levels: {small}, twelve levels: {large}"
        );
    }
}
