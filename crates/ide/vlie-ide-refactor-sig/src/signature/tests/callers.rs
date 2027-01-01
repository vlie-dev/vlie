// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callers and relatives that a changed signature could break without a use
//! that names it: constructors, overloads, delegating overloads, access,
//! imports and names.

use super::{assert_changes, assert_refuses};

const ADD: super::Answers<'_> = &[("parameters", "int z = 1")];
const ADD_LAST: super::Answers<'_> = &[("parameters", "#0, int z = 7")];
const DELEGATE: super::Answers<'_> = &[
    ("parameters", "#0, int z = 0"),
    ("keep_delegating_overload", "true"),
];

#[test]
fn every_constructor_call_that_writes_no_name_changes() {
    let same_arity = "enum E {
    A(1), B(\"x\");
    E(int i) {}
    E(String s) {}
}";
    let expected = "A(1, 7), B(\"x\");";
    assert_changes("E.java", same_arity, "E(int i)", ADD_LAST, &[expected]);

    let local = "class Base {
    Base() {}
}
class S extends Base {
    S(int x) { System.out.println(x); super(); }
}
class U {
    void m() {
        class L extends Base { L() {} }
    }
}";
    let expected = ["println(x); super(1);", "L() { super(1); }"];
    assert_changes("Base.java", local, "Base()", ADD, &expected);

    let kotlin = "package p;
public class Base {
    public Base() {}
    public Base(int x) {}
}
// file: q/K.kt
package q
import p.Base
class K : Base()
val o = object : Base(2) {}
class M : Base { constructor() : super(1) {} }
fun f() { class L : Base(4) }";
    let expected = [
        "K : Base()",
        "Base(2, 7) {}",
        "super(1, 7)",
        "L : Base(4, 7)",
    ];
    assert_changes("p/Base.java", kotlin, "Base(int", ADD_LAST, &expected);
}

#[test]
fn a_constructor_call_that_cannot_be_written_or_told_apart_is_refused() {
    let implicit = "package p;
public class Base { public Base() {} }
// file: q/K.kt
package q
class K : p.Base { constructor() {} }";
    let reason = "`K` calls the constructor without naming it";
    assert_refuses("p/Base.java", implicit, "Base()", ADD, reason);

    let ambiguous = "package p;
public class Base {
    public Base(String s) {}
    public Base(int x) {}
}
// file: q/K.kt
package q
class G : p.Base(3)";
    assert_refuses(
        "p/Base.java",
        ambiguous,
        "Base(int",
        ADD_LAST,
        "doesn't resolve",
    );
}

#[test]
fn a_delegating_overload_never_runs_itself() {
    let source = "class B {
    void f(int n) {}
}
class C extends B {
    @Override void f(int n) { super.f(n); }
    void g() { super.f(1); f(2); }
}";
    let expected = [
        "void f(int n) { f(n, 0); }",
        "void f(int n, int z) { super.f(n, 0); }",
        "super.f(1, 0); f(2);",
    ];
    assert_changes("B.java", source, "f(int", DELEGATE, &expected);

    let method = "class B { void f(int n) {} }";
    let constructor = "class B { B(int n) {} }";
    for (source, needle, parameters) in [
        (method, "f(int", "#0 long n"),
        (method, "f(int", "#0, String... s = "),
        (constructor, "B(int", "#0 long n"),
    ] {
        let answers = [("parameters", parameters), DELEGATE[1]];
        assert_refuses("B.java", source, needle, &answers, "would call itself");
    }

    let interfaces = "interface I { void f(int a); void i(); }
interface J { void f(int a); void j(); }
abstract class C implements I, J {}";
    assert_refuses(
        "I.java",
        interfaces,
        "f(int",
        DELEGATE,
        "from each of its interfaces",
    );
}

#[test]
fn records_and_kotlin_accessors_keep_their_signatures() {
    let record = "class U { R r = new R(1); }
record R(int x) {
    R(int x) { this.x = x; }
    @Override public int x() { return x; }
}";
    let canonical = "R(int x) { this";
    for (needle, answers) in [
        (canonical, ADD_LAST),
        (canonical, &[("parameters", "#0 :z")]),
        (canonical, &[("throws", "RuntimeException")]),
        ("x() {", &[("name", "y")]),
    ] {
        assert_refuses("U.java", record, needle, answers, "change the component");
    }
    let accessor = "package p;
public class B { public int f() { return 1; } }
// file: q/K.kt
package q
class K : p.B() { val size: Int = 3 }";
    let rename = [("name", "getSize")];
    assert_refuses("p/B.java", accessor, "f()", &rename, "would override");
}

