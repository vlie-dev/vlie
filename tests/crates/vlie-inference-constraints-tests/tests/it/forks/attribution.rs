// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a system fails for when no branch of a fork point holds.

use vlie_inference_constraints::{Bound, BoundSource, CompletionMode, KotlinCompletionMode, Rel};
use vlie_salsa::TestDb;

use super::{FULL, fork};
use crate::scripted::{CALL, Scripted, Seen, array, below, class, related, same, seen, session};

const DECLARED: BoundSource = BoundSource::DeclaredBound;
const PARTIAL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Partial);

/// A violated declared bound is reported against the type parameter only when
/// it is what rules every branch out; any other failure is the call's.
#[test]
fn the_calls_own_failure_is_reported_before_a_declared_bounds() {
    let db = TestDb::new();
    let db = db.db();
    let [limit, lower, x, p, q] = ["Limit", "Lower", "X", "P", "Q"].map(|n| class(db, n));
    let (_, _, [ta, tb]) = session::<2>(db);
    let call = BoundSource::Argument(4);
    // `α <: Limit` is declared, and the call gives `Lower <: β`.
    let of_declared = |t| (related(ta, Rel::Equal, t, call), t);
    let declared_failure = |t| {
        (
            t,
            Rel::SubtypeUnchecked,
            limit,
            BoundSource::IncorporatedFromDeclaredBound,
        )
    };
    let of_call = |t| (related(tb, Rel::Equal, t, call), t);
    let call_failure = |t| (lower, Rel::SubtypeUnchecked, t, BoundSource::Incorporated);
    let itself = related(p, Rel::Subtype, q, call);
    let cases: [(&str, Vec<_>, Seen<'_>); 5] = [
        (
            "declared bounds alone",
            vec![of_declared(p).0, of_declared(q).0],
            declared_failure(p),
        ),
        (
            "the call alone",
            vec![of_call(p).0, of_call(q).0],
            call_failure(p),
        ),
        (
            "a declared bound first",
            vec![of_declared(p).0, of_call(q).0, of_call(p).0],
            call_failure(q),
        ),
        (
            "a declared bound last",
            vec![of_call(q).0, of_declared(p).0],
            call_failure(q),
        ),
        (
            "a branch that fails itself",
            vec![of_declared(p).0, itself],
            seen(itself),
        ),
    ];
    for (case, branches, expected) in cases {
        for mode in [FULL, PARTIAL] {
            let (mut sess, [a, b], _) = session(db);
            let mut policy = Scripted::default();
            sess.push_bound(a, Bound::upper(limit, DECLARED));
            sess.push_bound(b, Bound::lower(lower, CALL));
            fork(
                &mut sess,
                db,
                &mut policy,
                (x, array(db, ta)),
                branches.clone(),
            );
            sess.solve(db, &policy, mode);
            assert!(sess.inconsistent, "{case} in {mode:?}");
            assert_eq!(sess.failure.map(seen), Some(expected), "{case} in {mode:?}");
        }
    }
}

#[test]
fn a_fork_without_a_branch_fails_for_what_forked() {
    let db = TestDb::new();
    let db = db.db();
    let x = class(db, "X");
    for source in [DECLARED, BoundSource::Argument(2)] {
        let (mut sess, _, [ta]) = session(db);
        let origin = related(x, Rel::Subtype, array(db, ta), source);
        let policy = Scripted {
            forks: vec![(origin.lhs, origin.rhs, vec![])],
            ..Scripted::default()
        };
        assert!(sess.add_constraint(db, &policy, origin));
        sess.solve(db, &policy, FULL);
        assert!(sess.inconsistent);
        assert_eq!(sess.failure.map(seen), Some(seen(origin)), "{source:?}");
    }
}

/// The failure of a later fork point of a component is the earlier branch's
/// too, and it counts as a declared bound's by the same rule.
#[test]
fn a_branch_that_rules_another_fork_out_fails_for_that_forks_reason() {
    let db = TestDb::new();
    let db = db.db();
    let [limit, t, x, y] = ["Limit", "T", "X", "Y"].map(|n| class(db, n));
    let call = BoundSource::Argument(4);
    let (_, _, [ta]) = session::<1>(db);
    let declared = related(ta, Rel::Equal, t, call);
    let own = related(x, Rel::Equal, t, call);
    let declared_failure = (
        t,
        Rel::SubtypeUnchecked,
        limit,
        BoundSource::IncorporatedFromDeclaredBound,
    );
    for (case, second, expected) in [
        ("a declared bound", vec![declared], declared_failure),
        ("the call", vec![declared, own], seen(own)),
    ] {
        let (mut sess, [a], _) = session(db);
        let mut policy = Scripted::default();
        sess.push_bound(a, Bound::upper(limit, DECLARED));
        // The first fork's branches both hold on their own.
        let first = vec![below(ta, x), below(ta, y)];
        fork(&mut sess, db, &mut policy, (x, array(db, ta)), first);
        fork(&mut sess, db, &mut policy, (y, array(db, ta)), second);
        sess.solve(db, &policy, FULL);
        assert!(sess.inconsistent, "{case}");
        assert_eq!(sess.failure.map(seen), Some(expected), "{case}");
    }
}

#[test]
fn a_system_that_failed_before_keeps_its_failure_and_its_forks() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t, x] = ["S", "T", "X"].map(|n| class(db, n));
    for mode in [FULL, PARTIAL] {
        let (mut sess, _, [ta]) = session(db);
        let mut policy = Scripted::default();
        fork(
            &mut sess,
            db,
            &mut policy,
            (x, array(db, ta)),
            vec![same(ta, t)],
        );
        let failed = below(s, t);
        assert!(!sess.add_constraint(db, &policy, failed));
        policy.take_reduced();
        sess.solve(db, &policy, mode);
        assert_eq!(sess.failure.map(seen), Some(seen(failed)), "{mode:?}");
        assert!(policy.take_reduced().is_empty(), "{mode:?}");
        assert!(sess.has_pending_work(), "{mode:?}");
    }
}
