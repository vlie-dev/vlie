// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Return capture bounds: simultaneous owner substitution and target failures.

use vlie_inference_constraints::{Bound, BoundSource, CaptureOf, CompletionMode, Constraint, Rel};
use vlie_inference_constraints_java::{JavaPolicy, capture_return_bound};
use vlie_type_model::{TypeArg, TypeKind};

use super::{class, class_id, generic, member_of, of, of_kind, platform, session, workspace};

#[test]
fn a_dependent_return_capture_constrains_its_sibling_parameter() {
    let fixture = workspace("interface View<T> {} class C<A, B extends A> implements View<B> {}");
    let db = fixture.db();
    let (mut sess, [a], [ta]) = session(db);
    let ret = generic(db, "C", &[TypeArg::Invariant(ta), TypeArg::Star]);
    let captured = capture_return_bound(db, &mut sess, ret);
    let number = class(db, "Number");
    let target = generic(db, "View", &[TypeArg::Covariant(number)]);
    assert!(sess.add_constraint(
        db,
        &JavaPolicy,
        Constraint {
            lhs: captured,
            rhs: target,
            rel: Rel::Compatible,
            source: BoundSource::ExpectedType
        }
    ));
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    assert_eq!(
        sess.var(a).unwrap().instantiation,
        Some(platform(db, number))
    );
    let TypeKind::Applied { args, .. } = captured.kind(db) else {
        panic!("a captured result")
    };
    let captured = sess.substitute(db, args[1].inner().unwrap());
    assert_eq!(
        captured
            .captured_upper(db)
            .map(|bound| bound.with_nullability_stripped(db)),
        Some(number.with_nullability_stripped(db))
    );
}

#[test]
fn a_return_capture_substitutes_its_enclosing_owner_parameter() {
    let fixture = workspace(
        "interface View<T> {} class Outer<A> { class Inner<B extends A> implements View<B> {} }",
    );
    let db = fixture.db();
    let (mut sess, [a], [ta]) = session(db);
    let TypeKind::Applied { base, .. } = member_of(db, "Outer", "Inner") else {
        unreachable!()
    };
    let ret = of_kind(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([TypeArg::Star]),
            outer: Some(of(db, "Outer", &[ta])),
        },
    );
    let captured = capture_return_bound(db, &mut sess, ret);
    let number = class(db, "Number");
    let target = generic(db, "View", &[TypeArg::Covariant(number)]);
    assert!(sess.add_constraint(
        db,
        &JavaPolicy,
        Constraint {
            lhs: captured,
            rhs: target,
            rel: Rel::Compatible,
            source: BoundSource::ExpectedType
        }
    ));
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    assert_eq!(
        sess.var(a).unwrap().instantiation,
        Some(platform(db, number))
    );
}

#[test]
fn recursive_return_captures_keep_their_group_finite() {
    let fixture = workspace("class C<A, B extends Comparable<D>, D extends Comparable<B>> {}");
    let db = fixture.db();
    let (mut sess, [], []) = session::<0>(db);
    let ret = generic(
        db,
        "C",
        &[
            TypeArg::Invariant(class(db, "String")),
            TypeArg::Star,
            TypeArg::Star,
        ],
    );
    let captured = capture_return_bound(db, &mut sess, ret);
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent && !sess.unsettled && !sess.capture_failed);
    let captured = sess.substitute(db, captured);
    let TypeKind::Applied { args, .. } = captured.kind(db) else {
        panic!("a captured result")
    };
    let left = args[1].inner().unwrap();
    let right = args[2].inner().unwrap();
    assert!(!left.has_infer_var(db) && !right.has_infer_var(db));
    for (capture, sibling) in [(left, right), (right, left)] {
        let upper = capture.captured_upper(db).unwrap();
        let TypeKind::Applied { args, .. } = upper.kind(db) else {
            panic!("Comparable of sibling")
        };
        assert_eq!(args[0].inner().unwrap().kind(db), sibling.kind(db));
    }
}

