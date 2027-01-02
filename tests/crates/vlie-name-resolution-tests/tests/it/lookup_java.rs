// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order in which Java's scopes answer a simple name (JLS 6.3, 6.4.1,
//! 6.5, 15.12.1).

use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::{
    Namespace, ResolutionFacts, SwitchFacts, WrittenFacts, resolve_callee_in_body,
    resolve_matching_value_in_body, resolve_name_in_body,
};
use vlie_salsa::Language::{self, Java, Kotlin};

use crate::lookup_common::{Ask, BOTH, Place, TYPE, VALUE, check, files, single};

fn ask(texts: &[(Language, &str)], name: &str, ask: Ask) -> Vec<String> {
    let (db, sf) = files(texts);
    Place::here(&db, sf).names(name, ask)
}

#[test]
fn a_nearer_scope_hides_the_scopes_around_it() {
    let lib = (
        Java,
        "package lib; public class S { public static int x; public static int y; }",
    );
    for (case, source, expected) in [
        (
            "a local",
            "import static lib.S.x; class O { int x; class A extends B { int x; \
             void f() { int x = 0; here(); } } class B { int x; } }",
            "local x#0",
        ),
        (
            "a parameter",
            "import static lib.S.x; class O { int x; class A extends B { int x; \
             void f(int x) { here(); } } class B { int x; } }",
            "local x#0",
        ),
        (
            "a field",
            "import static lib.S.x; class O { int x; class A extends B { int x; \
             void f() { here(); } } class B { int x; } }",
            "O.A.x",
        ),
        (
            "an inherited field",
            "import static lib.S.x; class O { int x; class A extends B { \
             void f() { here(); } } class B { int x; } }",
            "O.B.x",
        ),
        (
            "a field of the class around",
            "import static lib.S.x; class O { int x; class A extends B { \
             void f() { here(); } } class B {} }",
            "O.x",
        ),
        (
            "a field of the class around a static one",
            "import static lib.S.x; class O { int x; static class A { void f() { here(); } } }",
            "O.x",
        ),
        (
            "a single static import",
            "import static lib.S.x; class O { void f() { here(); } }",
            "S.x",
        ),
        (
            "a static import on demand",
            "import static lib.S.*; class O { void f() { here(); } }",
            "S.x",
        ),
    ] {
        assert_eq!(
            ask(&[lib, (Java, source)], "x", VALUE),
            [expected],
            "{case}"
        );
    }
}

/// JLS 6.3: a local is in scope from its own declarator to the end of its
/// block.
#[test]
fn a_local_is_in_scope_only_in_the_rest_of_its_block() {
    check(
        Java,
        VALUE,
        &[
            (
                "before it",
                "class A { void f() { here(); int x = 0; } }",
                "x",
                &[],
            ),
            (
                "in its initializer",
                "class A { void f() { int x = here(); } }",
                "x",
                &["local x#0"],
            ),
            (
                "after its block",
                "class A { int x; void f() { { int x = 0; } here(); } }",
                "x",
                &["A.x"],
            ),
            (
                "in a loop's body",
                "class A { void f() { for (int x = 0; ; ) { here(); } } }",
                "x",
                &["local x#0"],
            ),
            (
                "after the loop",
                "class A { void f() { for (int x : new int[0]) {} here(); } }",
                "x",
                &[],
            ),
            (
                "in a lambda",
                "class A { int x; void f() { Runnable r = () -> { int x = 0; here(); }; } }",
                "x",
                &["local x#0"],
            ),
            (
                "a later one of sibling blocks",
                "class A { void f() { { int x = 0; } { int x = 1; here(); } } }",
                "x",
                &["local x#1"],
            ),
        ],
    );
}

