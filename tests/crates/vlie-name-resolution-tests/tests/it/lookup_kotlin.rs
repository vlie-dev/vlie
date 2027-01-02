// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order in which Kotlin's scopes answer a simple name, as the scope
//! tower of kotlinc's frontend walks them.

use vlie_name_resolution::Namespace;
use vlie_salsa::Language::{self, Java, Kotlin, KotlinScript};

use crate::lookup_common::{Ask, BOTH, Place, TYPE, VALUE, check, files};

/// Ask for `name` at the `here()` of the last text.
fn ask(texts: &[(Language, &str)], name: &str, ask: Ask) -> Vec<String> {
    let (db, sf) = files(texts);
    Place::here(&db, sf).names(name, ask)
}

#[test]
fn a_nearer_scope_hides_the_scopes_around_it() {
    // Each text drops the declaration that answered in the text before.
    check(
        Kotlin,
        VALUE,
        &[
            (
                "a local of the block",
                "val x = 1\nclass A { val x = 2; fun f(x: Int) { val x = 3; here() } }",
                "x",
                &["local x#1"],
            ),
            (
                "a parameter",
                "val x = 1\nclass A { val x = 2; fun f(x: Int) { here() } }",
                "x",
                &["local x#0"],
            ),
            (
                "an extension receiver's member",
                "val x = 1\nclass R { val x = 4 }\n\
                 class A { val x = 2; fun R.f() { here() } }",
                "x",
                &["ext R.x"],
            ),
            (
                "a member of the class",
                "val x = 1\nclass R\n\
                 class A { val x = 2; fun R.f() { here() }; companion object { val x = 5 } }",
                "x",
                &["A.x"],
            ),
            (
                "an inherited member",
                "val x = 1\nopen class B { val x = 2 }\n\
                 class A : B() { fun f() { here() }; companion object { val x = 5 } }",
                "x",
                &["B.x"],
            ),
            (
                "the companion",
                "val x = 1\nopen class B { companion object { val x = 2 } }\n\
                 class A : B() { fun f() { here() }; companion object { val x = 5 } }",
                "x",
                &["A.Companion.x"],
            ),
            (
                "a superclass's companion",
                "val x = 1\nopen class B { companion object { val x = 2 } }\n\
                 class A : B() { fun f() { here() } }",
                "x",
                &["B.Companion.x"],
            ),
            (
                "the file",
                "val x = 1\nclass A { fun f() { here() } }",
                "x",
                &["File0Kt.x"],
            ),
        ],
    );
}

#[test]
fn a_file_scope_hides_the_scopes_after_it() {
    let other = (Kotlin, "package app\nfun w() = 2");
    let lib = (Kotlin, "package lib\nfun w() = 3");
    let star = (Kotlin, "package star\nfun w() = 4");
    let implicit = (Kotlin, "package kotlin\nfun w() = 5");
    let texts = [other, lib, star, implicit];
    for (case, source, expected) in [
        (
            "a named import",
            "package app\nimport lib.w\nimport star.*\nfun w() = 1\nfun f() { here() }",
            &["fun w@File1.kt:0"][..],
        ),
        (
            "the file and its package are one scope",
            "package app\nimport star.*\nfun w(x: Int) = 1\nfun f() { here() }",
            &["fun w@File4.kt:0", "fun w@File0.kt:0"],
        ),
        (
            "a star import",
            "package elsewhere\nimport star.*\nfun f() { here() }",
            &["fun w@File2.kt:0"],
        ),
        (
            "a default import",
            "package elsewhere\nfun f() { here() }",
            &["fun w@File3.kt:0"],
        ),
    ] {
        let all: Vec<_> = texts.into_iter().chain([(Kotlin, source)]).collect();
        assert_eq!(ask(&all, "w", VALUE), expected, "{case}");
    }
}

