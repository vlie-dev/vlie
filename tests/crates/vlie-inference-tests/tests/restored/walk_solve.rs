// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/solve/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability};

use crate::infer_compat::capture_fixtures::{MutualCaptures, mutual_db};
use crate::infer_compat::walk::solve::*;

/// `t` closed with the captures `kept` staying themselves.
fn closed<'db>(
    db: &'db dyn vlie_salsa::Db,
    captures: &MutualCaptures<'db>,
    kept: &[Type<'db>],
    t: Type<'db>,
) -> Type<'db> {
    let kept = Kept {
        object: crate::infer_compat::walk::entry::object_type(db, captures.view),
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
    let owner =
        vlie_declaration_index::resolve_type_id_from(db, file.file_id(db), "", "Box").expect("Box");
    let ph = Type::capture_self_placeholder(db, owner, 0);
    let array = |elem| Type::new(db, TypeKind::Array(elem), Nullability::Unknown);
    let object = crate::infer_compat::walk::entry::object_type(db, captures.view);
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
        let capture = Type::capture_group(
            db,
            owner,
            CaptureSite::Receiver,
            &group,
            Nullability::Unknown,
        )[0];
        assert_eq!(
            closed(db, &captures, &[], capture),
            captures.applied("Box", [projected]),
            "{bound:?}"
        );
    }
}

#[test]
fn close_preserves_infer_var_nullability_and_traverses_flexible() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let mut sess = InferenceSession::new(captures.view);
    let alpha = sess.new_var(vlie_type_model::InferVarFlavour::Invocation);
    let box_ty = captures.applied("Box", []);
    sess.fix(
        db,
        &crate::infer_compat::walk::solve::JavaPolicy,
        alpha,
        box_ty,
    );

    let alpha_nullable = Type::new(
        db,
        TypeKind::InferVar {
            id: alpha,
            flavour: vlie_type_model::InferVarFlavour::Invocation,
        },
        Nullability::Nullable,
    );
    let kept = Kept {
        object: crate::infer_compat::walk::entry::object_type(db, captures.view),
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
    let beta = sess.new_var(vlie_type_model::InferVarFlavour::Invocation);
    sess.fix(db, &crate::infer_compat::walk::solve::JavaPolicy, beta, dag);
    let closed_dag = close(
        db,
        &sess,
        &kept,
        sess.var_type(db, beta),
        &mut Closing::default(),
    );
    assert!(!closed_dag.has_infer_var(db));
    assert!(crate::infer_compat::walk::solve::is_denotable(
        db,
        &sess,
        sess.var_type(db, beta)
    ));
}

#[test]
fn close_preserves_nullability_on_nullable_capture() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Receiver);
    let box_id =
        vlie_declaration_index::resolve_type_id_from(db, file.file_id(db), "", "Box").expect("Box");
    let box_ty = captures.applied("Box", []);
    let cap_nullable = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: box_ty,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::Nullable,
    );
    let closed_ty = closed(db, &captures, &[], cap_nullable);
    assert_eq!(
        closed_ty.nullability(db),
        Nullability::Nullable,
        "closing a nullable capture CAP? must preserve Nullable"
    );
}

#[test]
fn as_function_type_matches_plain_function_against_extension_sam() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class A
         class B
         class C
         fun interface ExtSam<X, Y, Z> {
             fun X.apply(y: Y): Z
         }
         fun test() {}",
    );
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, sf)
        .last()
        .copied()
        .expect("test function");
    let bwsm = vlie_hir_queries::function_body(db, func);
    let fim = vlie_name_resolution::import_map::file_import_map(db, sf);
    let ctx = InferenceContext::new(db, func, bwsm, fim);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let a = Type::new(
        db,
        TypeKind::Applied {
            base: lookup("A"),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let b = Type::new(
        db,
        TypeKind::Applied {
            base: lookup("B"),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let c = Type::new(
        db,
        TypeKind::Applied {
            base: lookup("C"),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let ext_sam = Type::new(
        db,
        TypeKind::Applied {
            base: lookup("ExtSam"),
            args: Box::new([
                TypeArg::Invariant(a),
                TypeArg::Invariant(b),
                TypeArg::Invariant(c),
            ]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let plain_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([a, b]),
            ret: c,
            suspend: false,
        },
        Nullability::NotNull,
    );

    let converted = crate::infer_compat::walk::solve::as_function_type(&ctx, ext_sam, plain_fn);
    assert!(
        matches!(
            converted.kind(db),
            TypeKind::Function {
                receiver: Some(r),
                params,
                ret,
                ..
            } if *r == a && params.as_ref() == [b] && *ret == c
        ),
        "expected ExtSam<A, B, C> to convert to A.(B) -> C against (A, B) -> C, got {converted:?}"
    );
}