/// JLS 6.5.6.1, 6.5.7.1: a variable and a method of one name are in separate
/// namespaces, at every layer.
#[test]
fn a_variable_and_a_method_of_one_name_hide_each_other_nowhere() {
    let lib = (
        Java,
        "package lib; public class V { public static int x; } class Pad {}",
    );
    let methods = (
        Java,
        "package lib; public class M { public static void x() {} }",
    );
    for (case, source, value, callee) in [
        (
            "a local beside a method",
            "class A { void x() {} void f() { int x = 0; here(); } }",
            &["local x#0"][..],
            &["A.x()"][..],
        ),
        (
            "a field inside a class with a method",
            "class O { void x() {} class A { int x; void f() { here(); } } }",
            &["O.A.x"],
            &["O.x()"],
        ),
        (
            "a method inside a class with a field",
            "class O { int x; class A { void x() {} void f() { here(); } } }",
            &["O.x"],
            &["O.A.x()"],
        ),
        (
            "a method of an anonymous class",
            "class A { void f(int x) { new Object() { void x() {} void g() { here(); } }; } }",
            &["captured(f) x#0"],
            &["<anonymous>.x()"],
        ),
        (
            "a static import of each",
            "import static lib.V.*; import static lib.M.*; class A { void f() { here(); } }",
            &["V.x"],
            &["M.x()"],
        ),
        // A name only a variable has still resolves, and inference reports
        // that it can't be called.
        (
            "a variable alone",
            "class A { void f(int x) { here(); } }",
            &["local x#0"],
            &["local x#0"],
        ),
        (
            "a method alone",
            "class A { void x() {} void f() { here(); } }",
            &[],
            &["A.x()"],
        ),
    ] {
        let texts = [lib, methods, (Java, source)];
        assert_eq!(ask(&texts, "x", VALUE), value, "{case}, read");
        assert_eq!(ask(&texts, "x", Ask::Callee), callee, "{case}, called");
    }
}

/// JLS 15.12.1: the innermost class with a method of the name is searched,
/// and the methods it inherits are its own.
#[test]
fn a_call_takes_the_methods_of_the_innermost_class_with_one() {
    check(
        Java,
        Ask::Callee,
        &[
            (
                "the class around has an overload",
                "class O { void m(String s) {} class A { void m(int i) {} void f() { here(); } } }",
                "m",
                &["O.A.m()"],
            ),
            (
                "a superclass has one",
                "class B { void m(String s) {} } class A extends B { void m(int i) {} \
                 void f() { here(); } }",
                "m",
                &["A.m()", "B.m()"],
            ),
            (
                "an anonymous class inherits one",
                "class B { void m(String s) {} } class A { void m(int i) {} \
                 void f() { new B() { void g() { here(); } }; } }",
                "m",
                &["B.m()"],
            ),
            (
                "an anonymous class has none",
                "class A { void m(int i) {} void f() { new Object() { void g() { here(); } }; } }",
                "m",
                &["A.m()"],
            ),
        ],
    );
}

