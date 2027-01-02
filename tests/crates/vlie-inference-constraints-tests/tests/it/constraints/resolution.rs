// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the two policies resolve a variable with: its proper bounds, their
//! least upper bound, and the capture a wildcard stands for (JLS 5.1.10,
//! 18.4).

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::constraints::{
    captured_type, has_unreadable_bounds, preferring_proper, resolve_lower_lub,
};
use vlie_inference_constraints::{Bound, CaptureOf, InferenceSession};
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_type_model::Nullability::{self, Unknown};
use vlie_type_model::{CaptureSite, InferVarFlavour, InferVarId, Type, TypeArg, TypeKind};

use super::{
    Recorder, SOURCE, class, intersection, non_null, open_variable, param, plain, with, workspace,
};

#[test]
fn only_a_type_variable_of_an_unreadable_declaration_has_unreadable_bounds() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let gone = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Gone"]));
    let missing = TypeKind::Applied {
        base: gone,
        args: Box::default(),
        outer: None,
    };
    for (ty, expected) in [
        (
            non_null(
                db,
                TypeKind::TypeParam {
                    owner: gone,
                    index: 0,
                },
            ),
            true,
        ),
        (param(db, "p.Box", 0), false),
        (non_null(db, missing), false),
        (plain(db, "java.lang.String"), false),
    ] {
        assert_eq!(has_unreadable_bounds(db, ty), expected, "{ty:?}");
    }
}

#[test]
fn proper_bounds_are_preferred_and_error_bounds_never_taken() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let [string, number] = ["String", "Number"].map(|n| plain(db, &format!("java.lang.{n}")));
    let (error, boxed) = (Type::new_error(db), with(db, "p.Box", alpha));
    for (case, types, expected) in [
        (
            "proper beside open",
            vec![alpha, string, boxed, number],
            vec![string, number],
        ),
        ("open alone", vec![alpha, error, boxed], vec![alpha, boxed]),
        ("error beside proper", vec![error, number], vec![number]),
        ("error alone", vec![error], vec![]),
        ("none", vec![], vec![]),
    ] {
        let bounds: Vec<Bound> = types.iter().map(|t| Bound::lower(*t, SOURCE)).collect();
        assert_eq!(preferring_proper(db, &sess, &bounds), expected, "{case}");
    }
}

#[test]
fn a_bound_is_proper_once_its_variable_is_fixed() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (mut sess, alpha) = open_variable(db);
    let id = sess.var_of(db, alpha).expect("the open variable");
    let string = plain(db, "java.lang.String");
    let bounds = [
        Bound::upper(with(db, "p.Box", alpha), SOURCE),
        Bound::upper(string, SOURCE),
    ];
    assert_eq!(preferring_proper(db, &sess, &bounds), [string]);
    sess.fix(db, &Recorder::default(), id, string);
    assert_eq!(
        preferring_proper(db, &sess, &bounds),
        [bounds[0].ty, string]
    );
}

#[test]
fn lower_bounds_resolve_to_their_common_superclass() {
    let source = "package q; public class A {} class B extends A {} class C extends A {}";
    let db = workspace(&[source], &[]);
    let db = db.db();
    let [a, b, c] = ["q.A", "q.B", "q.C"].map(|name| plain(db, name));
    for (lowers, expected) in [(vec![b, c], a), (vec![b, a], a), (vec![b], b)] {
        let lub = resolve_lower_lub(db, ClassViewKey::POOL, &lowers);
        assert_eq!(lub.kind(db), expected.kind(db), "{lowers:?}");
    }
}

#[test]
fn a_type_variable_in_lower_bounds_is_not_its_neighbor() {
    // `Box<T>` and `Box<String>` share no parameterization: `T` is a type of
    // its own, not one that could be `String`.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (t, string) = (param(db, "p.Sub", 0), plain(db, "java.lang.String"));
    let (of_t, of_string) = (with(db, "p.Box", t), with(db, "p.Box", string));
    let lub = resolve_lower_lub(db, ClassViewKey::POOL, &[of_t, of_string]);
    let TypeKind::Applied { base, args, .. } = lub.kind(db) else {
        panic!("{lub:?}");
    };
    assert_eq!(*base, class(db, "p.Box"));
    assert!(!matches!(args[0], TypeArg::Invariant(_)), "{lub:?}");
}

