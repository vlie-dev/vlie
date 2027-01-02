// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Intersection types on either side of a subtype constraint (JLS 18.2.3).

use vlie_inference_constraints::Rel::{Equal, Subtype};

use super::{
    LANGUAGES, array, intersection, open_variable, param, plain, step, step_refusing, with,
    workspace,
};

#[test]
fn an_intersection_is_below_a_class_through_its_first_component_that_is() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let string = plain(db, "java.lang.String");
    let (runnable, exact) = (plain(db, "java.lang.Runnable"), with(db, "p.Box", string));
    let subclass = with(db, "p.Sub", string);
    let target = with(db, "p.Box", alpha);
    for (language, options) in LANGUAGES {
        for (parts, through) in [
            ([runnable, exact], exact),
            ([runnable, subclass], subclass),
            ([subclass, exact], subclass),
            ([exact, subclass], exact),
        ] {
            let c = (intersection(db, &parts), Subtype, target);
            let derived = (through, Subtype, target);
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (true, vec![derived]), "{language}: {parts:?}");
            // The other component isn't tried when the first one fails.
            let reduced = step_refusing(db, &sess, options, c, &[derived]);
            assert_eq!(reduced, (false, vec![derived]), "{language}: {parts:?}");
        }
    }
}

#[test]
fn an_intersection_of_unrelated_classes_is_not_below_a_class() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let (runnable, string) = (
        plain(db, "java.lang.Runnable"),
        plain(db, "java.lang.String"),
    );
    let variable = param(db, "p.Box", 0);
    let target = with(db, "p.Box", alpha);
    for (language, options) in LANGUAGES {
        for (parts, holds) in [
            // A type variable may reach the class through its bounds.
            ([runnable, string], false),
            ([runnable, variable], true),
        ] {
            let c = (intersection(db, &parts), Subtype, target);
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (holds, vec![]), "{language}: {parts:?}");
        }
    }
}

#[test]
fn a_subtype_of_an_intersection_is_below_each_component() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let parts = [plain(db, "java.lang.Runnable"), with(db, "p.Box", alpha)];
    let target = intersection(db, &parts);
    let lower_parts = [plain(db, "java.lang.String"), with(db, "p.Sub", alpha)];
    for (language, options) in LANGUAGES {
        for sub in [
            with(db, "p.Sub", alpha),
            array(db, alpha),
            param(db, "p.Box", 0),
            intersection(db, &lower_parts),
        ] {
            let derived = parts.map(|part| (sub, Subtype, part));
            let c = (sub, Subtype, target);
            let reduced = step(db, &sess, options, c);
            assert_eq!(reduced, (true, derived.to_vec()), "{language}: {sub:?}");
            let reduced = step_refusing(db, &sess, options, c, &derived[..1]);
            assert_eq!(
                reduced,
                (false, derived[..1].to_vec()),
                "{language}: {sub:?}"
            );
            let reduced = step_refusing(db, &sess, options, c, &derived[1..]);
            assert_eq!(reduced, (false, derived.to_vec()), "{language}: {sub:?}");
        }
    }
}

#[test]
fn an_equality_with_an_intersection_waits() {
    let db = workspace(&[], &[]);
    let db = db.db();
    let (sess, alpha) = open_variable(db);
    let boxed = with(db, "p.Box", alpha);
    let both = intersection(db, &[plain(db, "java.lang.Runnable"), boxed]);
    for (language, options) in LANGUAGES {
        for (lhs, rhs) in [(both, boxed), (boxed, both), (both, both)] {
            let reduced = step(db, &sess, options, (lhs, Equal, rhs));
            assert_eq!(reduced, (true, vec![]), "{language}: {lhs:?} = {rhs:?}");
        }
    }
}
