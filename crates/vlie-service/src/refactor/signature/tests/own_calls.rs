// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls and method references of the changed method beside the other
//! methods of its new name, and the calls around a method reference.

use super::{Answers, assert_changes, assert_refuses};

#[test]
fn a_call_keeps_the_changed_method_where_it_is_the_better_one() {
    for (source, needle, answers, expected) in [
        (
            "class B {
    void g(int a, String b) {}
    void f(String a, int b) {}
    void h() { g(1, \"x\"); }
}",
            "g(int",
            ("name", "f"),
            "f(1, \"x\");",
        ),
        (
            "class B {
    void f(int a) {}
    void f(String a, int b) {}
    void h() { f(1); }
}",
            "f(int",
            ("parameters", "#0, int b = 2"),
            "f(1, 2);",
        ),
        (
            "class B {
    B(int a) {}
    B(String a, int b) {}
    static B make() { return new B(1); }
}",
            "B(int",
            ("parameters", "#0, int b = 2"),
            "new B(1, 2)",
        ),
        // The more specific one of two that take the call.
        (
            "class B {
    void g(String a) {}
    void f(Object a) {}
    void h() { g(\"x\"); }
}",
            "g(String",
            ("name", "f"),
            "f(\"x\");",
        ),
        (
            "class B {
    void f(String a, int b) {}
    void f(long a, String b) {}
    void h() { f(\"x\", 1); }
}",
            "f(String",
            ("parameters", "#1, #0"),
            "f(1, \"x\");",
        ),
        // Kotlin prefers `Int` for a constant.
        (
            "public class B {
    public void g(int a) {}
    public void f(long a) {}
}
// file: K.kt
fun k(b: B) { b.g(1) }",
            "g(int",
            ("name", "f"),
            "b.f(1)",
        ),
        (
            "public class B {
    public void f(Object a) {}
    public void f(String a, int b) {}
}
// file: K.kt
fun k(b: B, o: Any) { b.f(o) }",
            "f(Object",
            ("parameters", "#0, String b = \"y\""),
            "b.f(o, \"y\")",
        ),
    ] {
        assert_changes("B.java", source, needle, &[answers], &[expected]);
    }
}

