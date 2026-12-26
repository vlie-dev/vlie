// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// The issue's first acceptance criterion.
#[test]
fn a_java_parameter_leaves_every_java_and_kotlin_call() {
    check(
        "Box.java",
        "package p;
public class Box {
    public static int size(int width, String unused, int height) { return width * height; }
    int own() { return size(1, \"a\", 2); }
}
// file: User.java
package q;
import static p.Box.size;
import p.Box;
class User {
    int next() { return 1; }
    int f() {
        Box.size(1, name(), 2);
        return size(3, null, 4) + Box.size(next(), \"b\", next());
    }
    String name() { return \"n\"; }
}
// file: use.kt
package r
import p.Box
fun name(): String = \"n\"
fun use(): Int {
    val area = Box.size(1, name(), 2)
    return area + Box.size(3, \"c\", 4)
}",
        "unused",
        REMOVE,
        "package p;
public class Box {
    public static int size(int width, int height) { return width * height; }
    int own() { return size(1, 2); }
}
// file: User.java
package q;
import static p.Box.size;
import p.Box;
class User {
    int next() { return 1; }
    int f() {
        name();
        Box.size(1, 2);
        return size(3, 4) + Box.size(next(), next());
    }
    String name() { return \"n\"; }
}
// file: use.kt
package r
import p.Box
fun name(): String = \"n\"
fun use(): Int {
    name()
    val area = Box.size(1, 2)
    return area + Box.size(3, 4)
}",
    );
}

#[test]
fn a_kotlin_parameter_leaves_every_java_and_kotlin_call() {
    check(
        "lib.kt",
        "package p
fun String.pad(unused: Int, width: Int): Int = length + width
fun own(): Int = \"a\".pad(1, 2) + \"b\".pad(width = 2, unused = 1)
// file: User.java
package q;
import p.LibKt;
class User {
    int next() { return 1; }
    void f() {
        LibKt.pad(\"a\", next(), 2);
        LibKt.pad(\"b\", 1, 2);
    }
}
// file: use.kt
package r
import p.pad as fill
fun next(): Int = 1
fun use() {
    \"a\".fill(next(), 2)
    \"b\".fill(unused = 1, width = 2)
}",
        "unused",
        REMOVE,
        "package p
fun String.pad(width: Int): Int = length + width
fun own(): Int = \"a\".pad(2) + \"b\".pad(width = 2)
// file: User.java
package q;
import p.LibKt;
class User {
    int next() { return 1; }
    void f() {
        next();
        LibKt.pad(\"a\", 2);
        LibKt.pad(\"b\", 2);
    }
}
// file: use.kt
package r
import p.pad as fill
fun next(): Int = 1
fun use() {
    next()
    \"a\".fill(2)
    \"b\".fill(width = 2)
}",
    );
}

#[test]
fn an_argument_without_side_effects_is_dropped() {
    for dropped in [
        "1",
        "-1",
        "count",
        "count + 2",
        "count / 2",
        "this.size",
        "LIMIT",
        "A.LIMIT",
        "(count > 1 ? 2 : 3)",
        "(int) 2L",
    ] {
        let source = |argument: &str, first: &str| {
            format!(
                "class A {{
    static final int LIMIT = 1;
    int size;
    void f({first}int b) {{}}
    void g(int count) {{
        f({argument}2);
    }}
}}"
            )
        };
        check(
            "A.java",
            &source(&format!("{dropped}, "), "int a, "),
            "a, ",
            REMOVE,
            &source("", ""),
        );
    }
    for dropped in [
        "count",
        "count * 2",
        "\"$count of ${LIMIT}\"",
        "LIMIT",
        "a.size",
        "{ next() }",
        "a::next",
        "if (count > 1) 2 else 3",
        "count as? String",
        "null",
    ] {
        let source = |argument: &str, first: &str| {
            format!(
                "const val LIMIT = 1
class A(val size: Int) {{ fun next(): Int = 1 }}
fun f({first}b: Int) {{}}
fun g(count: Int, a: A) {{
    f({argument}2)
}}"
            )
        };
        check(
            "a.kt",
            &source(&format!("{dropped}, "), "x: Any?, "),
            "x: Any",
            REMOVE,
            &source("", ""),
        );
    }
}

#[test]
fn an_argument_with_side_effects_becomes_a_statement() {
    let java = |argument: &str, first: &str, statement: &str| {
        format!(
            "class A {{
    int size;
    int next() {{ return 1; }}
    void f({first}int b) {{}}
    void g(int count, Integer boxed) {{
        {statement}f({argument}2);
    }}
}}"
        )
    };
    for kept in [
        "next()",
        "this.next()",
        "new A().next()",
        "count++",
        "++count",
        "count = 2",
        "size = 2",
        "Math.abs(count)",
    ] {
        check(
            "A.java",
            &java(&format!("{kept}, "), "int a, ", ""),
            "a, ",
            REMOVE,
            &java("", "", &format!("{kept};\n        ")),
        );
    }
    check(
        "A.java",
        &java("(next()), ", "int a, ", ""),
        "a, ",
        REMOVE,
        &java("", "", "next();\n        "),
    );
    let kotlin = |argument: &str, first: &str, statement: &str| {
        format!(
            "class A {{ var size = 1; val lazy: Int get() = 2; operator fun plus(o: Int): A = this }}
fun next(): Int = 1
infix fun Int.mark(other: Int): Int = other
fun f({first}b: Int) {{}}
fun g(count: Int?, a: A) {{
    {statement}f({argument}2)
}}"
        )
    };
    for kept in [
        "next()",
        "count!!",
        "a.lazy",
        "a + 1",
        "1 mark 2",
        "count ?: return",
        "count as Int",
        "\"$a\"",
        "listOf(1)",
        "listOf<Int>()",
    ] {
        check(
            "a.kt",
            &kotlin(&format!("{kept}, "), "x: Any?, ", ""),
            "x: Any",
            REMOVE,
            &kotlin("", "", &format!("{kept}\n    ")),
        );
    }
}

#[test]
fn a_statement_on_the_line_of_another_stays_on_it() {
    check(
        "A.java",
        "class A { int n() { return 1; } void f(int a) {} void g() { n(); f(n()); } }",
        "a) {}",
        REMOVE,
        "class A { int n() { return 1; } void f() {} void g() { n(); n(); f(); } }",
    );
    check(
        "a.kt",
        "fun n() = 1\nfun f(a: Int) {}\nfun g() { n(); f(n()) }\nval h = { f(n()) }",
        "a: Int",
        REMOVE,
        "fun n() = 1\nfun f() {}\nfun g() { n(); n(); f() }\nval h = { n(); f() }",
    );
}

#[test]
fn a_statement_goes_before_the_whole_statement_of_the_call() {
    let source = |a: &str, call: &str, before: &str| {
        format!(
            "class A {{
    int n() {{ return 1; }}
    int f({a}int b) {{ return b; }}
    int g(int[] all, int k) {{
        {before}{call}
        return 0;
    }}
}}"
        )
    };
    for (call, edited) in [
        ("int x = f(n(), 1) + n();", "int x = f(1) + n();"),
        ("if (f(n(), 1) > 0) n();", "if (f(1) > 0) n();"),
        ("k = 1 + f(n(), 1);", "k = 1 + f(1);"),
        ("Math.abs(f(n(), 1));", "Math.abs(f(1));"),
        (
            "int x = f(n(), 1) > 0 && n() > 0 ? 1 : 2;",
            "int x = f(1) > 0 && n() > 0 ? 1 : 2;",
        ),
        (
            "switch (f(n(), 1)) { default: }",
            "switch (f(1)) { default: }",
        ),
    ] {
        check(
            "A.java",
            &source("int a, ", call, ""),
            "a, ",
            REMOVE,
            &source("", edited, "n();\n        "),
        );
    }
}

#[test]
fn an_argument_without_a_place_for_its_statement_is_refused() {
    let source = |body: &str| {
        format!(
            "class A {{
    A(int x) {{}}
    int n() {{ return 1; }}
    static int s() {{ return 1; }}
    static int f(int a, int b) {{ return b; }}
    {body}
}}"
        )
    };
    for body in [
        "int x = f(s(), 1);",
        "A() { this(f(s(), 1)); }",
        "void g(boolean c) { if (c) f(s(), 1); }",
        "void g(boolean c) { while (f(s(), 1) > 0) {} }",
        "void g(boolean c) { for (int i = f(s(), 1); i > 0; i--) {} }",
        "void g(boolean c) { boolean d = c && f(s(), 1) > 0; }",
        "void g(boolean c) { int d = c ? f(s(), 1) : 2; }",
        "void g() { Runnable r = () -> f(s(), 1); }",
        "void g() { int c = 1, d = f(c++, 1); }",
        "int g(int c) { return switch (c) { default -> f(s(), 1); }; }",
    ] {
        refused(
            "A.java",
            &source(body),
            "a, ",
            REMOVE,
            &Refusal::NoStatementBefore,
        );
    }
    for body in [
        "fun g(a: A?) = a?.f(n())",
        "fun g(a: A?) { a?.f(n()) }",
        "fun g(a: A) = a.f(n())",
        "fun g(a: A) { if (a == a) a.f(n()) }",
        "fun g(a: A) { while (true) a.f(n()) }",
        "fun g(a: A?) { val x = a ?: a!!.f(n()) }",
        "fun g(a: A, b: Boolean) { val x = b && a.f(n()) }",
        "class B(a: A) { val x = a.f(n()) }",
    ] {
        refused(
            "a.kt",
            &format!("class A {{ fun f(x: Int) = true }}\nfun n() = 1\n{body}"),
            "x: Int",
            REMOVE,
            &Refusal::NoStatementBefore,
        );
    }
}

#[test]
fn a_changed_evaluation_order_is_refused() {
    let source = |call: &str| {
        format!(
            "class A {{
    int size;
    A me() {{ return this; }}
    int n() {{ return 1; }}
    int f(int b, int a) {{ return b; }}
    void g(int k, A other) {{
        {call}
    }}
}}"
        )
    };
    for call in [
        "f(n(), n());",
        "f(size, n());",
        "f(k, k++);",
        "f(other.size, n());",
        "me().f(1, n());",
        "int x = n() + f(1, n());",
        "size += f(1, n());",
        "Math.max(size, f(1, n()));",
    ] {
        refused(
            "A.java",
            &source(call),
            "a) { return b",
            REMOVE,
            &Refusal::EvaluationOrder,
        );
    }
    // Nothing tells the order of these apart.
    for (call, edited) in [
        ("f(k, n());", "n();\n        f(k);"),
        ("other.f(1, n());", "n();\n        other.f(1);"),
        ("f(size, k++);", "k++;\n        f(size);"),
    ] {
        check(
            "A.java",
            &source(call),
            "a) { return b",
            REMOVE,
            &source(edited).replace("int b, int a", "int b"),
        );
    }
}