/// The bounds of the capture `wildcard` resolves to, its parameter declaring
/// `declared`.
fn capture_bounds<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    wildcard: &TypeArg<'db>,
    declared: Option<Type<'db>>,
) -> (Type<'db>, Option<Type<'db>>) {
    let owner = class(db, "p.Pair");
    let capture = CaptureOf {
        owner,
        index: 1,
        wildcard: wildcard.clone(),
        declared,
        group: None,
    };
    let var = InferVarId(7);
    let captured = captured_type(db, sess, var, &capture);
    assert_eq!(captured.nullability(db), Unknown);
    let TypeKind::Captured {
        owner: of,
        index: 1,
        upper,
        lower,
        site: CaptureSite::Resolution(site),
        siblings,
    } = captured.kind(db)
    else {
        panic!("{captured:?}");
    };
    assert_eq!((*of, *site, siblings.len()), (owner, var, 0));
    (*upper, *lower)
}

fn platform<'db>(db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
    t.with_top_nullability(db, Unknown)
}

#[test]
fn a_wildcard_captures_below_the_declared_bound_and_its_own() {
    // JLS 5.1.10: `? extends T` is bounded by `glb(T, B)`, `B` the declared
    // bound, as javac's `CAPTURED` step solves it.
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, _) = open_variable(db);
    let class_type = |name: &str| platform(db, plain(db, &format!("java.lang.{name}")));
    let [object, number, integer, runnable, cloneable] =
        ["Object", "Number", "Integer", "Runnable", "Cloneable"].map(class_type);
    let both = |parts: &[_]| platform(db, intersection(db, parts));
    for (wildcard, declared, expected) in [
        (TypeArg::Star, Some(number), (number, None)),
        (TypeArg::Star, None, (object, None)),
        (
            TypeArg::Contravariant(integer),
            Some(number),
            (number, Some(integer)),
        ),
        (
            TypeArg::Contravariant(integer),
            None,
            (object, Some(integer)),
        ),
        (TypeArg::Covariant(integer), Some(number), (integer, None)),
        (TypeArg::Covariant(integer), Some(object), (integer, None)),
        (TypeArg::Covariant(integer), None, (integer, None)),
        (TypeArg::Covariant(number), Some(number), (number, None)),
        (TypeArg::Covariant(object), Some(number), (number, None)),
        (
            TypeArg::Covariant(runnable),
            Some(number),
            (both(&[number, runnable]), None),
        ),
        (
            TypeArg::Covariant(runnable),
            Some(both(&[cloneable, number])),
            (both(&[cloneable, number, runnable]), None),
        ),
        (
            TypeArg::Covariant(integer),
            Some(both(&[cloneable, number])),
            (both(&[cloneable, integer]), None),
        ),
        (TypeArg::Invariant(integer), Some(number), (number, None)),
    ] {
        let bounds = capture_bounds(db, &sess, &wildcard, declared);
        assert_eq!(bounds, expected, "{wildcard:?} of {declared:?}");
    }
}

#[test]
fn a_capture_takes_the_solutions_of_the_variables_in_its_wildcard() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let mut sess = InferenceSession::new(ClassViewKey::POOL);
    let id = sess.new_var(InferVarFlavour::Invocation);
    let alpha = sess.var_type(db, id);
    let string = platform(db, plain(db, "java.lang.String"));
    sess.fix(db, &Recorder::default(), id, string);
    let object = platform(db, plain(db, "java.lang.Object"));
    let (open, closed) = (with(db, "p.Box", alpha), with(db, "p.Box", string));
    for (wildcard, expected) in [
        (TypeArg::Covariant(open), (closed, None)),
        (TypeArg::Contravariant(open), (object, Some(closed))),
    ] {
        let bounds = capture_bounds(db, &sess, &wildcard, None);
        assert_eq!(bounds, expected, "{wildcard:?}");
    }
}

#[test]
fn a_capture_without_an_object_class_has_an_unknown_bound() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("package p; public class Pair<A, B> {}");
    db.seal_workspace();
    let db = db.db();
    let (sess, _) = open_variable(db);
    let bounds = capture_bounds(db, &sess, &TypeArg::Star, None);
    assert_eq!(bounds, (Type::new_error(db), None));
    assert_eq!(bounds.0.nullability(db), Nullability::NotNull);
}
