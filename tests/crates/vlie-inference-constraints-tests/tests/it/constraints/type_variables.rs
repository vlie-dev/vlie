// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A declared type variable on either side of a constraint (JLS 18.2.3,
//! 18.2.4).

use vlie_declaration_index::ClassViewKey;
use vlie_inference_constraints::InferenceSession;
use vlie_inference_constraints::Rel::{Equal, Subtype};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferVarFlavour, TypeArg, TypeKind};

use super::{
    JAVA, KOTLIN, LANGUAGES, any_nullable, applied, array, capture, class, function, non_null,
    open_variable, param, plain, step, step_refusing, with, workspace,
};

/// Type variables with each kind of bound, `V`'s parameters by index.
const VARIABLES: &str = "package q;
    public class V<
        Free,
        Top extends Object,
        Plain extends Runnable,
        Boxed extends p.Box<p.Tag>,
        Below extends p.Sub<p.Tag>,
        Both extends Runnable & p.Box<p.Tag>,
        Chained extends Boxed,
        Longer extends Chained,
        Self extends Comparable<Self>,
        Lost extends Absent,
        Listed extends java.util.List<String>> {
        public class In<Outside extends Boxed> {}
    }
    class Ring<A extends B, B extends A> {}";

const FREE: u16 = 0;
const TOP: u16 = 1;
const PLAIN: u16 = 2;
const BOXED: u16 = 3;
const BELOW: u16 = 4;
const BOTH: u16 = 5;
const CHAINED: u16 = 6;
const LONGER: u16 = 7;
const SELF: u16 = 8;
const LOST: u16 = 9;
const LISTED: u16 = 10;

#[test]
fn a_rigid_type_equals_no_other_kind_of_type() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let string = plain(db, "java.lang.String");
    for rigid in [param(db, "p.Box", 0), capture(db, 0, string, None)] {
        for other in [
            with(db, "p.Box", alpha),
            array(db, alpha),
            function(db, &[], alpha),
        ] {
            for (language, options) in LANGUAGES {
                for (lhs, rhs) in [(rigid, other), (other, rigid)] {
                    let reduced = step(db, &sess, options, (lhs, Equal, rhs));
                    assert_eq!(reduced, (false, vec![]), "{language}: {lhs:?} = {rhs:?}");
                }
            }
        }
    }
}

#[test]
fn nothing_declared_is_below_a_type_variable() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let t = param(db, "p.Box", 0);
    for (language, options) in LANGUAGES {
        for lhs in [
            with(db, "p.Box", alpha),
            array(db, alpha),
            function(db, &[], alpha),
        ] {
            let reduced = step(db, &sess, options, (lhs, Subtype, t));
            assert_eq!(reduced, (false, vec![]), "{language}: {lhs:?}");
        }
    }
}

#[test]
fn a_type_variable_reduces_by_the_bound_that_reaches_the_class() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let target = with(db, "p.Box", alpha);
    for (language, options) in LANGUAGES {
        for (index, bound_class) in [
            (BOXED, "p.Box"),
            // Its bound reaches `Box` through a supertype.
            (BELOW, "p.Sub"),
            // The first bound doesn't reach it, the second does.
            (BOTH, "p.Box"),
            (CHAINED, "p.Box"),
            (LONGER, "p.Box"),
        ] {
            let c = (param(db, "q.V", index), Subtype, target);
            let (holds, derived) = step(db, &sess, options, c);
            assert!(holds, "{language}: {index}");
            let [(lhs, Subtype, rhs)] = derived[..] else {
                panic!("{language}: {index}: {derived:?}");
            };
            assert_eq!(rhs, target, "{language}: {index}");
            let TypeKind::Applied { base, args, .. } = lhs.kind(db) else {
                panic!("{language}: {index}: {lhs:?}");
            };
            assert_eq!(*base, class(db, bound_class), "{language}: {index}");
            let argument = args[0].inner().expect("the bound's own argument");
            let tag = plain(db, "p.Tag");
            assert_eq!(argument.kind(db), tag.kind(db), "{language}: {index}");
            let (holds, _) = step_refusing(db, &sess, options, c, &derived);
            assert!(!holds, "{language}: {index} holds only when its bound does");
        }
    }
}

#[test]
fn a_type_variable_reaches_a_mapped_class_under_its_other_name() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    for target in ["kotlin.collections.List", "kotlin.collections.Collection"] {
        let target = with(db, target, alpha);
        let c = (param(db, "q.V", LISTED), Subtype, target);
        let (holds, derived) = step(db, &sess, JAVA, c);
        assert!(holds, "{target:?}");
        let [(lhs, Subtype, rhs)] = derived[..] else {
            panic!("{target:?}: {derived:?}");
        };
        assert_eq!(rhs, target);
        let TypeKind::Applied { base, .. } = lhs.kind(db) else {
            panic!("{lhs:?}");
        };
        assert_eq!(*base, class(db, "java.util.List"));
    }
}

#[test]
fn an_unbounded_type_variable_has_only_the_top_class_above_it() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (object, any) = (plain(db, "java.lang.Object"), any_nullable(db));
    for (language, options) in LANGUAGES {
        for (target, holds) in [
            (object, true),
            (any, true),
            (with(db, "p.Box", alpha), false),
            (plain(db, "java.lang.Runnable"), false),
        ] {
            let c = (param(db, "q.V", FREE), Subtype, target);
            assert_eq!(
                step(db, &sess, options, c),
                (holds, vec![]),
                "{language}: {target:?}"
            );
        }
    }
}