/// `x.<A>f(..)` holds `x` where `x.f(..)` holds `x.f`.
#[test]
fn a_receiver_before_type_arguments_is_read_first() {
    let source = |a: &str, call: &str| {
        format!(
            "class A {{
    A box;
    int n() {{ box = null; return 1; }}
    <T> int f(int b{a}) {{ return b; }}
    void g(A other) {{
        {call}
    }}
}}"
        )
    };
    for call in [
        "this.box.<String>f(1, n());",
        "other.box.<String>f(1, n());",
        "this.box.f(1, n());",
    ] {
        refused(
            "A.java",
            &source(", int a", call),
            "a) { return b",
            REMOVE,
            &Refusal::EvaluationOrder,
        );
    }
    for (call, edited) in [
        (
            "this.<String>f(1, n());",
            "n();\n        this.<String>f(1);",
        ),
        (
            "other.<String>f(1, n());",
            "n();\n        other.<String>f(1);",
        ),
    ] {
        check(
            "A.java",
            &source(", int a", call),
            "a) { return b",
            REMOVE,
            &source("", edited),
        );
    }
}

#[test]
fn a_variable_written_by_code_of_a_class_is_not_a_plain_write() {
    let java = |a: &str, call: &str| {
        format!(
            "class A {{
    int size;
    void f(int b{a}) {{}}
    void g(String s, Object x, int k, Integer boxed) {{
        {call}
    }}
}}"
        )
    };
    for call in ["f(size, s += x);", "f(size, x += s);"] {
        refused(
            "A.java",
            &java(", Object a", call),
            "a) {}",
            REMOVE,
            &Refusal::EvaluationOrder,
        );
    }
    for (kept, edited) in [
        ("s += k", "s += k;\n        f(size);"),
        ("k += 2", "k += 2;\n        f(size);"),
        ("k /= k", "k /= k;\n        f(size);"),
        ("boxed++", "boxed++;\n        f(size);"),
    ] {
        check(
            "A.java",
            &java(", Object a", &format!("f(size, {kept});")),
            "a) {}",
            REMOVE,
            &java("", edited),
        );
    }
    let kotlin = |a: &str, call: &str| {
        format!(
            "class Counter {{ operator fun inc(): Counter = this; operator fun dec(): Counter = this }}
class A(var size: Int)
fun f(b: Int{a}) {{}}
fun g(a: A) {{
    var counter = Counter()
    var k = 1
    {call}
}}"
        )
    };
    for written in ["counter++", "--counter"] {
        refused(
            "a.kt",
            &kotlin(", x: Any?", &format!("f(a.size, {written})")),
            "x: Any",
            REMOVE,
            &Refusal::EvaluationOrder,
        );
    }
    check(
        "a.kt",
        &kotlin(", x: Any?", "f(a.size, k++)"),
        "x: Any",
        REMOVE,
        &kotlin("", "k++\n    f(a.size)"),
    );
}