/// JLS 8.1.3, 15.9.5: a class in a body has its own and inherited members
/// before the locals of the body, and those before the members of the class
/// around the body.
#[test]
fn a_class_in_a_body_sees_its_members_then_the_locals_around_it() {
    check(
        Java,
        VALUE,
        &[
            (
                "its field",
                "class A { int x; void f(int x) { new Object() { int x; void g() { here(); } }; } }",
                "x",
                &["<anonymous>.x"],
            ),
            (
                "an inherited field",
                "class B { int x; } \
                 class A { int x; void f(int x) { new B() { void g() { here(); } }; } }",
                "x",
                &["B.x"],
            ),
            (
                "a local around it",
                "class A { int x; void f(int x) { new Object() { void g() { here(); } }; } }",
                "x",
                &["captured(f) x#0"],
            ),
            (
                "a field of the class around",
                "class A { int x; void f() { new Object() { void g() { here(); } }; } }",
                "x",
                &["A.x"],
            ),
            (
                "a local declared after it",
                "class A { int x; void f() { class L { void g() { here(); } } int x = 0; } }",
                "x",
                &["A.x"],
            ),
            (
                "the body that declares the inner of two",
                "class A { void f(int x) { new Object() { void g() { int x = 1; \
                 new Object() { void h() { here(); } }; } }; } }",
                "x",
                &["captured(g) x#0"],
            ),
            (
                "the field of the class between two bodies",
                "class A { void f(int x) { new Object() { int x; void g() { \
                 new Object() { void h() { here(); } }; } }; } }",
                "x",
                &["<anonymous>.x"],
            ),
            (
                "the body that declares the outer of two",
                "class A { void f(int x) { new Object() { void g() { \
                 new Object() { void h() { here(); } }; } }; } }",
                "x",
                &["captured(f) x#0"],
            ),
            (
                "a member class of a local class",
                "class A { void f(int x) { class L { int x; class M { void g() { here(); } } } } }",
                "x",
                &["L.x"],
            ),
            (
                "a member class of an anonymous class",
                "class A { void f(int x) { new Object() { int x; class M { void g() { here(); } } }; } }",
                "x",
                &["<anonymous>.x"],
            ),
            (
                "a local enum's constant",
                "class A { void f(int x) { enum L { x; void g() { here(); } } } }",
                "x",
                &["L.x"],
            ),
        ],
    );
}

/// JLS 6.4.1, 8.5: a member class hides a class of the package, an
/// inherited one too, and a value is no type.
#[test]
fn a_member_type_hides_the_types_outside() {
    check(
        Java,
        TYPE,
        &[
            (
                "its own",
                "class T {} class A { class T {} void f() { here(); } }",
                "T",
                &["type A.T"],
            ),
            (
                "an inherited one",
                "class T {} class B { class T {} } class A extends B { void f() { here(); } }",
                "T",
                &["type B.T"],
            ),
            (
                "one of the class around",
                "class T {} class O { class T {} static class A { void f() { here(); } } }",
                "T",
                &["type O.T"],
            ),
            (
                "a local class's own",
                "class T {} class A { void f() { class L { class T {} void g() { here(); } } } }",
                "T",
                &["type L.T"],
            ),
            (
                "a value",
                "class T {} class A { int T; void f(int T) { here(); } }",
                "T",
                &["type T"],
            ),
        ],
    );
}

#[test]
fn both_namespaces_take_what_either_has_in_the_nearest_layer() {
    check(
        Java,
        BOTH,
        &[
            (
                "a field and a class",
                "class A { int x; class x {} void f() { here(); } }",
                "x",
                &["A.x", "type A.x"],
            ),
            (
                "a class before an outer field",
                "class O { int x; class A { class x {} void f() { here(); } } }",
                "x",
                &["type O.A.x"],
            ),
            (
                "a local before a class",
                "class A { class x {} void f(int x) { here(); } }",
                "x",
                &["local x#0"],
            ),
        ],
    );
}

/// What access control hides leaves the name to the scopes further out, and
/// the unfiltered lookup still finds it, for the report of the access.
#[test]
fn a_hidden_declaration_leaves_the_name_to_the_next_scope() {
    let base = (
        Java,
        "package lib; public class B { int x; private int y; protected int z; \
         static class T {} protected static class P {} }",
    );
    let source = (
        Java,
        "package app; class O { int x; int y; int z; class T {} class A extends lib.B { \
         void f() { here(); } } }",
    );
    for (name, visible, any) in [
        ("x", "O.x", "B.x"),
        ("y", "O.y", "B.y"),
        ("z", "B.z", "B.z"),
    ] {
        assert_eq!(ask(&[base, source], name, VALUE), [visible], "{name}");
        let all = ask(&[base, source], name, Ask::Any(Namespace::Value));
        assert_eq!(all, [any], "{name}, whatever its access");
    }
    assert_eq!(ask(&[base, source], "T", TYPE), ["type app.O.T"]);
    assert_eq!(ask(&[base, source], "P", TYPE), ["type lib.B.P"]);
    // A class of another package isn't inherited at all (JLS 8.5).
    assert_eq!(
        ask(&[base, source], "T", Ask::Any(Namespace::Type)),
        ["type app.O.T"]
    );
}