#[test]
fn another_access_leaves_every_caller_and_override_legal() {
    let subclass = "package p;
public class B {
    public B() {}
    public void f() {}
}
// file: q/C.java
package q;
class C extends p.B {
    void m(C c) { c.f(); super.f(); f(); }
}";
    let narrow = [("access", "protected")];
    assert_changes(
        "p/B.java",
        subclass,
        "f()",
        &narrow,
        &["protected void f()"],
    );
    assert_changes("p/B.java", subclass, "B()", &narrow, &["protected B()"]);

    let interface = "interface I {
    default void f() {}
    private void g() {}
}";
    let private = [("access", "private")];
    assert_changes(
        "I.java",
        interface,
        "f()",
        &private,
        &["    private void f()"],
    );
    let public = [("access", "public")];
    assert_changes(
        "I.java",
        interface,
        "g()",
        &public,
        &["    default void g()"],
    );

    for (member, needle, body, access) in [
        (
            "public void f() {}",
            "f()",
            "void m(p.B b) { b.f(); }",
            "protected",
        ),
        ("public B() {}", "B()", "Object o = new p.B();", "protected"),
        (
            "public void f() {}",
            "f()",
            "@Override public void f() {}",
            "package",
        ),
    ] {
        let source = format!(
            "package p;
public class B {{ {member} }}
// file: q/C.java
package q;
class C extends p.B {{ {body} }}"
        );
        assert_refuses(
            "p/B.java",
            &source,
            needle,
            &[("access", access)],
            "access modifier",
        );
    }
}

#[test]
fn calls_keep_the_method_that_they_mean() {
    for (source, needle, answers, reason) in [
        (
            "class B {
    int f(Object o) { return 1; }
    int f(String s, int i) { return 2; }
    int g() { return f(\"s\"); }
}",
            "f(String",
            ("parameters", "#0"),
            "another overload of `f`",
        ),
        (
            "class B {
    int h(Object o) { return 1; }
    int f(String s) { return 2; }
    int g() { return h(\"s\"); }
}",
            "f(String",
            ("name", "h"),
            "another overload of `h`",
        ),
        (
            "class B {
    void f() {}
    class In { void g() {} void use() { f(); } }
}",
            "f()",
            ("name", "g"),
            "of a nearer class",
        ),
        (
            "class B {
    int f(int[] xs) { for (int x : xs) {} return 1; }
}",
            "f(int",
            ("parameters", "#0, int x = 7"),
            "collides with a local",
        ),
        (
            "class util { static int z() { return 1; } }
class B { int f(String a) { return util.z(); } }",
            "f(String",
            ("parameters", "#0 :util"),
            "would hide what the body uses",
        ),
    ] {
        assert_refuses("B.java", source, needle, &[answers], reason);
    }
}

#[test]
fn an_import_that_brings_something_else_too_stays() {
    let kotlin = "package p;
public class U {
    public static int f(int x) { return x; }
    public static int f(int x, int y) { return x; }
    public static int barBaz() { return 1; }
}
// file: q/K.kt
package q
import p.U.f
import p.U.barBaz
fun r() = f(1) + f(1, 2) + barBaz()";
    let expected = ["import p.U.f\nimport p.U.bar\n", "bar(1) + f(1, 2)"];
    let rename = [("name", "bar")];
    assert_changes("p/U.java", kotlin, "f(int x)", &rename, &expected);

    let field = "package p;
public class U {
    public static int f = 1;
    public static int f(int x) { return x; }
}
// file: q/K.java
package q;
import static p.U.f;
class K { int r = f(1) + f; }";
    let expected = [
        "import static p.U.f;\nimport static p.U.bar;",
        "bar(1) + f;",
    ];
    assert_changes("p/U.java", field, "f(int x)", &rename, &expected);
}

#[test]
fn kotlin_keywords_are_escaped_and_named_arguments_follow_the_override() {
    let source = "package p;
public class B { public void f(int a, int b) {} }
// file: q/K.kt
package q
class K : p.B() { override fun f(x: Int, y: Int) { println(x) } }
fun u(k: K) { k.f(1, y = 2) }";
    assert_changes(
        "p/B.java",
        source,
        "f(int",
        &[
            ("name", "when"),
            ("parameters", "#1, #0 :object, int val = 1"),
        ],
        &[
            "override fun `when`(y: Int, `object`: Int, `val`: Int) { println(`object`) }",
            "k.`when`(`object` = 1, y = 2, `val` = 1)",
        ],
    );
}

#[test]
fn lists_keep_their_comments_and_lines() {
    let source = "class B {
    void f(
        int a, // first
        final /* mid */ int b // second
    ) {}
    void g() { f(
        1, // one
        2 // two
    ); }
}";
    assert_changes(
        "B.java",
        source,
        "f(\n",
        &[("parameters", "#1 :z, #0, int q = 3")],
        &[
            "f(
        final /* mid */ int z, // second
        int a, // first
        int q
    ) {}",
            "f(
        2, // two
        1, // one
        3
    );",
        ],
    );
}