#[test]
fn unboxing_a_null_value_counts_as_a_throw() {
    let java = |a: &str, call: &str| {
        format!(
            "class A {{
    void f({a}) {{}}
    void g(int k, Integer boxed, Integer other, Long wide, Boolean flag, Object x) {{
        {call};
    }}
}}"
        )
    };
    for argument in [
        "boxed == k",
        "1 != boxed",
        "flag && k > 1",
        "k > 1 || flag",
        "flag ? 1 : 2",
        "k > 1 ? boxed : 2",
        "k > 1 ? 2 : boxed",
        "k > 1 ? boxed : wide",
    ] {
        refused(
            "A.java",
            &java("Object a", &format!("f({argument})")),
            "a) {}",
            REMOVE,
            &Refusal::NoStatement,
        );
    }
    for argument in [
        "boxed == null",
        "boxed == other",
        "k == 1",
        "k > 1 && k < 3",
        "k > 1 ? boxed : other",
        "k > 1 ? x : 2",
        "k > 1 ? null : 2",
        "k > 1 ? 1 : 2L",
    ] {
        check(
            "A.java",
            &java("Object a", &format!("f({argument})")),
            "a) {}",
            REMOVE,
            &java("", "f()"),
        );
    }
    // A Kotlin statement can be any expression.
    for kept in ["J.flag && true", "if (J.flag) 1 else 2"] {
        let kotlin = |a: &str, statement: &str, argument: &str| {
            format!(
                "fun f({a}) {{}}
fun g() {{
    {statement}f({argument})
}}
// file: J.java
public class J {{ public static Boolean flag; }}"
            )
        };
        check(
            "a.kt",
            &kotlin("a: Any?", "", kept),
            "a: Any",
            REMOVE,
            &kotlin("", &format!("{kept}\n    "), ""),
        );
    }
}