#[test]
fn a_bound_of_another_class_decides_by_its_name_alone() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let target = with(db, "p.Box", alpha);
    for (language, options) in LANGUAGES {
        for index in [TOP, PLAIN, SELF] {
            let c = (param(db, "q.V", index), Subtype, target);
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (false, vec![]), "{language}: {index}");
        }
    }
}

#[test]
fn no_bound_of_a_type_variable_is_an_array_or_a_function() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    for (language, options) in LANGUAGES {
        for index in [FREE, TOP, BOXED, CHAINED] {
            for target in [array(db, alpha), function(db, &[], alpha)] {
                let c = (param(db, "q.V", index), Subtype, target);
                let reduced = step(db, &sess, options, c);
                assert_eq!(reduced, (false, vec![]), "{language}: {index}");
            }
        }
    }
}

#[test]
fn a_type_variable_bounded_by_one_of_an_enclosing_class_reads_that_one() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let target = with(db, "p.Box", alpha);
    let c = (param(db, "q.V.In", 0), Subtype, target);
    let (holds, derived) = step(db, &sess, JAVA, c);
    assert!(holds);
    let [(lhs, Subtype, rhs)] = derived[..] else {
        panic!("{derived:?}");
    };
    assert_eq!(rhs, target);
    let TypeKind::Applied { base, .. } = lhs.kind(db) else {
        panic!("{lhs:?}");
    };
    assert_eq!(*base, class(db, "p.Box"));
}

#[test]
fn type_variables_that_bound_each_other_reach_the_top_class_alone() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    for index in [0, 1] {
        for (target, holds) in [
            (plain(db, "java.lang.Object"), true),
            (with(db, "p.Box", alpha), false),
            (array(db, alpha), false),
        ] {
            let c = (param(db, "q.Ring", index), Subtype, target);
            let reduced = step(db, &sess, JAVA, c);
            assert_eq!(reduced, (holds, vec![]), "{index} below {target:?}");
        }
    }
}

#[test]
fn a_type_variable_whose_bounds_are_not_known_contradicts_nothing() {
    let db = workspace(&[VARIABLES], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let unreadable = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("q", &["Gone"]));
    let variable = |owner, index| non_null(db, TypeKind::TypeParam { owner, index });
    for (case, lhs) in [
        ("an owner that can't be read", variable(unreadable, 0)),
        ("an index the owner doesn't declare", param(db, "q.V", 99)),
        ("a bound that doesn't resolve", param(db, "q.V", LOST)),
    ] {
        for target in [with(db, "p.Box", alpha), array(db, alpha)] {
            let reduced = step(db, &sess, JAVA, (lhs, Subtype, target));
            assert_eq!(reduced, (true, vec![]), "{case}: {target:?}");
        }
    }
}

#[test]
fn a_function_bound_reaches_the_class_of_its_function() {
    let source = "package k\nclass Callback<F : (Cat) -> Animal>";
    let db = workspace(&[], &[source]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let class_of = |t| {
        vlie_type_views::function_class::function_class(db, ClassViewKey::POOL, t)
            .expect("the class of a function of one parameter")
    };
    let target = class_of(function(db, &[alpha], alpha));
    let c = (param(db, "k.Callback", 0), Subtype, target);
    let bound = class_of(function(db, &[plain(db, "k.Cat")], plain(db, "k.Animal")));
    assert_eq!(
        step(db, &sess, KOTLIN, c),
        (true, vec![(bound, Subtype, target)])
    );
}

#[test]
fn a_type_variable_below_nothing_is_below_every_class() {
    let db = workspace(&[], &["package k\nclass Bottom<T : Nothing>"]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let c = (param(db, "k.Bottom", 0), Subtype, with(db, "p.Box", alpha));
    assert_eq!(step(db, &sess, KOTLIN, c), (true, vec![]));
}

#[test]
fn a_bound_without_a_class_type_of_its_own_reads_as_its_raw_class() {
    // Java has no function types: of a Kotlin bound that an alias names, a
    // Java call knows the class alone.
    let source = "package k
        typealias Callback = (Cat) -> Animal
        class Holder<F : Callback>";
    let db = workspace(&[], &[source]);
    let db = db.db();
    let view = ClassViewKey::POOL.jvm();
    let mut sess = InferenceSession::new(view);
    let id = sess.new_var(InferVarFlavour::Invocation);
    let alpha = TypeArg::Invariant(sess.var_type(db, id));
    let holder = class(db, "k.Holder");
    let classes =
        vlie_type_hierarchy::declared_bounds::type_param_bound_classes(db, view, holder, 0);
    let [function_class] = classes[..] else {
        panic!("the class of the function: {classes:?}");
    };
    let class_type = |args: &[_]| non_null(db, applied(function_class, args, None));
    let (raw, target) = (class_type(&[]), class_type(&[alpha.clone(), alpha]));
    let c = (param(db, "k.Holder", 0), Subtype, target);
    assert_eq!(
        step(db, &sess, JAVA, c),
        (true, vec![(raw, Subtype, target)])
    );
}
