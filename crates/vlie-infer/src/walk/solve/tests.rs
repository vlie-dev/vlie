// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_types::{CaptureBounds, CaptureSite, Nullability};

use super::*;
use crate::capture_fixtures::{MutualCaptures, mutual_db};

/// `t` closed with the captures `kept` staying themselves.
fn closed<'db>(
    db: &'db dyn vlie_salsa::Db,
    captures: &MutualCaptures<'db>,
    kept: &[Type<'db>],
    t: Type<'db>,
) -> Type<'db> {
    let kept = Kept {
        object: crate::walk::entry::object_type(db, captures.view),
        captures: kept,
        expressions: false,
        all: false,
    };
    let sess = InferenceSession::new(captures.view);
    close(db, &sess, &kept, t, &mut Closing::default())
}

#[test]
fn closing_a_capture_keeps_the_sibling_the_target_keeps() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let (s, p) = (captures.s, captures.p);
    let boxed = captures.applied("Box", [TypeArg::Invariant(s)]);
    // `S` closes to `Shape<S, P>`, where `S` leads back to itself and `P` is
    // the very capture the target names.
    assert_eq!(
        closed(db, &captures, &[p], boxed),
        captures.applied(
            "Box",
            [TypeArg::Covariant(captures.applied(
                "Shape",
                [TypeArg::Star, TypeArg::Invariant(p)]
            ))]
        )
    );
    assert_eq!(closed(db, &captures, &[s, p], boxed), boxed);
}

#[test]
fn closing_a_cycle_of_captures_leaves_none_of_them() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let para = captures.applied("Para", [TypeArg::Star, TypeArg::Star]);
    assert_eq!(
        closed(db, &captures, &[], captures.s),
        captures.applied("Shape", [TypeArg::Star, TypeArg::Covariant(para)])
    );
}

#[test]
fn closing_a_capture_projects_each_position_that_leads_back_to_it() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let owner = vlie_def::resolve_type_id_from(db, file.file_id(db), "", "Box").expect("Box");
    let ph = Type::capture_self_placeholder(db, owner, 0);
    let array = |elem| Type::new(db, TypeKind::Array(elem), Nullability::Unknown);
    let object = crate::walk::entry::object_type(db, captures.view);
    let cases = [
        (TypeArg::Contravariant(ph), TypeArg::Star),
        (TypeArg::Contravariant(array(ph)), TypeArg::Star),
        (TypeArg::Covariant(ph), TypeArg::Star),
        (
            TypeArg::Covariant(array(ph)),
            TypeArg::Covariant(array(object)),
        ),
    ];
    for (bound, projected) in cases {
        let group = [CaptureBounds {
            index: 0,
            upper: captures.applied("Box", [bound.clone()]),
            lower: None,
        }];
        let capture = Type::capture_group(db, owner, CaptureSite::Receiver, &group)[0];
        assert_eq!(
            closed(db, &captures, &[], capture),
            captures.applied("Box", [projected]),
            "{bound:?}"
        );
    }
}