#[test]
fn a_java_body_reads_kotlin_declarations_through_their_classes() {
    let kotlin = (
        Kotlin,
        "package k\nval top = 1\nobject O { const val c = 1 }\nopen class B { @JvmField val x = 1 }",
    );
    for (case, source, name, how, expected) in [
        (
            "an inherited field",
            "class A extends k.B { void f() { here(); } }",
            "x",
            VALUE,
            &["B.x"][..],
        ),
        (
            "a top-level property has no simple name",
            "import k.*; class A { void f() { here(); } }",
            "top",
            VALUE,
            &[],
        ),
        (
            "a file's class",
            "import k.*; class A { void f() { here(); } }",
            "File0Kt",
            TYPE,
            &["type k.File0Kt"],
        ),
    ] {
        assert_eq!(
            ask(&[kotlin, (Java, source)], name, how),
            expected,
            "{case}"
        );
    }
}

/// JLS 6.3.2: whether a statement brings its pattern variables into the
/// statements after it.
#[test]
fn a_statement_introduces_a_pattern_variable_only_when_its_rule_holds() {
    for (case, statement, introduced) in [
        (
            "an abrupt then branch",
            "if (!(o instanceof String s)) return;",
            true,
        ),
        ("a throw", "if (!(o instanceof String s)) throw e;", true),
        (
            "a normal then branch",
            "if (!(o instanceof String s)) { o = s2; }",
            false,
        ),
        (
            "a true condition",
            "if (o instanceof String s) return;",
            false,
        ),
        (
            "an abrupt then branch with an abrupt else",
            "if (!(o instanceof String s)) return; else return;",
            false,
        ),
        (
            "an abrupt else branch",
            "if (o instanceof String s) { o = s2; } else return;",
            true,
        ),
        (
            "a while loop",
            "while (!(o instanceof String s)) { o = s2; }",
            true,
        ),
        (
            "a while loop it breaks from",
            "while (!(o instanceof String s)) { break; }",
            false,
        ),
        (
            "a break of an inner loop",
            "while (!(o instanceof String s)) { while (true) { break; } }",
            true,
        ),
        (
            "a do loop",
            "do { o = s2; } while (!(o instanceof String s));",
            true,
        ),
        (
            "a for loop",
            "for (; !(o instanceof String s); ) { o = s2; }",
            true,
        ),
        (
            "a label a break leaves",
            "l: if (!(o instanceof String s)) { if (b) break l; return; }",
            false,
        ),
        (
            "a label nothing leaves",
            "l: if (!(o instanceof String s)) { return; }",
            true,
        ),
    ] {
        let source = format!(
            "class A {{ int s; void f(Object o, String s2, boolean b, RuntimeException e) {{ \
             {statement} here(); }} }}"
        );
        let (db, sf) = single(Java, &source);
        let expected = if introduced { "local s#0" } else { "A.s" };
        let found = Place::here(&db, sf).names("s", VALUE);
        assert_eq!(found, [expected], "{case}: {statement}");
    }
}

