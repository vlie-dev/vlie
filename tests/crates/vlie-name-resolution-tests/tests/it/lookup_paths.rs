// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a dotted name is read from left to right (JLS 6.5.2, and a Kotlin
//! qualifier).

use vlie_name_resolution::PathResolution;
use vlie_salsa::Language::{self, Java, Kotlin, KotlinScript};

use crate::lookup_common::{Place, files, set_kotlin_api};

/// What `path` names at the `here()` of the last text: the names, or
/// `prefix -> rest` where inference must go on, or `unresolved`.
fn read(texts: &[(Language, &str)], path: &str) -> String {
    let (db, sf) = files(texts);
    spell(&Place::here(&db, sf), path)
}

fn spell(place: &Place<'_>, path: &str) -> String {
    match place.path(path) {
        PathResolution::Resolved(names) => place.spelled(&names).join(", "),
        PathResolution::NeedsInference {
            resolved_prefix,
            remaining,
        } => format!(
            "{} -> {}",
            place.spelled(&[resolved_prefix])[0],
            remaining.join(".")
        ),
        PathResolution::Unresolved => "unresolved".to_owned(),
    }
}

/// JLS 6.5.2: the first identifier of an ambiguous name is a variable, else
/// a type, else a package.
#[test]
fn a_java_path_starts_at_a_variable_then_a_type_then_a_package() {
    let package = (Java, "package q; public class T { public static int s; }");
    for (case, source, path, expected) in [
        (
            "a local before a type",
            "class x { static int s; } class A { void f(int x) { here(); } }",
            "x.s",
            "local x#0 -> s",
        ),
        (
            "a field before a type",
            "class x { static int s; } class A { int x; void f() { here(); } }",
            "x.s",
            "A.x -> s",
        ),
        (
            "a method is no start",
            "class x { static int s; } class A { void x() {} void f() { here(); } }",
            "x.s",
            "x.s",
        ),
        (
            "a captured local",
            "class A { void f(int x) { new Object() { void g() { here(); } }; } }",
            "x.a.b",
            "captured(f) x#0 -> a.b",
        ),
        (
            "a type before a package",
            "class q { static class T { static int s; } } class A { void f() { here(); } }",
            "q.T.s",
            "q.T.s",
        ),
        (
            "a package",
            "class A { void f() { here(); } }",
            "q.T.s",
            "T.s",
        ),
        (
            "a name alone",
            "class A { int x; void f() { here(); } }",
            "x",
            "A.x",
        ),
        (
            "an unknown name alone",
            "class A { void f() { here(); } }",
            "x",
            "unresolved",
        ),
        (
            "a package is no result",
            "class A { void f() { here(); } }",
            "q.none",
            "unresolved",
        ),
        (
            "a package alone",
            "class A { void f() { here(); } }",
            "q",
            "unresolved",
        ),
    ] {
        assert_eq!(
            read(&[package, (Java, source)], path),
            expected,
            "{case}: {path}"
        );
    }
}

#[test]
fn a_java_path_goes_through_a_type_to_its_members_and_member_types() {
    let texts = [
        (
            Java,
            "package lib; public class B { public static int inherited; public int inst; \
             public static class In { public static int s; } } class Hidden {}",
        ),
        (
            Java,
            "package lib; public class C extends B { public static int own; static int pkg; \
             public static void own() {} public static class own {} private static class P {} \
             protected static class Q {} public interface I { int k = 1; } }",
        ),
        (
            Java,
            "package app; import lib.C; class A { void f() { here(); } }",
        ),
    ];
    for (path, expected) in [
        ("C.inherited", "B.inherited"),
        ("lib.C.inherited", "B.inherited"),
        ("C.In", "type lib.B.In"),
        ("C.In.s", "B.In.s"),
        ("C.I.k", "C.I.k"),
        ("C.own", "C.own, C.own()"),
        ("C.own.more", "C.own -> more"),
        ("C.inst", "B.inst"),
        ("C.pkg", "unresolved"),
        ("C.P", "unresolved"),
        ("C.Q", "type lib.C.Q"),
        ("C.none", "unresolved"),
        ("C.none.more", "unresolved"),
        ("lib.Hidden", "unresolved"),
    ] {
        assert_eq!(read(&texts, path), expected, "{path}");
    }
}

