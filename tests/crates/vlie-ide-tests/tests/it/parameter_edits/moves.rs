// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn a_moved_parameter_takes_its_arguments_along() {
    let source = |parameters: &str, first: &str, second: &str| {
        format!(
            "package p;
public class Box {{
    public static int of({parameters}, long c) {{ return a; }}
    int own() {{ return of({first}, 3L); }}
}}
// file: use.kt
package q
import p.Box
fun use(): Int = Box.of({second}, 4L)"
        )
    };
    let before = source("int a, String b", "1, \"x\"", "2, \"y\"");
    let after = source("String b, int a", "\"x\", 1", "\"y\", 2");
    check("Box.java", &before, "a, ", RIGHT, &after);
    check("Box.java", &before, "b, ", LEFT, &after);
}

#[test]
fn named_kotlin_arguments_stay_and_positional_ones_beside_them_are_named() {
    let source = |parameters: &str, calls: &str| {
        format!("fun f({parameters}, c: Int, d: () -> Unit) {{}}\nfun g() {{\n{calls}\n}}")
    };
    check(
        "a.kt",
        &source(
            "a: Int, b: String",
            "    f(1, \"x\", 3) { }
    f(a = 1, b = \"x\", c = 3) { }
    f(b = \"x\", a = 1, c = 3, d = { })
    f(a = 1, \"x\", 3) { }
    f(1, b = \"x\", 3, { })
    f(1, \"x\", c = 3) { }",
        ),
        "a: Int",
        RIGHT,
        &source(
            "b: String, a: Int",
            "    f(\"x\", 1, 3) { }
    f(a = 1, b = \"x\", c = 3) { }
    f(b = \"x\", a = 1, c = 3, d = { })
    f(a = 1, b = \"x\", c = 3) { }
    f(a = 1, b = \"x\", c = 3, d = { })
    f(\"x\", 1, c = 3) { }",
        ),
    );
}

#[test]
fn a_kotlin_call_keeps_its_evaluation_order_with_names() {
    let source = |parameters: &str, call: &str| {
        format!("fun n() = 1\nfun f({parameters}, c: Int) {{}}\nfun g() {{ f({call}) }}")
    };
    check(
        "a.kt",
        &source("a: Int, b: Int", "n(), n(), 3"),
        "a: Int",
        RIGHT,
        &source("b: Int, a: Int", "a = n(), b = n(), c = 3"),
    );
}

#[test]
fn a_java_call_whose_order_matters_is_refused() {
    let source = |arguments: &str| {
        format!(
            "class A {{ int size; int n() {{ return size++; }} void f(int a, int b) {{}} void g(int k, Integer boxed) {{ f({arguments}); }} }}"
        )
    };
    for arguments in [
        "n(), n()",
        "size, n()",
        "k, k++",
        "boxed, n()",
        "n(), 1 / k",
    ] {
        refused(
            "A.java",
            &source(arguments),
            "a, ",
            RIGHT,
            &Refusal::EvaluationOrder,
        );
    }
    for (before, after) in [
        ("1, n()", "n(), 1"),
        ("k, n()", "n(), k"),
        ("size, k++", "k++, size"),
        ("1 / k, size", "size, 1 / k"),
    ] {
        check(
            "A.java",
            &source(before),
            "a, ",
            RIGHT,
            &source(after).replace("int a, int b", "int b, int a"),
        );
    }
}

#[test]
fn a_trailing_lambda_moves_into_the_parentheses() {
    let source = |parameters: &str, calls: &str| {
        format!("fun n() = 1\nfun f({parameters}) {{}}\nfun g() {{\n{calls}\n}}")
    };
    check(
        "a.kt",
        &source(
            "a: Int, b: () -> Unit",
            "    f(1) { g() }\n    f(n()) { g() }\n    f(a = 1) { g() }\n    f(1, { g() })\n    f(f(2) { }.hashCode()) { f(3) { } }",
        ),
        "a: Int",
        RIGHT,
        &source(
            "b: () -> Unit, a: Int",
            "    f({ g() }, 1)\n    f({ g() }, n())\n    f(a = 1, b = { g() })\n    f({ g() }, 1)\n    f({ f({ }, 3) }, f({ }, 2).hashCode())",
        ),
    );
}

#[test]
fn a_nested_call_moves_its_own_arguments() {
    check(
        "A.java",
        "class A { static int f(int a, int b) { return a - b; } int g() { return f(1, f(2, 3)); } }",
        "a, ",
        RIGHT,
        "class A { static int f(int b, int a) { return a - b; } int g() { return f(f(3, 2), 1); } }",
    );
}

#[test]
fn a_receiver_parameter_and_an_extension_receiver_stay_first() {
    check(
        "A.java",
        "class A { void f(A this, int a, long b) {} void g() { f(1, 2L); } }",
        "a, ",
        RIGHT,
        "class A { void f(A this, long b, int a) {} void g() { f(2L, 1); } }",
    );
    assert_eq!(
        titles(
            "A.java",
            "class A { void f(A this, int a, long b) { b = a; } }",
            "a, "
        ),
        ["Move parameter 'a' right"]
    );
    check(
        "a.kt",
        "package p\nfun String.f(a: Int, b: Long) = \"\"\n// file: U.java\nclass U { void g() { p.AKt.f(\"\", 1, 2L); } }",
        "a: Int",
        RIGHT,
        "package p\nfun String.f(b: Long, a: Int) = \"\"\n// file: U.java\nclass U { void g() { p.AKt.f(\"\", 2L, 1); } }",
    );
}

#[test]
fn a_script_function_moves_its_parameters() {
    check(
        "a.kts",
        "class A { fun f(a: Int, b: String) {} }\nA().f(1, \"x\")",
        "a: Int",
        RIGHT,
        "class A { fun f(b: String, a: Int) {} }\nA().f(\"x\", 1)",
    );
}

#[test]
fn a_quoted_name_is_written_quoted() {
    check(
        "a.kt",
        "fun f(`in`: Int, b: Int) {}\nfun g(x: Int) { f(1, b = x) }",
        "`in`",
        RIGHT,
        "fun f(b: Int, `in`: Int) {}\nfun g(x: Int) { f(`in` = 1, b = x) }",
    );
}

/// `x.size` compiles only after the argument that proves `x` isn't null.
#[test]
fn an_argument_stays_behind_the_one_that_proves_its_type() {
    let source = |parameters: &str, arguments: &str| {
        format!(
            "class A(val size: Int, val next: A?)
fun f({parameters}) {{}}
fun g(x: A?, y: A) {{
    f({arguments})
}}"
        )
    };
    for (before, after) in [
        ("x!!, x.size", "b = x!!, c = x.size"),
        (
            "requireNotNull(x), x.size",
            "b = requireNotNull(x), c = x.size",
        ),
        ("y.next!!, y.next.size", "b = y.next!!, c = y.next.size"),
        ("x!!, y.size", "y.size, x!!"),
    ] {
        check(
            "a.kt",
            &source("b: Any, c: Int", before),
            "b: Any",
            RIGHT,
            &source("c: Int, b: Any", after),
        );
    }
    refused(
        "a.kt",
        &source("b: Any, c: Any", "x!!, x.next!!"),
        "c: Any",
        REMOVE,
        &Refusal::EvaluationOrder,
    );
}

#[test]
fn a_comment_before_a_named_argument_is_no_part_of_its_name() {
    let source = |parameters: &str, arguments: &str| {
        format!("fun f({parameters}) {{}}\nfun g() {{ f({arguments}) }}")
    };
    check(
        "a.kt",
        &source("a: Int, b: Int", "/* one */ a = 1, /* two */ b = 2"),
        "a: Int",
        REMOVE,
        &source("b: Int", "/* two */ b = 2"),
    );
    check(
        "a.kt",
        &source("a: Int, b: Int", "\n    // one\n    a = 1,\n    b = 2"),
        "a: Int",
        RIGHT,
        &source("b: Int, a: Int", "\n    // one\n    a = 1,\n    b = 2"),
    );
}

/// The space before a call is part of its node and touches the class before
/// it, whose private overload the call doesn't reach.
#[test]
fn a_call_after_a_local_class_is_not_inside_it() {
    let source = |function: &str, java: &str, kotlin: &str| {
        format!(
            "open class A {{ @JvmOverloads fun {function} {{}} }}
class K : A() {{
    fun g() {{
        class L {{ private fun f(c: String) {{}} }}
        {kotlin}
    }}
}}
// file: U.java
class U extends A {{
    void g() {{
        class L {{ private void f(String c) {{}} }}
        {java}
    }}
}}"
        )
    };
    check(
        "a.kt",
        &source(
            "f(a: Int = 1, vararg c: String)",
            "f(2, \"x\");",
            "f(2, \"x\")",
        ),
        "a: Int",
        REMOVE,
        &source("f(vararg c: String)", "f(\"x\");", "f(\"x\")"),
    );
}
