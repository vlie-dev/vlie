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

#[test]
fn close_preserves_infer_var_nullability_and_traverses_flexible_and_alias() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let mut sess = InferenceSession::new(captures.view);
    let alpha = sess.new_var(vlie_types::InferVarFlavour::Invocation);
    let box_ty = captures.applied("Box", []);
    sess.fix(db, &super::JavaPolicy, alpha, box_ty);

    let alpha_nullable = Type::new(
        db,
        TypeKind::InferVar {
            id: alpha,
            flavour: vlie_types::InferVarFlavour::Invocation,
        },
        Nullability::Nullable,
    );
    let kept = Kept {
        object: crate::walk::entry::object_type(db, captures.view),
        captures: &[],
        expressions: true,
        all: false,
    };
    let closed_nullable = close(db, &sess, &kept, alpha_nullable, &mut Closing::default());
    assert_eq!(closed_nullable.nullability(db), Nullability::Nullable);

    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: sess.var_type(db, alpha),
            upper: alpha_nullable,
        },
        Nullability::Unknown,
    );
    let closed_flex = close(db, &sess, &kept, flex, &mut Closing::default());
    assert!(!closed_flex.has_infer_var(db));

    let alias_id = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("", &["MyAlias"]),
    );
    let alias = Type::new(
        db,
        TypeKind::Alias {
            alias_id,
            expansion: sess.var_type(db, alpha),
        },
        Nullability::NotNull,
    );
    let closed_alias = close(db, &sess, &kept, alias, &mut Closing::default());
    assert!(!closed_alias.has_infer_var(db));

    // Shared depth-28 DAG inside an `InferVar` instantiation closes iteratively
    // in linear time without exponential blowup or stack overflow.
    let pair_id = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("", &["Pair"]),
    );
    let mut dag = sess.var_type(db, alpha);
    for _ in 0..28 {
        dag = Type::new(
            db,
            TypeKind::Applied {
                base: pair_id,
                args: Box::new([TypeArg::Invariant(dag), TypeArg::Invariant(dag)]),
                outer: None,
            },
            Nullability::NotNull,
        );
    }
    let beta = sess.new_var(vlie_types::InferVarFlavour::Invocation);
    sess.fix(db, &super::JavaPolicy, beta, dag);
    let closed_dag = close(
        db,
        &sess,
        &kept,
        sess.var_type(db, beta),
        &mut Closing::default(),
    );
    assert!(!closed_dag.has_infer_var(db));
    assert!(super::is_denotable(
        db,
        &sess,
        sess.var_type(db, beta),
        &mut Vec::new()
    ));
}
