// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A session gives way to a cancelled revision before it does more work.

use std::panic::AssertUnwindSafe;

use vlie_inference_constraints::{Bound, CompletionMode};
use vlie_salsa::{Db, TestDb};

use crate::scripted::{CALL, Scripted, class, session};

/// Runs `work` in a cancelled revision, which must stop it.
fn stopped(db: &dyn Db, work: impl FnOnce()) {
    salsa::Database::cancellation_token(db).cancel();
    let run = salsa::Cancelled::catch(AssertUnwindSafe(work));
    assert!(matches!(run, Err(salsa::Cancelled::Local)), "{run:?}");
}

#[test]
fn a_cancelled_revision_unwinds_incorporation() {
    let db = TestDb::new();
    let db = db.db();
    let [s, t] = ["S", "T"].map(|n| class(db, n));
    let (mut sess, [a], _) = session(db);
    let policy = Scripted::default();
    sess.push_bound(a, Bound::lower(s, CALL));
    sess.incorporate(db, &policy);
    sess.push_bound(a, Bound::upper(t, CALL));
    stopped(db, || sess.incorporate(db, &policy));
    assert!(policy.take_reduced().is_empty());
}

#[test]
fn a_cancelled_revision_unwinds_a_solve_with_nothing_to_incorporate() {
    let db = TestDb::new();
    let db = db.db();
    let (mut sess, _, _) = session::<1>(db);
    let policy = Scripted::default();
    stopped(db, || sess.solve(db, &policy, CompletionMode::Full));
    assert!(policy.resolved.take().is_empty());
}
