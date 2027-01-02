// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A constraint with a bare variable on a side records a bound on it.

use vlie_inference_constraints::constraints::reduce_var_bound;
use vlie_inference_constraints::{Bound, BoundKind, Constraint, Reduced, Rel};

use super::{SOURCE, int, open_variable, plain, with, workspace};

#[test]
fn a_bare_variable_takes_the_other_side_as_its_bound() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let id = sess.var_of(db, alpha).expect("the open variable");
    let string = plain(db, "java.lang.String");
    for (lhs, rel, rhs, kind) in [
        (alpha, Rel::Subtype, string, BoundKind::Upper),
        (alpha, Rel::SubtypeUnchecked, string, BoundKind::Upper),
        (alpha, Rel::Compatible, string, BoundKind::Upper),
        (alpha, Rel::Equal, string, BoundKind::Equal),
        (string, Rel::Subtype, alpha, BoundKind::Lower),
        (string, Rel::SubtypeUnchecked, alpha, BoundKind::Lower),
        (string, Rel::Compatible, alpha, BoundKind::Lower),
        (string, Rel::Equal, alpha, BoundKind::Equal),
    ] {
        let mut out = Reduced::default();
        let c = Constraint {
            lhs,
            rhs,
            rel,
            source: SOURCE,
        };
        assert!(
            reduce_var_bound(db, &sess, c, &mut out),
            "{kind:?} by {rel:?}"
        );
        let bound = Bound {
            kind,
            ty: string,
            source: SOURCE,
        };
        assert_eq!(out.bounds.as_slice(), [(id, bound)], "{kind:?} by {rel:?}");
    }
}

#[test]
fn two_variables_bound_the_left_one() {
    // `α <: β` is `α`'s upper bound; incorporation keeps it on `β` too.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (mut sess, alpha) = open_variable(db);
    let other = sess.new_var(vlie_type_model::InferVarFlavour::Invocation);
    let beta = sess.var_type(db, other);
    let id = sess.var_of(db, alpha).expect("the open variable");
    let mut out = Reduced::default();
    let c = Constraint {
        lhs: alpha,
        rhs: beta,
        rel: Rel::Subtype,
        source: SOURCE,
    };
    assert!(reduce_var_bound(db, &sess, c, &mut out));
    assert_eq!(out.bounds.as_slice(), [(id, Bound::upper(beta, SOURCE))]);
}

#[test]
fn a_variable_inside_a_type_records_no_bound() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (boxed, number) = (with(db, "p.Box", alpha), int(db));
    for (lhs, rhs) in [(boxed, number), (number, boxed)] {
        let mut out = Reduced::default();
        let c = Constraint {
            lhs,
            rhs,
            rel: Rel::Equal,
            source: SOURCE,
        };
        assert!(!reduce_var_bound(db, &sess, c, &mut out));
        assert!(out.bounds.is_empty());
    }
}