/// The type arguments of the value a call is made on aren't the call's own.
#[test]
fn a_kotlin_call_without_its_own_type_arguments_cannot_stand_alone() {
    let source = |a: &str, statement: &str, argument: &str| {
        format!(
            "class Box<T> {{
    fun <U> empty(): List<U> = listOf()
    fun <U> run(n: Int, block: () -> Unit): List<U> = listOf()
}}
fun <T> box(): Box<T> = Box<T>()
fun f({a}) {{}}
fun g() {{
    {statement}f({argument})
}}"
        )
    };
    for argument in ["box<Int>().empty()", "box<Int>().run(1) { }"] {
        refused(
            "a.kt",
            &source("a: List<Int>", "", argument),
            "a: List",
            REMOVE,
            &Refusal::NoStatement,
        );
    }
    for argument in [
        "box<Int>().empty<Int>()",
        "box<Int>().run<Int>(1) { }",
        "box<Int>().run<Int>(1, { })",
    ] {
        check(
            "a.kt",
            &source("a: List<Int>", "", argument),
            "a: List",
            REMOVE,
            &source("", &format!("{argument}\n    "), ""),
        );
    }
}

/// Two compilations read one file, whose calls are rewritten once.
#[test]
fn a_file_two_compilations_share_is_edited_once() {
    let lib = "package p\nfun pad(a: Int, b: Int) = b";
    let user =
        "package q\nimport p.pad\nimport p.pad as fill\nfun g() = fill(1, 2)\nfun h() = pad(1, 2)";
    let mut db = vlie_salsa::TestDb::new();
    let (lib_file, lib_id) = db.add_file_at("/w/src/p/Lib.kt", lib, Language::Kotlin);
    let (_, main) = db.add_file_at("/w/src/q/User.kt", user, Language::Kotlin);
    db.add_file_at("/w/src/q/User.kt", user, Language::Kotlin);
    db.seal_workspace();
    let at = TextRange::empty((lib.find("a: ").unwrap() as u32).into());
    let (_, data) = &RemoveParameter.offer_range(db.db(), lib_file, at)[0];
    let edit =
        crate::fixes::compute_fix(db.db(), lib_file, data, &FormatOptions::default()).unwrap();
    let edited: Vec<_> = edit.file_edits.iter().map(|edits| edits.file).collect();
    assert_eq!(edited, [lib_id, main]);
    assert_eq!(
        crate::transaction::apply(user, &edit.file_edits[1].edits),
        user.replace("(1, 2)", "(2)")
    );
}