/// A class that isn't `inner` holds no instance of the class around it, so a
/// name passes over what only an instance has. Every object holds itself.
#[test]
fn a_nested_class_passes_over_an_outer_instance_member() {
    check(
        Kotlin,
        VALUE,
        &[
            (
                "a nested class",
                "val x = 1\nclass O { val x = 2; class N { fun f() { here() } } }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "a nested function",
                "fun x() = 1\nclass O { fun x() = 2; class N { fun f() { here() } } }",
                "x",
                &["fun x@File0.kt:0"],
            ),
            (
                "an inner class",
                "val x = 1\nclass O { val x = 2; inner class N { fun f() { here() } } }",
                "x",
                &["O.x"],
            ),
            (
                "an inner class of a nested one",
                "val x = 1\nclass O { val x = 2; class N { inner class I { fun f() { here() } } } }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "the companion of the class",
                "val x = 1\nclass O { val x = 2; companion object { fun f() { here() } } }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "an object in the class",
                "val x = 1\nclass O { val x = 2; object N { fun f() { here() } } }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "an interface in the class",
                "val x = 1\nclass O { val x = 2; interface N { fun f() { here() } } }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "a class in an object",
                "val x = 1\nobject O { val x = 2; class N { fun f() { here() } } }",
                "x",
                &["O.x"],
            ),
            (
                "a class in a companion",
                "val x = 1\nclass O { companion object { val x = 2; class N { fun f() { here() } } } }",
                "x",
                &["O.Companion.x"],
            ),
            (
                "the outer class's companion",
                "val x = 1\nclass O { val x = 2; companion object { val x = 3 }\n\
                 class N { fun f() { here() } } }",
                "x",
                &["O.Companion.x"],
            ),
            (
                "an enum entry",
                "val x = 1\nenum class O { x; class N { fun f() { here() } } }",
                "x",
                &["O.x"],
            ),
            (
                "what every enum class has",
                "fun values() = 1\nenum class O { A; class N { fun f() { here() } } }",
                "values",
                &["O.values()"],
            ),
            (
                "a local class of the nested one",
                "val x = 1\nclass O { val x = 2; class N { fun f() { class L { fun g() { here() } } } } }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "no other declaration",
                "class O { val x = 2; class N { fun f() { here() } } }",
                "x",
                &["O.x"],
            ),
            (
                "the nearest of two out of reach",
                "class P { val x = 1; class O { val x = 2; class N { fun f() { here() } } } }",
                "x",
                &["P.O.x"],
            ),
        ],
    );
}

#[test]
fn a_name_no_body_holds_passes_over_an_outer_instance_member() {
    let source = "val x = 1\nclass O { val x = 2; val only = 3; class N { fun f() { here() } } }";
    let (db, sf) = files(&[(Kotlin, source)]);
    let place = Place::here(&db, sf);
    let enclosing = vlie_name_resolution::enclosing_type_ids(db.db(), place.func);
    for (name, expected) in [("x", "File0Kt.x"), ("only", "O.only")] {
        let found = vlie_name_resolution::resolve_name_in_class(
            db.db(),
            &place.imports,
            sf.file_id(db.db()),
            &enclosing,
            name,
            Namespace::Value,
        );
        assert_eq!(place.spelled(&found), [expected], "{name}");
    }
}

/// A subclass reaches the companions and static members of its superclasses,
/// and nothing of an interface it implements (kotlinc's
/// `collectTowerDataElementsForClass` looks up no interface).
#[test]
fn a_class_inherits_no_companion_or_static_of_an_interface() {
    let java = (
        Java,
        "package j; public interface I { int C = 1; static void sm() {} }",
    );
    let base = (
        Java,
        "package j; public class B implements I { public static int D = 1; }",
    );
    let kotlin = (
        Kotlin,
        "package k\ninterface I { companion object { val c = 1 } }\n\
         interface J : I\nopen class B { companion object { val c = 2 } }",
    );
    for (case, source, name, expected) in [
        (
            "a Kotlin interface",
            "class A : k.I { fun f() { here() } }",
            "c",
            &[][..],
        ),
        (
            "its subinterface",
            "interface A : k.J { fun f() { here() } }",
            "c",
            &[],
        ),
        (
            "a superclass beside it",
            "class A : k.I, k.B() { fun f() { here() } }",
            "c",
            &["B.Companion.c"],
        ),
        (
            "the interface itself",
            "interface A { companion object { val c = 3 }; fun f() { here() } }",
            "c",
            &["A.Companion.c"],
        ),
        (
            "a Java interface's field",
            "class A : j.I { fun f() { here() } }",
            "C",
            &[],
        ),
        (
            "its static method",
            "class A : j.I { fun f() { here() } }",
            "sm",
            &[],
        ),
        (
            "the field a Java class inherits",
            "class A : j.B() { fun f() { here() } }",
            "C",
            &["I.C"],
        ),
        (
            "a Java class's own",
            "class A : j.B() { fun f() { here() } }",
            "D",
            &["B.D"],
        ),
        (
            "an object of a Java interface",
            "fun g() = object : j.I { fun f() { here() } }",
            "C",
            &[],
        ),
        (
            "an object of a Java class",
            "fun g() = object : j.B() { fun f() { here() } }",
            "D",
            &["B.D"],
        ),
        (
            "an object of a Kotlin class",
            "fun g() = object : k.B() { fun f() { here() } }",
            "c",
            &["B.Companion.c"],
        ),
    ] {
        assert_eq!(
            ask(&[java, base, kotlin, (Kotlin, source)], name, VALUE),
            expected,
            "{case}"
        );
    }
}

