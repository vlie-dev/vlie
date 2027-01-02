// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a class declared in a body captures the locals around it (JLS 6.3,
//! 8.1.3, 15.9.5).

use vlie_hir_queries::InnerClass;
use vlie_name_resolution::{capture_scope, capture_site, captured_local, class_layers};
use vlie_salsa::Language::{Java, Kotlin};

use crate::lookup_common::{Place, VALUE, single, spell};

#[test]
fn a_capture_takes_the_nearest_local_in_scope_at_the_class() {
    for (case, language, source, expected) in [
        (
            "a parameter",
            Java,
            "class A { void f(int x) { new Object() { void g() { here(); } }; } }",
            Some("captured(f) x#0"),
        ),
        (
            "a local before the class",
            Java,
            "class A { void f() { int x = 0; class L { void g() { here(); } } } }",
            Some("captured(f) x#0"),
        ),
        (
            "a local after the class",
            Java,
            "class A { void f() { class L { void g() { here(); } } int x = 0; } }",
            None,
        ),
        (
            "a local of a block that ended",
            Java,
            "class A { void f() { { int x = 0; } new Object() { void g() { here(); } }; } }",
            None,
        ),
        (
            "the inner body of two",
            Java,
            "class A { void f(int x) { new Object() { void g(int x) { \
             new Object() { void h() { here(); } }; } }; } }",
            Some("captured(g) x#0"),
        ),
        (
            "the outer body of two",
            Java,
            "class A { void f(int x) { new Object() { void g() { \
             new Object() { void h() { here(); } }; } }; } }",
            Some("captured(f) x#0"),
        ),
        (
            "a member of a class the file declares",
            Java,
            "class A { int x; void f() { here(); } }",
            None,
        ),
        (
            "a member class of a local one",
            Java,
            "class A { void f(int x) { class L { class M { void g() { here(); } } } } }",
            Some("captured(f) x#0"),
        ),
        (
            "a Kotlin object",
            Kotlin,
            "fun f(x: Int) = object { fun g() { here() } }",
            Some("captured(f) x#0"),
        ),
        (
            "a Kotlin local function is no variable",
            Kotlin,
            "fun f() { fun x() {}; object { fun g() { here() } } }",
            None,
        ),
        (
            "which hides no variable",
            Kotlin,
            "fun f(x: Int) { fun x() {}; object { fun g() { here() } } }",
            Some("captured(f) x#0"),
        ),
    ] {
        let (db, sf) = single(language, source);
        let place = Place::here(&db, sf);
        let found = captured_local(db.db(), place.func, "x").map(|local| {
            let name = vlie_name_resolution::ResolvedName::Captured {
                owner: local.owner,
                binding: local.binding,
            };
            spell(db.db(), place.func, &name)
        });
        assert_eq!(found.as_deref(), expected, "{case}");
    }
}

/// The layers run from the class a member belongs to out to the outermost
/// class the body declares around it, whose place in the body is the site.
#[test]
fn a_capture_site_is_at_the_outermost_class_of_the_body() {
    for (case, source, layers, sees) in [
        (
            "an anonymous class",
            "class A { void f() { int a = 0; new Object() { void g() { here(); } }; int b = 0; } }",
            &[InnerClass::Anonymous(0)][..],
            ["local a#0", ""],
        ),
        (
            "a second anonymous class",
            "class A { void f() { new Object() {}; int a = 0; \
             new Object() { void g() { here(); } }; int b = 0; } }",
            &[InnerClass::Anonymous(1)],
            ["local a#0", ""],
        ),
        (
            "a local class",
            "class A { void f() { int a = 0; class L { void g() { here(); } } int b = 0; } }",
            &[InnerClass::Local(0)],
            ["local a#0", ""],
        ),
        (
            "a member class of a local class",
            "class A { void f() { int a = 0; \
             class L { class M { void g() { here(); } } } int b = 0; } }",
            &[InnerClass::Local(1), InnerClass::Local(0)],
            ["local a#0", ""],
        ),
        (
            "a member class of an anonymous class",
            "class A { void f() { int a = 0; \
             new Object() { class M { void g() { here(); } } }; int b = 0; } }",
            &[InnerClass::Local(0), InnerClass::Anonymous(0)],
            ["local a#0", ""],
        ),
    ] {
        let (db, sf) = single(Java, source);
        let place = Place::here(&db, sf);
        let class = place.func.inner_class(db.db()).expect("a class in a body");
        let site = capture_site(db.db(), place.func).expect("a capture site");
        assert_eq!(class_layers(&site.body.body, class), layers, "{case}");
        assert_eq!(Some(&site.class), layers.last(), "{case}");
        assert_eq!(capture_scope(&site.body, site.class), site.scope, "{case}");
        let at_site = Place {
            db: &db,
            func: site.owner,
            scope: site.scope,
            body: site.body,
            imports: place.imports,
        };
        for (name, expected) in ["a", "b"].into_iter().zip(sees) {
            assert_eq!(
                at_site.names(name, VALUE).concat(),
                expected,
                "{case}: {name}"
            );
        }
    }
}

/// A class index the body doesn't have captures at the body's root, which is
/// what a body whose lowering recorded no place for the class gives.
#[test]
fn a_class_with_no_recorded_place_captures_at_the_root() {
    let (db, sf) = single(Java, "class A { void f(int x) { { int y = 0; here(); } } }");
    let place = Place::here(&db, sf);
    assert_ne!(place.scope, place.body.scopes.root);
    for class in [InnerClass::Anonymous(7), InnerClass::Local(7)] {
        assert_eq!(
            capture_scope(&place.body, class),
            place.body.scopes.root,
            "{class:?}"
        );
        assert_eq!(class_layers(&place.body.body, class), [class]);
    }
    assert!(capture_site(db.db(), place.func).is_none());
}

/// A chain of nested classes of any depth is walked without recursion and each
/// name still finds the outermost body.
#[test]
fn a_deep_nest_of_classes_reaches_the_outermost_local() {
    const DEPTH: usize = 40;
    let mut source = "class A { void m(int x) { ".to_owned();
    for _ in 0..DEPTH {
        source.push_str("new Object() { void m() { ");
    }
    source.push_str("here();");
    for _ in 0..DEPTH {
        source.push_str(" } };");
    }
    source.push_str(" } }");
    let (db, sf) = single(Java, &source);
    let place = Place::here(&db, sf);
    assert_eq!(place.names("x", VALUE), ["captured(m) x#0"]);
    let local = captured_local(db.db(), place.func, "x").expect("the parameter");
    assert!(
        local.owner.inner_class(db.db()).is_none(),
        "the outermost body"
    );
}