#[test]
fn a_captured_kotlin_variable_counts_as_shared() {
    let source = |call: &str| {
        format!(
            "fun f(b: Int, a: Int) = b\nfun g(run: () -> Int) {{\n    var k = 1\n    val add = {{ k++ }}\n    var own = 1\n    own = 2\n    {call}\n}}"
        )
    };
    refused(
        "a.kt",
        &source("f(k, run())"),
        "a: Int",
        REMOVE,
        &Refusal::EvaluationOrder,
    );
    check(
        "a.kt",
        &source("f(own, run())"),
        "a: Int",
        REMOVE,
        &source("run()\n    f(own)").replace(", a: Int", ""),
    );
}

#[test]
fn an_argument_that_cannot_stand_alone_is_refused() {
    let source = |argument: &str| {
        format!(
            "class A {{ int size; void f(int a) {{}} void g(int[] all, int k, Integer boxed, A o, Object x) {{ f({argument}); }} }}"
        )
    };
    for argument in ["all[0]", "1 / k", "boxed", "o.size", "k + all[k]"] {
        refused(
            "A.java",
            &source(argument),
            "a) {}",
            REMOVE,
            &Refusal::NoStatement,
        );
    }
    refused(
        "a.kt",
        "fun f(a: List<Int>) {}\nfun g() { f(emptyList()) }",
        "a: List",
        REMOVE,
        &Refusal::NoStatement,
    );
}

#[test]
fn nested_calls_are_rewritten_together() {
    check(
        "A.java",
        "class A {
    int n() { return 1; }
    int f(int a, int b) { return b; }
    void g() {
        f(1, f(2, 3));
        f(f(n(), 4), 5);
        this.f(1, 6);
    }
    A h(int a) { return this; }
}",
        "a, ",
        REMOVE,
        "class A {
    int n() { return 1; }
    int f(int b) { return b; }
    void g() {
        f(f(3));
        n();
        f(4);
        f(5);
        this.f(6);
    }
    A h(int a) { return this; }
}",
    );
    check(
        "a.kt",
        "class A { fun f(a: Int): A = this }\nfun g(x: A) { x.f(1).f(2).f(3) }",
        "a: Int",
        REMOVE,
        "class A { fun f(): A = this }\nfun g(x: A) { x.f().f().f() }",
    );
}