#[test]
fn a_call_that_moves_to_another_overload_is_refused() {
    let cases: [(&str, &str, Answers<'_>); 9] = [
        (
            "class B {
    void g(Object a) {}
    void f(String a) {}
    void h() { g(\"x\"); }
}",
            "g(Object",
            &[("name", "f")],
        ),
        (
            "class B {
    void g(String a, Object b) {}
    void f(Object a, String b) {}
    void h() { g(\"a\", \"b\"); }
}",
            "g(String",
            &[("name", "f")],
        ),
        (
            "class B {
    void f(Object a, int b) {}
    void f(String a) {}
    void h() { f(\"x\", 1); }
}",
            "f(Object",
            &[("parameters", "#0")],
        ),
        (
            "class B {
    void f(Object a) {}
    void f(Object a, String b) {}
    void h() { f(\"x\"); }
}",
            "f(Object a) ",
            &[("parameters", "#0, Object b = \"y\"")],
        ),
        (
            "class B {
    void f(String a, int b) {}
    void f(int a, String b) {}
    void h() { f(\"x\", 1); }
}",
            "f(String",
            &[("parameters", "#1 long b, #0")],
        ),
        (
            "class B {
    void f(Object a) {}
    static class C extends B { void g(String a) {} }
    void h(C c) { c.f(\"x\"); }
}",
            "f(Object",
            &[("name", "g")],
        ),
        (
            "public class B {
    public void g(long a) {}
    public void f(int a) {}
}
// file: K.kt
fun k(b: B) { b.g(1) }",
            "g(long",
            &[("name", "f")],
        ),
        // The kept overload is a sibling of the call on `super`.
        (
            "class B { void f(Object a, String b) {} }
class C extends B {
    @Override void f(Object a, String b) { super.f(\"a\", b); }
}",
            "f(Object",
            &[
                ("parameters", "#1, #0"),
                ("keep_delegating_overload", "true"),
            ],
        ),
        (
            "import static p.S.*;
import static q.J.*;
class A { void h() { g(\"a\", \"b\"); } }
// file: p/S.java
package p;
public class S { public static void f(Object a, String b) {} }
// file: q/J.java
package q;
public class J { public static void g(String a, Object b) {} }",
            "g(\"a",
            &[("name", "f")],
        ),
    ];
    for (source, needle, answers) in cases {
        assert_refuses("B.java", source, needle, answers, "another overload of");
    }
}

#[test]
fn a_reference_means_the_changed_method_beside_an_overload() {
    let source = |parameter: &str| {
        format!(
            "class B {{
    interface I {{ void a(String s); }}
    void g(Object o) {{}}
    void f({parameter} p) {{}}
    I i = this::g;
}}"
        )
    };
    let answers = &[("name", "f")];
    let reason = "another overload of `f`";
    assert_refuses("B.java", &source("String"), "g(Object", answers, reason);
    let expected = &["void f(Object o)", "I i = this::f;"];
    assert_changes("B.java", &source("int"), "g(Object", answers, expected);

    let source = |parameters: &str| {
        format!(
            "public class B {{
    public void g(Object o) {{}}
    public void f({parameters}) {{}}
}}
// file: K.kt
fun k(b: B) {{ val x: (String) -> Unit = b::g }}"
        )
    };
    assert_refuses("B.java", &source("String p"), "g(Object", answers, reason);
    let expected = &["void f(Object o)", "= b::f"];
    assert_changes("B.java", &source("int p"), "g(Object", answers, expected);
}

/// A reference to one of several methods says nothing about its parameters to
/// the choice of the method that takes it (JLS 15.13.1, 15.12.2.2).
#[test]
fn a_call_around_a_reference_keeps_its_method() {
    let java = |other: &str| {
        format!(
            "class B {{
    interface I {{ void a(int i); }}
    interface S {{ void a(String s); }}
    void m(I i) {{}}
    {other}
    void f(int i) {{}}
    void g(boolean b) {{}}
    void h() {{ m(this::f); }}
}}"
        )
    };
    let two = java("void m(S s) {}");
    let one = java("");
    // The method gets an overload, or becomes one.
    for (needle, name, expected) in [
        ("g(boolean", "f", "m(this::f);"),
        ("f(int", "g", "m(this::g);"),
    ] {
        let reason = format!("another overload of `{name}`");
        assert_refuses("B.java", &two, needle, &[("name", name)], &reason);
        assert_changes("B.java", &one, needle, &[("name", name)], &[expected]);
    }

    let kotlin = |parameters: &str| {
        format!(
            "public class B {{
    public void f(int i) {{}}
    public void g({parameters}) {{}}
}}
// file: K.kt
fun m(x: (Int) -> Unit) {{}}
fun m(x: (String, Int) -> Unit) {{}}
fun k(b: B) {{ m(b::f) }}"
        )
    };
    let reason = "another overload of `f`";
    let answers = &[("name", "f")];
    assert_refuses("B.java", &kotlin("String s, int i"), "g(", answers, reason);
    assert_changes("B.java", &kotlin("boolean b"), "g(", answers, &["m(b::f)"]);
}

#[test]
fn a_constructor_call_of_any_form_keeps_the_changed_constructor() {
    let class = "public class B {
    public B(int a) {}
    public B(String a, String b) {}
    B() { this(1); }
}
class C extends B { C() { super(3); } }
// file: K.kt
class K : B(4)
class L : B { constructor() : super(5) }";
    let answers = &[("parameters", "#0, String b = \"b\"")];
    let expected = &[
        "this(1, \"b\");",
        "super(3, \"b\");",
        "B(4, \"b\")",
        "super(5, \"b\")",
    ];
    assert_changes("B.java", class, "B(int", answers, expected);

    let answers = &[("parameters", "#0, int b = 2")];
    let constants = "enum E { X(1), Y(\"y\", 1); E(int a) {} E(String a, int b) {} }";
    let expected = &["X(1, 2), Y(\"y\", 1)"];
    assert_changes("E.java", constants, "E(int", answers, expected);
    let answers = &[("parameters", "#0, String b = \"b\"")];
    let constants = "enum E { X(1); E(Object a) {} E(int a, String b) {} }";
    let reason = "another overload of `E`";
    assert_refuses("E.java", constants, "E(Object", answers, reason);
}

/// Kotlin looks at the methods of its package after those that an import
/// names, and before those of a whole class.
#[test]
fn an_imported_method_keeps_its_calls_beside_a_function_of_the_package() {
    let source = |import: &str, parameter: &str| {
        format!(
            "package p;
public class S {{ public static void g(Object a) {{}} }}
// file: K.kt
package q
import p.S.{import}
fun f(a: {parameter}) {{}}
fun k() {{ g(\"x\") }}"
        )
    };
    let answers = &[("name", "f")];
    for (import, parameter) in [("g", "String"), ("*", "Int")] {
        let source = source(import, parameter);
        assert_changes("p/S.java", &source, "g(Object", answers, &["f(\"x\")"]);
    }
    let source = source("*", "String");
    let reason = "another overload of `f`";
    assert_refuses("p/S.java", &source, "g(Object", answers, reason);
}