/// The static members a class inherits from a Java class come after its
/// instance members and its own companion, and before the scopes outside.
#[test]
fn a_companion_hides_an_inherited_java_static() {
    let java = (
        Java,
        "package j; public class B { public static int s; public static void m() {} \
         public int i; public class In {} }",
    );
    for (case, source, name, expected) in [
        (
            "a field",
            "class A : j.B() { companion object { val s = 1 }; fun f() { here() } }",
            "s",
            &["A.Companion.s"][..],
        ),
        (
            "a method",
            "class A : j.B() { companion object { fun m() {} }; fun f() { here() } }",
            "m",
            &["A.Companion.m()"],
        ),
        (
            "an instance field",
            "class A : j.B() { companion object { val i = 1 }; fun f() { here() } }",
            "i",
            &["B.i"],
        ),
        (
            "a top-level property",
            "val s = 1\nclass A : j.B() { fun f() { here() } }",
            "s",
            &["B.s"],
        ),
        (
            "a static read from a nested class",
            "val s = 1\nclass A : j.B() { class N { fun f() { here() } } }",
            "s",
            &["B.s"],
        ),
        (
            "an extension receiver has no static",
            "val s = 1\nfun j.B.f() { here() }",
            "s",
            &["File1Kt.s"],
        ),
        (
            "nor what an enum class has",
            "enum class E { A }\nfun entries() {}\nfun E.f() { here() }",
            "entries",
            &["fun entries@File1.kt:1"],
        ),
        (
            "nor a static method",
            "fun m() {}\nfun j.B.f() { here() }",
            "m",
            &["fun m@File1.kt:0"],
        ),
    ] {
        assert_eq!(
            ask(&[java, (Kotlin, source)], name, VALUE),
            expected,
            "{case}"
        );
    }
}

/// Every overload the class has is one level: its own and the inherited.
#[test]
fn a_method_hides_no_inherited_overload() {
    let source = "class D; class S; class C; class I\nfun f(d: D) {}\n\
         open class A { fun f(s: S) {}; open fun f(c: C) {} }\n\
         class B : A() { fun f(i: I) {}; override fun f(c: C) {}; fun g() { here() } }";
    for (case, how) in [
        ("a name", VALUE),
        ("a callee", Ask::Callee),
        ("a reference", Ask::Reference(Namespace::Value)),
        ("both namespaces", BOTH),
    ] {
        let mut found = ask(&[(Kotlin, source)], "f", how);
        found.sort();
        assert_eq!(found, ["A.f()", "B.f()", "B.f()"], "{case}");
    }
}

/// A receiver whose type is a type parameter is one receiver with the members
/// of every bound, so a marker two bounds share hides neither.
#[test]
fn the_bounds_of_one_receiver_share_a_dsl_marker() {
    check(
        Kotlin,
        VALUE,
        &[(
            "the second bound",
            "package p\n@DslMarker annotation class M\n\
             @M interface A { val a: Int }\n@M interface B { val b: Int }\n\
             fun <X> X.f() where X : A, X : B { here() }\n",
            "b",
            &["ext B.b"],
        )],
    );
}

/// A private member is in scope only inside its class, and a name passes over
/// one that isn't.
#[test]
fn an_extension_passes_over_a_private_member_of_its_receiver() {
    check(
        Kotlin,
        VALUE,
        &[
            (
                "a property",
                "val x = 1\nclass R { private val x = 2 }\nfun R.f() { here() }",
                "x",
                &["File0Kt.x"],
            ),
            (
                "a function",
                "fun x() {}\nclass R { private fun x() {} }\nfun R.f() { here() }",
                "x",
                &["fun x@File0.kt:0"],
            ),
            (
                "inside the class",
                "val x = 1\nclass R { private val x = 2; class N { fun R.f() { here() } } }",
                "x",
                &["ext R.x"],
            ),
            (
                "no other declaration",
                "class R { private val x = 2 }\nfun R.f() { here() }",
                "x",
                &[],
            ),
        ],
    );
    let source = "class R { private val x = 2 }\nfun R.f() { here() }";
    assert_eq!(
        ask(&[(Kotlin, source)], "x", Ask::Any(Namespace::Value)),
        ["ext R.x"],
        "for the report of the access"
    );
}