#[test]
fn a_statement_inside_a_moved_lambda_moves_with_it() {
    check(
        "a.kt",
        "fun n() = 1
fun f(a: Any?, b: () -> Unit) { b() }
fun g() {
    f(1) {
        f(n()) { }
    }
}",
        "a: Any",
        REMOVE,
        "fun n() = 1
fun f(b: () -> Unit) { b() }
fun g() {
    f() {
        n()
        f() { }
    }
}",
    );
}

#[test]
fn a_variable_arity_parameter_leaves_with_all_its_arguments() {
    check(
        "A.java",
        "class A {
    int n() { return 1; }
    void f(int b, int... a) {}
    void g(int[] all) {
        f(1);
        f(1, 2);
        f(1, 2, n(), 3);
        f(1, all);
    }
}",
        "a) {}",
        REMOVE,
        "class A {
    int n() { return 1; }
    void f(int b) {}
    void g(int[] all) {
        f(1);
        f(1);
        n();
        f(1);
        f(1);
    }
}",
    );
    check(
        "a.kt",
        "fun f(vararg a: Int, b: Int) {}
fun g(all: IntArray) {
    f(b = 1)
    f(1, 2, b = 1)
    f(*all, b = 1)
}",
        "a: Int",
        REMOVE,
        "fun f(b: Int) {}
fun g(all: IntArray) {
    f(b = 1)
    f(b = 1)
    f(b = 1)
}",
    );
}

/// The label a recursive call gives the argument names the parameter, but
/// it leaves with the argument.
#[test]
fn the_label_of_a_recursive_call_is_no_use() {
    check(
        "a.kt",
        "fun f(a: Int, b: Int) {
    if (b > 0) {
        f(a = 1, b = b - 1)
    }
}",
        "a: Int",
        REMOVE,
        "fun f(b: Int) {
    if (b > 0) {
        f(b = b - 1)
    }
}",
    );
}

#[test]
fn a_trailing_lambda_leaves_with_its_parameter() {
    check(
        "a.kt",
        "fun f(b: Int, a: () -> Unit) {}
fun e(a: () -> Unit) {}
fun g() {
    f(1) { g() }
    f(2, { g() })
    f(3) label@{ g() }
}",
        "a: () -> Unit) {}\nfun e",
        REMOVE,
        "fun f(b: Int) {}
fun e(a: () -> Unit) {}
fun g() {
    f(1)
    f(2)
    f(3)
}",
    );
    check(
        "a.kt",
        "fun <T> f(a: () -> Unit) {}\nfun g() {\n    f<Int> { g() }\n    f<Int>() { g() }\n}",
        "a: ()",
        REMOVE,
        "fun <T> f() {}\nfun g() {\n    f<Int>()\n    f<Int>()\n}",
    );
}

#[test]
fn a_recursive_call_that_passes_a_constant_does_not_use_the_parameter() {
    check(
        "a.kt",
        "fun f(a: Int, b: Int): Int = if (b == 0) 0 else f(a = 1, b = b - 1)",
        "a: Int",
        REMOVE,
        "fun f(b: Int): Int = if (b == 0) 0 else f(b = b - 1)",
    );
}

#[test]
fn a_suspend_function_keeps_its_continuation() {
    check(
        "a.kt",
        "package p
suspend fun f(a: Int, b: Int) {}
// file: User.java
class User { void g(kotlin.coroutines.Continuation<? super kotlin.Unit> c) { p.AKt.f(1, 2, c); } }",
        "a: Int",
        REMOVE,
        "package p
suspend fun f(b: Int) {}
// file: User.java
class User { void g(kotlin.coroutines.Continuation<? super kotlin.Unit> c) { p.AKt.f(2, c); } }",
    );
}
