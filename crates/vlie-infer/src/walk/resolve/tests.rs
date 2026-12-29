// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::capture_fixtures::{MutualCaptures, mutual_db};

#[test]
fn projecting_mutually_bounded_captures_meets_each_once() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let view = captures.view;
    let para = captures.applied("Para", [TypeArg::Star, TypeArg::Star]);
    let shape = captures.applied("Shape", [TypeArg::Star, TypeArg::Covariant(para)]);
    assert_eq!(upward_projection(db, view, captures.s), shape);
    assert_eq!(
        upward_projection(
            db,
            view,
            captures.applied("Box", [TypeArg::Invariant(captures.s)])
        ),
        captures.applied("Box", [TypeArg::Covariant(shape)])
    );
}

#[test]
fn projecting_an_invocations_captures_keeps_an_expressions_whole_group() {
    let (db, file) = mutual_db();
    let db = db.db();
    let kept = MutualCaptures::at(db, file, CaptureSite::Expression(0));
    let boxed = kept.applied("Box", [TypeArg::Invariant(kept.s)]);
    assert_eq!(project_invocation_captures(db, kept.view, boxed), boxed);
    let local = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let show = kept.applied(
        "Show",
        [TypeArg::Invariant(kept.s), TypeArg::Invariant(local.p)],
    );
    let shape = kept.applied("Shape", [TypeArg::Star, TypeArg::Star]);
    let para = kept.applied("Para", [TypeArg::Covariant(shape), TypeArg::Star]);
    assert_eq!(
        project_invocation_captures(db, kept.view, show),
        kept.applied(
            "Show",
            [TypeArg::Invariant(kept.s), TypeArg::Covariant(para)]
        )
    );
}