/// A switch no label of which shows that it is enhanced completes normally
/// unless the caller's facts say that it is exhaustive (JLS 14.11.2, 14.22),
/// and a pattern variable follows it only then.
#[test]
fn the_callers_facts_decide_an_introduction_a_switch_ends() {
    let source = "interface R { void g(); } \
         class A { int s; void f(Object o, Kind k) { \
         if (!(o instanceof String s)) { switch (k) { case ONE -> { return; } } } \
         here(); new R() { public void g() { inner(); } }; } } \
         sealed interface Kind permits E {} enum E implements Kind { ONE }";
    let (db, sf) = single(Java, source);
    let here = Place::here(&db, sf);
    let inner = Place::of_call(&db, sf, "inner");
    let yes = |_: ExprId<'_>| true;
    let no = |_: ExprId<'_>| false;
    let enhanced = SwitchFacts::new(here.func, &yes);
    let plain = SwitchFacts::new(here.func, &no);
    let of_another_body = SwitchFacts::new(inner.func, &yes);
    let cases: [(&str, &dyn ResolutionFacts<'_>, bool); 4] = [
        ("enhanced", &enhanced, true),
        ("not enhanced", &plain, false),
        ("facts of another body", &of_another_body, false),
        ("no inference", &WrittenFacts, false),
    ];
    for (case, facts, introduced) in cases {
        for (place, local) in [(&here, "local s#0"), (&inner, "captured(f) s#0")] {
            let found = resolve_name_in_body(
                db.db(),
                &place.imports,
                place.func,
                &place.body,
                place.scope,
                "s",
                Namespace::Value,
                facts,
            );
            let expected = if introduced { local } else { "A.s" };
            assert_eq!(place.spelled(&found), [expected], "{case}, {local}");
        }
    }
}

/// A caller's filter asks each layer in turn, and a layer with nothing it
/// takes hides nothing.
#[test]
fn a_rejected_declaration_leaves_the_name_to_the_next_layer() {
    let source = "class B { int x; } class O { int x; class A extends B { int x; \
         void f(int x) { { int x = 0; here(); } } } }";
    let (db, sf) = single(Java, source);
    let place = Place::here(&db, sf);
    let mut refused: Vec<vlie_name_resolution::ResolvedName<'_>> = Vec::new();
    let mut order = Vec::new();
    loop {
        let found = resolve_matching_value_in_body(
            db.db(),
            &place.site(),
            "x",
            &WrittenFacts,
            &|candidate| !refused.contains(candidate),
        );
        if found.is_empty() {
            break;
        }
        order.extend(place.spelled(&found));
        refused.extend(found);
    }
    // The field `B.x` is no member of `A`, whose own field hides it (JLS 8.3).
    assert_eq!(order, ["local x#1", "local x#0", "O.A.x", "O.x"]);
}

/// A body no address lowers, such as one constant evaluation builds, is
/// read from its own scopes alone.
#[test]
fn a_body_of_the_callers_own_answers_from_its_own_scopes() {
    let (db, sf) = single(
        Java,
        "class A { int x; void f(int x) { here(); } void g(int y) { there(); } }",
    );
    let f = Place::here(&db, sf);
    let g = Place::of_call(&db, sf, "there");
    let lookup = |name| {
        resolve_name_in_body(
            db.db(),
            &f.imports,
            f.func,
            &g.body,
            g.scope,
            name,
            Namespace::Value,
            &WrittenFacts,
        )
    };
    assert_eq!(g.spelled(&lookup("x")), ["A.x"], "f's parameter isn't g's");
    assert_eq!(g.spelled(&lookup("y")), ["local y#0"]);
}

#[test]
fn an_unknown_name_has_no_answer() {
    let (db, sf) = single(Java, "class A { void f() { here(); } }");
    let place = Place::here(&db, sf);
    for how in [VALUE, TYPE, BOTH, Ask::Callee, Ask::Any(Namespace::Both)] {
        assert!(place.names("missing", how).is_empty(), "{how:?}");
    }
    let callee = resolve_callee_in_body(
        db.db(),
        &place.imports,
        place.func,
        &place.body,
        place.scope,
        "",
        &WrittenFacts,
    );
    assert!(callee.is_empty(), "the empty name of a broken call");
    assert!(
        place
            .body
            .body
            .exprs
            .iter()
            .any(|(_, e)| matches!(e, Expr::Call { .. })),
        "the body holds the call the place is at"
    );
}
