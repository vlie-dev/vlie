// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls that an import or a typealias leads to another method than the
//! one that the change makes them mean.

use super::{assert_changes, assert_refuses};

const TAKEN: &str = "another overload of `f`";

#[test]
fn an_import_alias_keeps_its_method() {
    let source = |arguments: &str| {
        format!(
            "package p;
public class B {{
    public static void f(Object a, String b) {{}}
    public static void g(String a, Object b) {{}}
}}
// file: K.kt
import p.B.f as h
fun k(o: Any) {{ h({arguments}) }}"
        )
    };
    let answers = &[("name", "f")];
    assert_refuses(
        "p/B.java",
        &source("\"a\", \"b\""),
        "g(String",
        answers,
        TAKEN,
    );
    let expected = &["void f(String a, Object b)", "h(o, \"b\")"];
    assert_changes(
        "p/B.java",
        &source("o, \"b\""),
        "g(String",
        answers,
        expected,
    );

    // The alias of another class's method hides nothing that the class of the
    // call gets.
    let source = "package p;
public class B { public void g(int i) {} }
// file: p/S.java
package p;
public class S { public static void h(int i) {} }
// file: K.kt
import p.S.h as f
class K : p.B() { fun k() { f(1) } }";
    assert_refuses("p/B.java", source, "g(int", answers, TAKEN);
}

#[test]
fn a_static_import_keeps_its_method() {
    let source = |imports: &str, arguments: &str| {
        format!(
            "package q;
public class J {{ public static void g(String a, Object b) {{}} }}
// file: p/S.java
package p;
public class S {{ public static void f(Object a, String b) {{}} }}
// file: A.java
{imports}
class A {{ void h(Object o) {{ f({arguments}); }} }}"
        )
    };
    let answers = &[("name", "f")];
    let (both, one) = ("\"a\", \"b\"", "o, \"b\"");
    let stars = "import static p.S.*; import static q.J.*;";
    // The rewritten import of `g` hides each method that a star imports.
    let hiding = "import static p.S.*; import static q.J.g;";
    let single = "import static p.S.f; import static q.J.g;";
    for (imports, arguments) in [(stars, both), (hiding, both), (hiding, one), (single, both)] {
        let source = source(imports, arguments);
        assert_refuses("q/J.java", &source, "g(String", answers, TAKEN);
    }
    let named = "import static p.S.f; import static q.J.*;";
    for (imports, arguments) in [(stars, one), (single, one), (named, both)] {
        let source = source(imports, arguments);
        let call = format!("f({arguments});");
        let expected = &["void f(String a, Object b)", &call];
        assert_changes("q/J.java", &source, "g(String", answers, expected);
    }
}

#[test]
fn a_kotlin_import_of_a_static_method_keeps_its_method() {
    let source = |imports: &str, arguments: &str| {
        format!(
            "package q;
public class J {{ public static void g(String a, Object b) {{}} }}
// file: p/S.java
package p;
public class S {{ public static void f(Object a, String b) {{}} }}
// file: K.kt
{imports}
fun k(o: Any) {{ f({arguments}) }}"
        )
    };
    let answers = &[("name", "f")];
    let (both, one) = ("\"a\", \"b\"", "o, \"b\"");
    let stars = "import p.S.*\nimport q.J.*";
    let hiding = "import p.S.*\nimport q.J.g";
    for (imports, arguments) in [(stars, both), (hiding, both)] {
        let source = source(imports, arguments);
        assert_refuses("q/J.java", &source, "g(String", answers, TAKEN);
    }
    let named = "import p.S.f\nimport q.J.*";
    // Kotlin goes on to the next scope where no method of one applies.
    for (imports, arguments) in [(stars, one), (hiding, one), (named, both)] {
        let source = source(imports, arguments);
        let call = format!("f({arguments})");
        let expected = &["void f(String a, Object b)", &call];
        assert_changes("q/J.java", &source, "g(String", answers, expected);
    }
}

#[test]
fn a_call_through_a_typealias_keeps_its_constructor() {
    let source = |code: &str| {
        format!(
            "package p;
public class B {{
    public B(Object a, String b) {{}}
    public B(String a, int b, int c) {{}}
}}
// file: A.kt
typealias X = p.B
typealias Y = X
// file: K.kt
fun j(o: Any) {{ {code} }}"
        )
    };
    let reason = "another overload of `B`";
    let answers = &[("parameters", "#0 String a, #1 Object b")];
    for call in [
        "X(\"a\", \"b\")",
        "Y(\"a\", \"b\")",
        "object : X(\"a\", \"b\") {}",
    ] {
        assert_refuses("p/B.java", &source(call), "B(String", answers, reason);
    }
    let expected = &["B(String a, Object b)", "X(o, \"b\")"];
    assert_changes(
        "p/B.java",
        &source("X(o, \"b\")"),
        "B(String",
        answers,
        expected,
    );
}

#[test]
fn a_call_through_a_typealias_gets_the_new_arguments() {
    let source = "package p;
public class B { public B(String a, int b) {} }
// file: A.kt
typealias X = p.B
typealias Y = X
// file: K.kt
fun k() { X(\"a\", 1); Y(\"b\", 2) }
fun j() { val make = ::X }";
    let answers = &[("parameters", "#1, #0")];
    assert_refuses(
        "p/B.java",
        source,
        "B(String",
        answers,
        "callable reference",
    );
    let source = source.replace("fun j() { val make = ::X }", "");
    let expected = &["B(int b, String a)", "X(1, \"a\")", "Y(2, \"b\")"];
    assert_changes("p/B.java", &source, "B(String", answers, expected);
}

#[test]
fn a_call_through_a_generic_typealias_gains_and_loses_an_argument() {
    let source = "package p;
public class B<T> { public B(T a, int b) {} }
// file: A.kt
typealias X<E> = p.B<E>
typealias Y = X<String>
// file: K.kt
fun k() { X(\"a\", 1); X<Int>(3, 4); Y(\"b\", 2) }";
    let cases: [(&str, &[&str]); 2] = [
        (
            "#0, #1, String c = \"c\"",
            &[
                "B(T a, int b, String c)",
                "X(\"a\", 1, \"c\")",
                "X<Int>(3, 4, \"c\")",
                "Y(\"b\", 2, \"c\")",
            ],
        ),
        ("#0", &["B(T a)", "X(\"a\")", "X<Int>(3)", "Y(\"b\")"]),
    ];
    for (parameters, expected) in cases {
        let answers = &[("parameters", parameters)];
        assert_changes("p/B.java", source, "B(T", answers, expected);
    }
}