#[test]
fn mixed_return_capture_bounds_keep_the_generic_and_rigid_parts() {
    let fixture =
        workspace("class C<A, B extends Comparable<A> & Runnable> {} interface Runnable {}");
    let db = fixture.db();
    let (mut sess, [a], [ta]) = session(db);
    let ret = generic(db, "C", &[TypeArg::Invariant(ta), TypeArg::Star]);
    let captured = capture_return_bound(db, &mut sess, ret);
    let target = generic(
        db,
        "C",
        &[
            TypeArg::Star,
            TypeArg::Covariant(of(db, "Comparable", &[class(db, "String")])),
        ],
    );
    assert!(sess.add_constraint(
        db,
        &JavaPolicy,
        Constraint {
            lhs: captured,
            rhs: target,
            rel: Rel::Compatible,
            source: BoundSource::ExpectedType
        }
    ));
    sess.solve(db, &JavaPolicy, CompletionMode::Full);
    assert!(!sess.inconsistent);
    assert_eq!(
        sess.var(a).unwrap().instantiation,
        Some(platform(db, class(db, "String")))
    );
    let TypeKind::Applied { args, .. } = captured.kind(db) else {
        panic!("a captured result")
    };
    let upper = sess
        .substitute(db, args[1].inner().unwrap())
        .captured_upper(db)
        .unwrap();
    let TypeKind::Intersection(parts) = upper.kind(db) else {
        panic!("two capture bounds")
    };
    assert_eq!(parts.len(), 2);
}

#[test]
fn incompatible_capture_upper_bounds_are_target_failures_in_both_orders() {
    let fixture = workspace(
        "class Animal {} class Dog extends Animal {} class Cat extends Animal {} class C<A extends Dog> {}",
    );
    let db = fixture.db();
    let dog = class(db, "Dog");
    let cat = class(db, "Cat");
    for ordered in [true, false] {
        let (mut sess, [id], _) = session(db);
        sess.mark_captured(
            id,
            CaptureOf {
                owner: class_id(db, "C"),
                index: 0,
                wildcard: TypeArg::Star,
                declared: Some(dog),
                group: None,
            },
        );
        let mut bounds = [
            Bound::upper(dog, BoundSource::DeclaredBound),
            Bound::upper(cat, BoundSource::ExpectedType),
        ];
        if !ordered {
            bounds.reverse();
        }
        for bound in bounds {
            sess.push_bound(id, bound);
        }
        sess.incorporate(db, &JavaPolicy);
        assert!(sess.inconsistent && sess.capture_failed);
    }
}

#[test]
fn return_capture_rechecks_its_target_after_wildcard_fixation() {
    let fixture = workspace("interface Dog {} interface Cat {} class C<B extends Dog> {}");
    let db = fixture.db();
    let object = class(db, "Object");
    let dog = class(db, "Dog");
    let cat = class(db, "Cat");
    for (target, holds) in [(dog, true), (cat, false)] {
        for fix_first in [true, false] {
            let (mut sess, [id], [var]) = session(db);
            let ret = generic(db, "C", &[TypeArg::Covariant(var)]);
            let captured = capture_return_bound(db, &mut sess, ret);
            if fix_first {
                sess.fix(db, &JavaPolicy, id, object);
            }
            let target = generic(db, "C", &[TypeArg::Covariant(target)]);
            assert!(sess.add_constraint(
                db,
                &JavaPolicy,
                Constraint {
                    lhs: captured,
                    rhs: target,
                    rel: Rel::Compatible,
                    source: BoundSource::ExpectedType,
                }
            ));
            sess.incorporate(db, &JavaPolicy);
            if !fix_first {
                assert!(!sess.inconsistent);
                sess.fix(db, &JavaPolicy, id, object);
            }
            assert_eq!(
                sess.inconsistent, !holds,
                "fix first: {fix_first}, {target:?}"
            );
            assert_eq!(sess.capture_failed, !holds);
        }
    }
}

#[test]
fn return_capture_rechecks_its_target_after_declared_bound_fixation() {
    let fixture = workspace("interface Right {} interface Left {} class Pair<A, B extends A> {}");
    let db = fixture.db();
    let object = class(db, "Object");
    let right = class(db, "Right");
    let left = class(db, "Left");
    for (target, holds) in [(right, true), (left, false)] {
        for fix_first in [true, false] {
            let (mut sess, [id], [var]) = session(db);
            let ret = generic(
                db,
                "Pair",
                &[TypeArg::Invariant(var), TypeArg::Covariant(right)],
            );
            let captured = capture_return_bound(db, &mut sess, ret);
            if fix_first {
                sess.fix(db, &JavaPolicy, id, object);
            }
            let target = generic(
                db,
                "Pair",
                &[TypeArg::Invariant(object), TypeArg::Covariant(target)],
            );
            assert!(sess.add_constraint(
                db,
                &JavaPolicy,
                Constraint {
                    lhs: captured,
                    rhs: target,
                    rel: Rel::Compatible,
                    source: BoundSource::ExpectedType,
                }
            ));
            sess.solve(db, &JavaPolicy, CompletionMode::Full);
            assert_eq!(
                sess.inconsistent, !holds,
                "fix first: {fix_first}, {target:?}"
            );
            assert_eq!(sess.capture_failed, !holds);
        }
    }
}
