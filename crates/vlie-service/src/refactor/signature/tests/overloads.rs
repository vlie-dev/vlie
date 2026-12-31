// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls of other methods beside the overload that a change adds.

use super::{assert_changes, assert_refuses};

const TAKEN: &str = "another overload of `f`";

#[test]
fn a_new_name_makes_no_call_ambiguous() {
    for (source, needle) in [
        // Neither list is more specific than the other.
        (
            "class B {
    void f(Object a, String b) {}
    void g(String a, Object b) {}
    void h() { f(\"a\", \"b\"); }
}",
            "g(String",
        ),
        (
            "class B {
    void f(long a, int b) {}
    void g(int a, long b) {}
    void h() { f(1, 2); }
}",
            "g(int",
        ),
        // The call comes through a subclass that declares the other one.
        (
            "class B { void g(String a, Object b) {} }
class C extends B {
    void f(Object a, String b) {}
    void h(C c) { c.f(\"a\", \"b\"); }
}",
            "g(String",
        ),
        (
            "public class B {
    public void f(Object a, String b) {}
    public void g(String a, Object b) {}
}
// file: K.kt
fun k(b: B) = b.f(\"a\", \"b\")",
            "g(String",
        ),
        (
            "class B {
    interface I { void m(String a, String b); }
    void f(Object a, String b) {}
    void g(String a, Object b) {}
    I i = this::f;
}",
            "g(String",
        ),
    ] {
        assert_refuses("B.java", source, needle, &[("name", "f")], TAKEN);
    }
}

#[test]
fn a_new_name_hides_no_method_from_a_call() {
    for source in [
        // Java looks only in the innermost class that has the name.
        "class B {
    void f(String s) {}
    class C {
        void g(int i) {}
        void h() { f(\"x\"); }
    }
}",
        "import static p.S.f;
class B {
    void g(int i) {}
    void h() { f(\"x\"); }
}
// file: p/S.java
package p;
public class S { public static void f(String s) {} }",
        "public class B { public void g(int i) {} }
// file: K.kt
fun B.f(i: Int) {}
fun k(b: B) { b.f(1) }",
        "public class B { public void g(int i) {} }
// file: K.kt
fun f(i: Int) {}
class K : B() { fun k() { f(1) } }",
    ] {
        assert_refuses("B.java", source, "g(int", &[("name", "f")], TAKEN);
    }
}

#[test]
fn a_changed_list_makes_no_other_call_ambiguous() {
    for (source, needle, parameters) in [
        // The changed method takes the call for itself.
        (
            "class B {
    void f(Object a) {}
    void f(int a) {}
    void h() { f(\"a\"); }
}",
            "f(int",
            "#0 String a",
        ),
        (
            "class B {
    void f(Object a, String b) {}
    void f(String a, int b) {}
    void h() { f(\"a\", \"b\"); }
}",
            "f(String",
            "#0 String a, #1 Object b",
        ),
        (
            "class B {
    B(Object a, String b) {}
    B(String a, int b) {}
    B() { this(\"a\", \"b\"); }
}",
            "B(String",
            "#0 String a, #1 Object b",
        ),
        (
            "enum B {
    X(\"a\", \"b\");
    B(Object a, String b) {}
    B(String a, int b) {}
}",
            "B(String",
            "#0 String a, #1 Object b",
        ),
        (
            "class B {
    B(Object a, String b) {}
    B(String a, int b) {}
}
class C extends B { C() { super(\"a\", \"b\"); } }",
            "B(String",
            "#0 String a, #1 Object b",
        ),
    ] {
        let name = if source.contains("void f") { "f" } else { "B" };
        let reason = format!("another overload of `{name}`");
        assert_refuses(
            "B.java",
            source,
            needle,
            &[("parameters", parameters)],
            &reason,
        );
    }
}

#[test]
fn a_kept_overload_takes_its_own_calls() {
    let source = |argument: &str| {
        format!(
            "class B {{
    void f(Object a, String b) {{}}
    void h(Object o) {{ f({argument}, \"b\"); }}
}}"
        )
    };
    let answers = [
        ("parameters", "#1, #0"),
        ("keep_delegating_overload", "true"),
    ];
    // The kept list and the reordered one are neither more specific.
    assert_refuses("B.java", &source("\"a\""), "f(Object", &answers, TAKEN);
    assert_changes(
        "B.java",
        &source("o"),
        "f(Object",
        &answers,
        &["void f(String b, Object a)", "f(o, \"b\");"],
    );
}

#[test]
fn a_method_of_a_related_class_is_not_overridden_by_its_types() {
    let reason = "would override";
    for (source, parameters) in [
        // The subclass has `String` for `T`, which erases to `Object`.
        (
            "class B<T> { void f(T t) {} }
class C extends B<String> { void g(String s) {} }",
            "#0",
        ),
        (
            "class B<T> { void f(int i) {} }
class C extends B<String> { void g(java.util.List<String> s) {} }",
            "#0 java.util.List<T> t",
        ),
        // The two are one method only in a class that inherits both.
        (
            "class B<T> { public void f(T t) {} }
interface I { void g(String s); }
abstract class C extends B<String> implements I {}",
            "#0",
        ),
        (
            "class B { void f(int i) {} }
class C extends B { void g(int[] i) {} }",
            "#0 int... i",
        ),
        // Whether the subclass overrides it isn't known.
        (
            "class B<T> { void f(T t) {} }
class C extends B<Missing> { void g(String s) {} }",
            "#0",
        ),
    ] {
        let answers = &[("name", "g"), ("parameters", parameters)];
        assert_refuses("B.java", source, "f(", answers, reason);
    }
    for source in [
        // A type variable of its own makes it another method, and the two
        // have different erasures.
        "class C extends B<String> { <U> void f(String s) {} }
class B<T> { void g(T t) {} }",
        "class C extends B<String> { void f(Integer s) {} }
class B<T> { void g(T t) {} }",
    ] {
        assert_changes(
            "B.java",
            source,
            "f(",
            &[("name", "g")],
            &["g(T t)", "void g("],
        );
    }
}

#[test]
fn an_overload_that_wins_no_call_is_added() {
    for (source, needle, expected) in [
        // `f(int)` is more specific than the new `f(long)`.
        (
            "class B {
    void f(int a) {}
    void g(long a) {}
    void h() { f(1); }
}",
            "g(long",
            "void f(long a)",
        ),
        (
            "class B {
    void f(Object a, String b) {}
    void g(String a, Object b) {}
    void h(Object o) { f(o, \"b\"); }
}",
            "g(String",
            "void f(String a, Object b)",
        ),
        // The class around the call declares the method that it means.
        (
            "class B {
    void g(int i) {}
    class C {
        void f(String s) {}
        void h() { f(\"x\"); }
    }
}",
            "g(int",
            "void f(int i)",
        ),
        (
            "public class B { public void g(int i) {} }
// file: K.kt
fun B.f(s: String) {}
fun k(b: B) { b.f(\"x\") }",
            "g(int",
            "void f(int i)",
        ),
    ] {
        assert_changes("B.java", source, needle, &[("name", "f")], &[expected]);
    }
}

/// A class before the `::` starts a search for a method that takes every
/// argument, and one for a method that is called on the first (JLS 15.13.1).
#[test]
fn a_reference_through_a_class_searches_twice() {
    let java = |members: &str, function: &str, reference: &str| {
        format!(
            "class B<T> {{ {members} }}
class C {{ interface I {{ void m({function}); }} I i = {reference}; }}"
        )
    };
    let kotlin = |members: &str, code: &str| {
        format!("public class B {{ {members} }}\n// file: K.kt\n{code}")
    };
    for (source, needle) in [
        (
            java(
                "void f(String s) {} static void g(B b, String s) {}",
                "B b, String s",
                "B::f",
            ),
            "g(B",
        ),
        (
            java(
                "static void f(B b, String s) {} void g(String s) {}",
                "B b, String s",
                "B::f",
            ),
            "g(String",
        ),
        (
            java(
                "void f(Object a, String b) {} void g(String a, Object b) {}",
                "B<String> r, String a, String b",
                "B<String>::f",
            ),
            "g(String",
        ),
        // Kotlin takes the static method, and a member before an extension.
        (
            kotlin(
                "public void f(String s) {} public static void g(B b, String s) {}",
                "val r: (B, String) -> Unit = B::f",
            ),
            "g(B",
        ),
        (
            kotlin(
                "public void g(int i) {}",
                "fun B.f(i: Int) {}\nval r: (B, Int) -> Unit = B::f",
            ),
            "g(int",
        ),
    ] {
        assert_refuses("B.java", &source, needle, &[("name", "f")], TAKEN);
    }
    for (source, needle, expected) in [
        // No instance method is called on a `String`.
        (
            java(
                "static void f(String a, String b) {} void g(String s) {}",
                "String a, String b",
                "B::f",
            ),
            "g(String",
            "void f(String s) {}",
        ),
        // An instance method takes its instance beside the arguments.
        (
            java(
                "void f(String s) {} void g(B b, String s) {}",
                "B b, String s",
                "B::f",
            ),
            "g(B",
            "void f(B b, String s) {}",
        ),
        (
            kotlin(
                "public static void f(B b, String s) {} public void g(String s) {}",
                "val r: (B, String) -> Unit = B::f",
            ),
            "g(String",
            "public void f(String s) {}",
        ),
        (
            kotlin(
                "public void g(String s) {}",
                "fun B.f(i: Int) {}\nval r: (B, Int) -> Unit = B::f",
            ),
            "g(String",
            "public void f(String s) {}",
        ),
    ] {
        assert_changes("B.java", &source, needle, &[("name", "f")], &[expected]);
    }
}

#[test]
fn a_kept_overload_keeps_its_references() {
    let answers = [
        ("parameters", "#0, boolean urgent = false"),
        ("keep_delegating_overload", "true"),
    ];
    for source in [
        "class B {
    interface I { void m(B b, String s); }
    void f(String s) {}
    I i = B::f;
}",
        "public class B { public void f(String s) {} }
// file: K.kt
val r: (B, String) -> Unit = B::f",
    ] {
        let kept = ["f(s, false);", "B::f"];
        assert_changes("B.java", source, "f(String", &answers, &kept);
    }
}

/// The reference can't follow the change, whatever else has the new name.
#[test]
fn a_reference_to_another_parameter_list_is_refused_as_one() {
    let answers = [("name", "g"), ("parameters", "#1, #0")];
    let source = "public class B { public void f(int i, String s) {} }
// file: K.kt
val r: (B, Int, String) -> Unit = B::f";
    let reason = "callable reference would change its signature";
    assert_refuses("B.java", source, "f(int", &answers, reason);
}