#[test]
fn arguments_evaluated_before_a_kotlin_call_still_compile_there() {
    let source = |arguments: &str| {
        format!(
            "package p;
public class B {{ public void f(Object a, long b, java.util.List<String> c) {{}} }}
// file: q/K.kt
package q
fun <T> none(): List<T> = throw IllegalStateException()
fun next(): Int = 1
fun flag(): Boolean = true
fun box(): Int? = null
class K : p.B() {{ override fun f(a: Any?, b: Long, c: List<String>) {{}} }}
fun k(b: K, x: String?, l: List<String>) {{ b.f({arguments}) }}"
        )
    };
    let swap = &[("parameters", "#1, #0, #2")];
    let smart = source("x!!, x.length.toLong(), l");
    let expected = "val a = x!!; val b0 = x.length.toLong(); b.f(b0, a, l)";
    assert_changes("p/B.java", &smart, "f(Object", swap, &[expected]);
    let expected = "x!!; b.f(x.length.toLong(), l)";
    let remove = ("parameters", "#1, #2");
    assert_changes("p/B.java", &smart, "f(Object", &[remove], &[expected]);

    let drop = ("keep_side_effects", "drop");
    let named = source("a = x!!, b = x.length.toLong(), c = l");
    let first = source("next(), if (flag()) 1 else 2, l");
    let open = source("next(), 1L, none()");
    let boxed = source("next(), box()!!.toLong(), l");
    for (source, answers, reason) in [
        (&smart, &[remove, drop][..], "in another order"),
        (&named, &[remove, drop], "in another order"),
        (&first, swap, "statement"),
        (&open, &[("parameters", "#2, #0, #1")], "statement"),
        (&open, &[("parameters", "#0, #1")], "statement"),
    ] {
        assert_refuses("p/B.java", source, "f(Object", answers, reason);
    }
    let expected = "val a = next(); val b0 = box()!!.toLong(); b.f(b0, a, l)";
    assert_changes("p/B.java", &boxed, "f(Object", swap, &[expected]);
}

#[test]
fn a_dropped_argument_that_other_code_needs_is_refused() {
    let java = "class B {
    void f(int a, int b) {}
    int g() { int y; f(y = 1, 2); return y; }
}";
    let kotlin = "package p;
public class B { public void f(Object a, int b) {} }
// file: q/K.kt
package q
fun k(b: p.B, x: String?): Int { b.f(x!!, 1); return x.length }";
    let drop = &[("parameters", "#1"), ("keep_side_effects", "drop")];
    let reason = "in another order";
    assert_refuses("B.java", java, "f(int", drop, reason);
    assert_refuses("p/B.java", kotlin, "f(Object", drop, reason);
}

#[test]
fn a_removed_argument_that_the_call_unboxes_is_refused() {
    let java = "class B {
    static Integer next() { return null; }
    void f(int a, int b) {}
    void g() { f(1, next()); }
}";
    let kotlin = |argument: &str| {
        format!(
            "package p;
public class B {{
    public static Integer next() {{ return null; }}
    public void f(int a, int b) {{}}
}}
// file: q/K.kt
package q
class K : p.B() {{ override fun f(a: Int, b: Int) {{}} }}
fun k(b: K) {{ b.f(1, {argument}p.B.next()) }}"
        )
    };
    let remove = &[("parameters", "#0")];
    assert_refuses("B.java", java, "f(int", remove, "statement");
    for name in ["", "b = "] {
        assert_refuses("p/B.java", &kotlin(name), "f(int", remove, "statement");
    }
}

#[test]
fn the_comment_of_a_kotlin_override_follows_its_parameters() {
    let source = "package p;
public class B { public void f(int a, int b) {} }
// file: q/K.kt
package q
class K : p.B() {
    /**
     * Runs.
     * @param x the first
     * @param y the second
     */
    override fun f(x: Int, y: Int) {}
}";
    let answers = &[("parameters", "#1 :size")];
    let expected = "     * Runs.\n     * @param size the second\n     */";
    assert_changes("p/B.java", source, "f(int", answers, &[expected]);
}

#[test]
fn a_parameter_never_hides_a_local_of_the_method_around_an_overrider() {
    let source = "class B {
    Object m(int n) {
        return new I() { int f() { return n; } };
    }
}
abstract class I { abstract int f(); }";
    let reason = "would hide what the body uses";
    assert_refuses(
        "B.java",
        source,
        "f();",
        &[("parameters", "int n = 7")],
        reason,
    );
    let changed = &[("parameters", "int k = 7")];
    assert_changes(
        "B.java",
        source,
        "f();",
        changed,
        &["int f(int k) { return n; }"],
    );
}

#[test]
fn an_override_inside_a_rewritten_argument_changes_with_it() {
    let swap = &[("parameters", "#1, #0")];
    let java = "class B {
    void f(B b, int k) {}
    void g() { f(new B() { @Override void f(B b, int k) {} }, 1); }
}";
    let expected = "f(1, new B() { @Override void f(int k, B b) {} });";
    assert_changes("B.java", java, "f(B b", swap, &[expected]);

    let kotlin = "package p;
public class B { public void f(B b, int k) {} }
// file: q/K.kt
package q
fun g(b: p.B) = b.f(object : p.B() { override fun f(b: p.B, k: Int) {} }, 1)";
    let expected = "b.f(1, object : p.B() { override fun f(k: Int, b: p.B) {} })";
    assert_changes("p/B.java", kotlin, "f(B b", swap, &[expected]);
}