/// What is private in a superclass is out of scope in a subclass, and a name
/// passes over it, unless the superclass is around the use as well.
#[test]
fn a_class_passes_over_what_is_private_in_its_superclass() {
    let base = "val x = 1\nclass T\nopen class C { private companion object { val x = 2 } }\n\
         open class B { private val x = 2; private class T; companion object { private val x = 3 }";
    for (case, rest, name, how, expected) in [
        (
            "a member, and one of its companion",
            "}\nclass A : B() { fun f() { here() } }",
            "x",
            VALUE,
            &["File0Kt.x"][..],
        ),
        (
            "a member of a private companion",
            "}\nclass A : C() { fun f() { here() } }",
            "x",
            VALUE,
            &["File0Kt.x"],
        ),
        (
            "a class",
            "}\nclass A : B() { fun f() { here() } }",
            "T",
            TYPE,
            &["type T"],
        ),
        (
            "from a subclass in the class",
            "; class A : B() { fun f() { here() } } }",
            "x",
            VALUE,
            &["B.Companion.x"],
        ),
        (
            "a class from a subclass in it",
            "; class A : B() { fun f() { here() } } }",
            "T",
            TYPE,
            &["type B.T"],
        ),
        (
            "for the report of the access",
            "}\nclass A : B() { fun f() { here() } }",
            "x",
            Ask::Any(Namespace::Value),
            &["B.x"],
        ),
    ] {
        let source = format!("{base}{rest}");
        assert_eq!(ask(&[(Kotlin, &source)], name, how), expected, "{case}");
    }
}

#[test]
fn a_type_is_found_in_the_classes_then_in_the_file() {
    check(
        Kotlin,
        TYPE,
        &[
            (
                "a nested class",
                "class T\nclass A { class T; fun f() { here() } }",
                "T",
                &["type A.T"],
            ),
            (
                "one of a superclass",
                "class T\nopen class B { class T }\nclass A : B() { fun f() { here() } }",
                "T",
                &["type B.T"],
            ),
            (
                "one of a class around a nested one",
                "class T\nclass A { class T; class N { fun f() { here() } } }",
                "T",
                &["type A.T"],
            ),
            (
                "a member typealias",
                "class T\nclass U\nclass A { typealias T = U; fun f() { here() } }",
                "T",
                &["type U"],
            ),
            (
                "the file's",
                "class T\nclass A { fun f() { here() } }",
                "T",
                &["type T"],
            ),
            (
                "a value is no type",
                "class T\nclass A { val T = 1; fun f() { val T = 1; here() } }",
                "T",
                &["type T"],
            ),
        ],
    );
}

#[test]
fn a_script_is_read_as_kotlin() {
    check(
        KotlinScript,
        VALUE,
        &[
            (
                "its property",
                "val x = 1\nfun f() { here() }",
                "x",
                &["script x@File0.kt:0"],
            ),
            (
                "its function",
                "fun x() = 1\nfun f() { here() }",
                "x",
                &["fun x@File0.kt:0"],
            ),
            (
                "a companion",
                "class A { companion object { val x = 1 }; fun f() { here() } }",
                "x",
                &["A.Companion.x"],
            ),
        ],
    );
}

#[test]
fn a_read_passes_over_functions_and_a_call_doesnt() {
    for (case, source, read, value) in [
        (
            "a local function",
            "fun f(x: Int) { fun x() {}; here() }",
            &["local x#0"][..],
            &["local x#1"][..],
        ),
        (
            "a captured local function",
            "fun f(x: Int) { fun x() {}; object { fun g() { here() } } }",
            &["captured(f) x#0"],
            &["captured(f) x#1"],
        ),
        (
            "a member function",
            "val x = 1\nclass A { fun x() {}; fun f() { here() } }",
            &["File0Kt.x"],
            &["A.x()"],
        ),
        (
            "a top-level function",
            "fun x() {}\nfun f() { here() }",
            &[],
            &["fun x@File0.kt:0"],
        ),
    ] {
        assert_eq!(
            ask(&[(Kotlin, source)], "x", Ask::Read),
            read,
            "{case}, read"
        );
        assert_eq!(
            ask(&[(Kotlin, source)], "x", Ask::Write),
            read,
            "{case}, written"
        );
        assert_eq!(ask(&[(Kotlin, source)], "x", VALUE), value, "{case}, named");
        assert_eq!(
            ask(&[(Kotlin, source)], "x", Ask::Callee),
            value,
            "{case}, called"
        );
    }
}

#[test]
fn an_outer_classifier_precedes_a_file_alias() {
    let source = "class A\ntypealias Clash = A\nclass Outer { class Clash; inner class Inner { fun f() { here() } } }";
    assert_eq!(
        ask(&[(Kotlin, source)], "Clash", TYPE),
        ["type Outer.Clash"]
    );
    let (db, file) = crate::lookup_common::single(Kotlin, source);
    let place = crate::lookup_common::Place::here(&db, file);
    let candidates = vlie_name_resolution::resolve_kotlin_call_in_body(
        db.db(),
        &place.site(),
        "Clash",
        None,
        Namespace::Both,
        &vlie_name_resolution::WrittenFacts,
        &|_| true,
    );
    assert_eq!(place.spelled(&candidates), ["type Outer.Clash"]);
    let private = "class A\nclass Outer { private typealias Own = A; inner class Inner { fun f() { here() } } }";
    assert_eq!(ask(&[(Kotlin, private)], "Own", TYPE), ["type A"]);
}