/// A Kotlin qualifier is read, not called, so no function begins it.
#[test]
fn a_kotlin_path_starts_at_a_property_then_a_class_then_a_package() {
    let package = (
        Kotlin,
        "package q\nclass T { companion object { val c = 1 } }\nobject O { val v = 1 }",
    );
    for (case, source, path, expected) in [
        (
            "a local before a class",
            "class x { companion object { val c = 1 } }\nfun f(x: Int) { here() }",
            "x.c",
            "local x#0 -> c",
        ),
        (
            "a function before a class",
            "class x { companion object { val c = 1 } }\nfun x() {}\nfun f() { here() }",
            "x.c",
            "x.Companion.c",
        ),
        (
            "a captured local",
            "fun f(x: Int) = object { fun g() { here() } }",
            "x.c",
            "captured(f) x#0 -> c",
        ),
        (
            "an extension receiver's member",
            "class R { val x = 1 }\nfun R.f() { here() }",
            "x.c",
            "ext R.x -> c",
        ),
        ("a package", "fun f() { here() }", "q.T.c", "T.Companion.c"),
        (
            "an object of a package",
            "fun f() { here() }",
            "q.O.v",
            "O.v",
        ),
        (
            "a function alone",
            "fun f() { here() }",
            "f",
            "fun f@File1.kt:0",
        ),
        ("a package alone", "fun f() { here() }", "q", "unresolved"),
    ] {
        assert_eq!(
            read(&[package, (Kotlin, source)], path),
            expected,
            "{case}: {path}"
        );
    }
}

#[test]
fn a_kotlin_path_goes_through_a_class_to_what_needs_no_instance() {
    let texts = [
        (
            Java,
            "package j; public class J { public static int s; public int i; \
             static int pkg; public static class N { public static int t; } }",
        ),
        (
            Kotlin,
            "package lib\nclass U { companion object { val c = 1 } }\n\
             typealias Alias = U\ntypealias Fn = () -> Unit\nprivate class Mine\n\
             class C { val inst = 1\n fun own() {}\n object O { val v = 1 }\n\
             private class P\n typealias Member = U\n\
             companion object { val own = 2; private val secret = 3 } }\n\
             enum class E { ONE; val two = 2 }\n\
             open class Base { companion object { val b = 1 } }\nclass Sub : Base()",
        ),
        (
            Kotlin,
            "package app\nimport lib.*\nimport j.J\nfun f() { here() }",
        ),
    ];
    for (path, expected) in [
        ("C.O", "type lib.C.O"),
        ("C.O.v", "C.O.v"),
        ("C.own", "C.Companion.own"),
        ("C.inst", "unresolved"),
        ("C.P", "unresolved"),
        ("C.secret", "unresolved"),
        ("E.ONE", "E.ONE"),
        ("E.two", "unresolved"),
        ("E.ONE.two", "E.ONE -> two"),
        ("Alias.c", "U.Companion.c"),
        ("lib.Alias.c", "U.Companion.c"),
        ("lib.Alias", "type lib.U"),
        ("lib.Fn", "unresolved"),
        ("lib.Mine", "unresolved"),
        ("C.Member.c", "U.Companion.c"),
        // A companion is no member of a subclass's name.
        ("Sub.b", "unresolved"),
        ("J.s", "J.s"),
        ("J.i", "unresolved"),
        ("J.pkg", "unresolved"),
        ("J.N.t", "J.N.t"),
    ] {
        assert_eq!(read(&texts, path), expected, "{path}");
    }
}

#[test]
fn a_script_property_needs_inference_to_go_on() {
    let source = "val x = 1\nfun f() { here() }";
    assert_eq!(
        read(&[(KotlinScript, source)], "x.a"),
        "script x@File0.kt:0 -> a"
    );
}

/// Java sees no typealias of a Kotlin package.
#[test]
fn a_java_path_names_no_typealias() {
    let texts = [
        (Kotlin, "package lib\nclass U\ntypealias Alias = U"),
        (Java, "class A { void f() { here(); } }"),
    ];
    assert_eq!(read(&texts, "lib.Alias"), "unresolved");
    assert_eq!(read(&texts, "lib.U"), "type lib.U");
}

/// A member the file's Kotlin API version lacks is no answer through its
/// class or its companion.
#[test]
fn a_path_reaches_only_what_the_kotlin_api_has() {
    let source = "class C { companion object { @SinceKotlin(\"2.1\") val late = 1; val c = 1 } }\n\
         object O { @SinceKotlin(\"2.1\") val late = 1; val c = 1 }\nfun f() { here() }";
    let (mut db, sf) = files(&[(Kotlin, source)]);
    for (api, late) in [("2.0", false), ("2.1", true)] {
        set_kotlin_api(&mut db, &[sf], api);
        let place = Place::here(&db, sf);
        for class in ["C", "O"] {
            let owner = if class == "C" { "C.Companion" } else { "O" };
            let found = spell(&place, &format!("{class}.late"));
            let expected = if late {
                format!("{owner}.late")
            } else {
                "unresolved".to_owned()
            };
            assert_eq!(found, expected, "{class}.late at {api}");
            assert_eq!(spell(&place, &format!("{class}.c")), format!("{owner}.c"));
        }
    }
}
