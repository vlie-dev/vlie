// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `change_signature::rewrite` across Java and Kotlin call sites.

use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::Refusal;

use crate::support::{LEFT, REMOVE, RIGHT, added_at, check, refused};

// ---------------------------------------------------------------------------
// Java call-site rewriting: qualified, chained, generic, nested, constructors
// ---------------------------------------------------------------------------

#[test]
fn java_qualified_chained_and_explicit_generic_calls() {
    check(
        "A.java",
        "\
class A {
    <T> A f(int a, String b) { return this; }
    void g(A other) {
        f(1, \"a\");
        this.f(2, \"b\");
        other.f(3, \"c\").f(4, \"d\");
        this.<Integer>f(5, \"e\");
    }
}",
        "a, ",
        RIGHT,
        "\
class A {
    <T> A f(String b, int a) { return this; }
    void g(A other) {
        f(\"a\", 1);
        this.f(\"b\", 2);
        other.f(\"c\", 3).f(\"d\", 4);
        this.<Integer>f(\"e\", 5);
    }
}",
    );
}

#[test]
fn java_nested_same_method_calls_rewrite_inner_before_outer() {
    check(
        "A.java",
        "class A { int f(int a, int b) { return b; } int g() { return f(f(1, 2), f(3, 4)); } }",
        "a, ",
        REMOVE,
        "class A { int f(int b) { return b; } int g() { f(2); return f(f(4)); } }",
    );
    check(
        "A.java",
        "class A { int f(int a, int b) { return a + b; } int g() { return f(f(1, 2), 3); } }",
        "a, ",
        RIGHT,
        "class A { int f(int b, int a) { return a + b; } int g() { return f(3, f(2, 1)); } }",
    );
}

#[test]
fn java_method_calls_inside_new_this_super_and_enum_constructor_args() {
    check(
        "A.java",
        "\
class Base {
    static int f(int a, int b) { return b; }
    Base(int x) {}
}
class Sub extends Base {
    Sub() { this(f(1, 2)); }
    Sub(int y) { super(f(3, 4)); }
    Base make() { return new Base(f(5, 6)); }
}
enum Kind {
    ONE(Base.f(7, 8));
    Kind(int v) {}
}",
        "a, ",
        REMOVE,
        "\
class Base {
    static int f(int b) { return b; }
    Base(int x) {}
}
class Sub extends Base {
    Sub() { this(f(2)); }
    Sub(int y) { super(f(4)); }
    Base make() { return new Base(f(6)); }
}
enum Kind {
    ONE(Base.f(8));
    Kind(int v) {}
}",
    );
}

#[test]
fn java_javadoc_param_tag_deleted_on_remove_and_kept_on_swap() {
    check(
        "A.java",
        "class A {\n    /**\n     * @param a unused\n     * @param b used\n     */\n    int f(int a, int b) { return b; }\n}",
        "a, ",
        REMOVE,
        "class A {\n    /**\n     * @param b used\n     */\n    int f(int b) { return b; }\n}",
    );
    check(
        "A.java",
        "class A {\n    /**\n     * @param a first\n     * @param b second\n     */\n    int f(int a, int b) { return a + b; }\n}",
        "a, ",
        RIGHT,
        "class A {\n    /**\n     * @param a first\n     * @param b second\n     */\n    int f(int b, int a) { return a + b; }\n}",
    );
}

#[test]
fn java_vararg_call_sites_zero_one_and_many_elements() {
    // Removing the vararg parameter itself across 0, 1, and 3 elements.
    check(
        "A.java",
        "class A { void f(int a, String... r) { int x = a; } void g() { f(1); f(2, \"x\"); f(3, \"x\", \"y\", \"z\"); } }",
        "r) {",
        REMOVE,
        "class A { void f(int a) { int x = a; } void g() { f(1); f(2); f(3); } }",
    );
    // Removing a non-vararg parameter before varargs.
    check(
        "A.java",
        "class A { void f(int a, String... r) { int n = r.length; } void g() { f(1); f(2, \"x\"); f(3, \"x\", \"y\"); } }",
        "a, ",
        REMOVE,
        "class A { void f(String... r) { int n = r.length; } void g() { f(); f(\"x\"); f(\"x\", \"y\"); } }",
    );
    // Removing vararg parameter with effectful arguments hoists them in order.
    check(
        "A.java",
        "class A { String s(int n) { return \"\"; } void f(int a, String... r) { int x = a; } void g() { f(1, s(1), s(2)); } }",
        "r) {",
        REMOVE,
        "class A { String s(int n) { return \"\"; } void f(int a) { int x = a; } void g() { s(1); s(2); f(1); } }",
    );
}

#[test]
fn java_swap_refuses_evaluation_order_and_call_site_syntax_error() {
    refused(
        "A.java",
        "class A { int side() { return 1; } void f(int a, int b) {} void g() { f(side(), side()); } }",
        "a, ",
        RIGHT,
        &Refusal::EvaluationOrder,
    );
    refused(
        "A.java",
        "class A { void f(int a, int b) {} void g() { f(1, ); } }",
        "a, ",
        REMOVE,
        &Refusal::SyntaxError,
    );
}

#[test]
fn java_static_import_ignored_while_calls_rewritten() {
    check(
        "A.java",
        "\
package p;
public class A { public static int f(int a, int b) { return b; } }
// file: B.java
package q;
import static p.A.f;
class B { int g() { return f(1, 2); } }",
        "a, ",
        REMOVE,
        "\
package p;
public class A { public static int f(int b) { return b; } }
// file: B.java
package q;
import static p.A.f;
class B { int g() { return f(2); } }",
    );
}

// ---------------------------------------------------------------------------
// Kotlin call-site rewriting: positional, named, mixed, trailing lambdas
// ---------------------------------------------------------------------------

#[test]
fn kotlin_positional_named_and_mixed_arguments_remove_and_swap() {
    check(
        "a.kt",
        "\
fun f(a: Int, b: String, c: Boolean) {}
fun g() {
    f(1, \"x\", true)
    f(b = \"y\", a = 2, c = false)
    f(3, c = true, b = \"z\")
}",
        "a: Int",
        REMOVE,
        "\
fun f(b: String, c: Boolean) {}
fun g() {
    f(\"x\", true)
    f(b = \"y\", c = false)
    f(c = true, b = \"z\")
}",
    );
    check(
        "a.kt",
        "\
fun f(a: Int, b: String, c: Boolean) {}
fun g() {
    f(1, c = true, b = \"x\")
    f(b = \"y\", a = 2, c = false)
}",
        "a: Int",
        RIGHT,
        "\
fun f(b: String, a: Int, c: Boolean) {}
fun g() {
    f(a = 1, c = true, b = \"x\")
    f(b = \"y\", a = 2, c = false)
}",
    );
}

#[test]
fn kotlin_trailing_lambda_remove_and_swap_variants() {
    // Removing trailing lambda parameter with parens vs without parens.
    check(
        "a.kt",
        "fun f(a: Int, block: () -> Int) = a\nfun g() { f(1) { 2 } }",
        "block:",
        REMOVE,
        "fun f(a: Int) = a\nfun g() { f(1) }",
    );
    check(
        "a.kt",
        "fun f(block: () -> Int) = 1\nfun g() { f { 2 } }",
        "block:",
        REMOVE,
        "fun f() = 1\nfun g() { f() }",
    );
    // Removing parameter before trailing lambda leaves empty parens before lambda.
    check(
        "a.kt",
        "fun f(a: Int, block: () -> Int) = block()\nfun g() { f(1) { 2 } }",
        "a: Int",
        REMOVE,
        "fun f(block: () -> Int) = block()\nfun g() { f() { 2 } }",
    );
    // Swapping pure positional arg with trailing lambda moves lambda into parens first.
    check(
        "a.kt",
        "fun f(a: Int, block: () -> Int) {}\nfun g() { f(1) { 2 } }",
        "a: Int",
        RIGHT,
        "fun f(block: () -> Int, a: Int) {}\nfun g() { f({ 2 }, 1) }",
    );
    // Swapping named arg with trailing lambda unwraps lambda by name inside parens.
    check(
        "a.kt",
        "fun f(a: Int, block: () -> Int) {}\nfun g() { f(a = 1) { 2 } }",
        "a: Int",
        RIGHT,
        "fun f(block: () -> Int, a: Int) {}\nfun g() { f(a = 1, block = { 2 }) }",
    );
    // Swapping omitted default with paren-less trailing lambda wraps in `(block = ...)`.
    check(
        "a.kt",
        "fun f(a: Int = 1, block: () -> Unit) {}\nfun g() { f { } }",
        "a: Int",
        RIGHT,
        "fun f(block: () -> Unit, a: Int = 1) {}\nfun g() { f(block = { }) }",
    );
}

#[test]
fn kotlin_spread_and_vararg_call_sites() {
    // Removing vararg parameter called with 0, 1, many, and pure spread `*arr`.
    check(
        "a.kt",
        "\
fun f(a: Int, vararg xs: String) = a
fun g(arr: Array<String>) {
    f(1)
    f(2, \"x\")
    f(3, \"x\", \"y\")
    f(4, *arr)
}",
        "xs: String",
        REMOVE,
        "\
fun f(a: Int) = a
fun g(arr: Array<String>) {
    f(1)
    f(2)
    f(3)
    f(4)
}",
    );
    // Removing vararg parameter with effectful spread `*makeArr()` hoists `makeArr()`.
    check(
        "a.kt",
        "fun makeArr(): Array<String> = emptyArray()\nfun f(a: Int, vararg xs: String) = a\nfun g() { f(1, *makeArr()) }",
        "xs: String",
        REMOVE,
        "fun makeArr(): Array<String> = emptyArray()\nfun f(a: Int) = a\nfun g() { makeArr(); f(1) }",
    );
    // Removing non-vararg parameter before vararg with spread.
    check(
        "a.kt",
        "fun f(a: Int, vararg xs: String) = xs.size\nfun g(arr: Array<String>) { f(1, *arr) }",
        "a: Int",
        REMOVE,
        "fun f(vararg xs: String) = xs.size\nfun g(arr: Array<String>) { f(*arr) }",
    );
}

#[test]
fn kotlin_omitted_default_arguments_remove_swap_and_refusals() {
    // Removing pure omitted default leaves call unchanged.
    check(
        "a.kt",
        "fun f(a: Int = 1, b: Int = 2) = b\nfun g() { f(b = 10) }",
        "a: Int",
        REMOVE,
        "fun f(b: Int = 2) = b\nfun g() { f(b = 10) }",
    );
    // Removing effectful omitted default refuses with DefaultEffect.
    refused(
        "a.kt",
        "fun side() = 1\nfun f(a: Int = side(), b: Int = 2) = b\nfun g() { f(b = 10) }",
        "a: Int",
        REMOVE,
        &Refusal::DefaultEffect,
    );
    // Swapping two omitted pure defaults leaves call unchanged.
    check(
        "a.kt",
        "fun f(a: Int = 1, b: Int = 2) {}\nfun g() { f() }",
        "a: Int",
        RIGHT,
        "fun f(b: Int = 2, a: Int = 1) {}\nfun g() { f() }",
    );
    // Swapping two omitted effectful defaults refuses with EvaluationOrder.
    refused(
        "a.kt",
        "fun s1() = 1\nfun s2() = 2\nfun f(a: Int = s1(), b: Int = s2()) {}\nfun g() { f() }",
        "a: Int",
        RIGHT,
        &Refusal::EvaluationOrder,
    );
    // Swapping when left is positional and right is omitted names left (`f(a = 1)`).
    check(
        "a.kt",
        "fun f(a: Int = 1, b: Int = 2) {}\nfun g() { f(1) }",
        "a: Int",
        RIGHT,
        "fun f(b: Int = 2, a: Int = 1) {}\nfun g() { f(a = 1) }",
    );
    // Naming positional arguments when a trailing vararg follows refuses with Unnameable.
    refused(
        "a.kt",
        "fun s() = 1\nfun f(a: Int, b: Int, vararg c: Int) {}\nfun g() { f(s(), s(), 3) }",
        "a: Int",
        RIGHT,
        &Refusal::Unnameable,
    );
}

#[test]
fn kotlin_kdoc_qualified_safe_call_generic_extension_and_import_alias() {
    check(
        "a.kt",
        "\
/**
 * @param a unused
 * @param b kept
 */
fun <T> String.f(a: Int, b: T) = b
fun g(s: String?) {
    \"hi\".f<String>(1, \"ok\")
    s?.f(2, 3)
}",
        "a: Int",
        REMOVE,
        "\
/**
 * @param b kept
 */
fun <T> String.f(b: T) = b
fun g(s: String?) {
    \"hi\".f<String>(\"ok\")
    s?.f(3)
}",
    );
    // Aliased Kotlin import call site is rewritten.
    check(
        "a.kt",
        "\
package p
fun f(a: Int, b: String) = b
// file: b.kt
package q
import p.f as renamed
fun g() = renamed(1, \"x\")",
        "a: Int",
        REMOVE,
        "\
package p
fun f(b: String) = b
// file: b.kt
package q
import p.f as renamed
fun g() = renamed(\"x\")",
    );
}

// ---------------------------------------------------------------------------
// Cross-language (Java <-> Kotlin) and multi-file call sites
// ---------------------------------------------------------------------------

#[test]
fn cross_language_java_calling_kotlin_remove_and_swap() {
    check(
        "a.kt",
        "fun f(a: Int, b: String) = b\n// file: U.java\nclass U { String g() { return AKt.f(1, \"ok\"); } }",
        "a: Int",
        REMOVE,
        "fun f(b: String) = b\n// file: U.java\nclass U { String g() { return AKt.f(\"ok\"); } }",
    );
    check(
        "a.kt",
        "fun f(a: Int, b: String) = b\n// file: U.java\nclass U { String g() { return AKt.f(1, \"ok\"); } }",
        "b: String",
        LEFT,
        "fun f(b: String, a: Int) = b\n// file: U.java\nclass U { String g() { return AKt.f(\"ok\", 1); } }",
    );
}

#[test]
fn cross_language_jvm_overloads_swap_inserts_omitted_right_default() {
    check(
        "a.kt",
        "@JvmOverloads\nfun f(a: Int = 1, b: Int = 2) {}\n// file: U.java\nclass U { void g() { AKt.f(10); } }",
        "a: Int",
        RIGHT,
        "@JvmOverloads\nfun f(b: Int = 2, a: Int = 1) {}\n// file: U.java\nclass U { void g() { AKt.f(2, 10); } }",
    );
    refused(
        "a.kt",
        "fun compute() = 2\n@JvmOverloads\nfun f(a: Int = 1, b: Int = compute()) {}\n// file: U.java\nclass U { void g() { AKt.f(10); } }",
        "a: Int",
        RIGHT,
        &Refusal::DefaultValue,
    );
}

#[test]
fn cross_language_add_default_parameter_updates_java_and_preserves_kotlin() {
    // Appending a default keeps positional Kotlin callers valid and appends in Java.
    assert_eq!(
        added_at(
            "a.kt",
            "fun f(a: Int) = a\nfun k() = f(1)\n// file: U.java\nclass U { int g() { return AKt.f(1); } }",
            1,
            "x: String = \"hi\""
        ),
        Ok("fun f(a: Int, x: String = \"hi\") = a\nfun k() = f(1)\n// file: U.java\nclass U { int g() { return AKt.f(1, \"hi\"); } }".to_owned())
    );
    // Inserting at index 0 keeps a named Kotlin caller valid and inserts first in Java.
    assert_eq!(
        added_at(
            "a.kt",
            "fun f(a: Int) = a\nfun k() = f(a = 1)\n// file: U.java\nclass U { int g() { return AKt.f(1); } }",
            0,
            "x: String = \"hi\""
        ),
        Ok("fun f(x: String = \"hi\", a: Int) = a\nfun k() = f(a = 1)\n// file: U.java\nclass U { int g() { return AKt.f(\"hi\", 1); } }".to_owned())
    );
    // Extension function: Java caller keeps receiver at position 0, inserts default after it.
    assert_eq!(
        added_at(
            "a.kt",
            "fun String.f(a: Int) = length + a\n// file: U.java\nclass U { int g() { return AKt.f(\"recv\", 1); } }",
            0,
            "x: Int = 0"
        ),
        Ok("fun String.f(x: Int = 0, a: Int) = length + a\n// file: U.java\nclass U { int g() { return AKt.f(\"recv\", 0, 1); } }".to_owned())
    );
    // @JvmOverloads: short Java call stays short; call supplying later arg inserts default.
    assert_eq!(
        added_at(
            "a.kt",
            "@JvmOverloads\nfun f(a: Int, b: Int = 2) = a + b\n// file: U.java\nclass U { void g() { AKt.f(1); AKt.f(1, 20); } }",
            1,
            "x: Int = 9"
        ),
        Ok("@JvmOverloads\nfun f(a: Int, x: Int = 9, b: Int = 2) = a + b\n// file: U.java\nclass U { void g() { AKt.f(1); AKt.f(1, 9, 20); } }".to_owned())
    );
}

#[test]
fn cross_language_add_default_parameter_refusals() {
    // Inserting after a trailing vararg when Java calls it refuses with Vararg.
    assert_eq!(
        added_at(
            "a.kt",
            "fun f(vararg xs: Int) = xs.size\n// file: U.java\nclass U { int g() { return AKt.f(1, 2); } }",
            1,
            "x: Int = 0"
        ),
        Err(TransactionError::Refused(Refusal::Vararg))
    );
    // Non-constant default when Java must pass it refuses with DefaultValue.
    assert_eq!(
        added_at(
            "a.kt",
            "fun compute() = 7\nfun f(a: Int) = a\n// file: U.java\nclass U { int g() { return AKt.f(1); } }",
            1,
            "x: Int = compute()"
        ),
        Err(TransactionError::Refused(Refusal::DefaultValue))
    );
    // Kotlin positional caller would bind to the inserted parameter instead of the original one.
    assert_eq!(
        added_at(
            "a.kt",
            "fun f(a: Int, b: Int) = a + b\nfun g() = f(1, 2)",
            0,
            "x: Int = 0"
        ),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );
}

#[test]
fn cross_language_kotlin_calling_java_remove_swap_and_eval_order() {
    check(
        "A.java",
        "public class A { public int f(int a, String b) { return b.length(); } }\n// file: u.kt\nfun g(a: A) = a.f(1, \"ok\")",
        "a, ",
        REMOVE,
        "public class A { public int f(String b) { return b.length(); } }\n// file: u.kt\nfun g(a: A) = a.f(\"ok\")",
    );
    check(
        "A.java",
        "public class A { public int f(int a, String b) { return a + b.length(); } }\n// file: u.kt\nfun g(a: A) = a.f(1, \"ok\")",
        "a, ",
        RIGHT,
        "public class A { public int f(String b, int a) { return a + b.length(); } }\n// file: u.kt\nfun g(a: A) = a.f(\"ok\", 1)",
    );
    // Kotlin cannot use named arguments on Java methods, so effectful swap refuses EvaluationOrder.
    refused(
        "A.java",
        "public class A { public int f(int a, int b) { return a + b; } }\n// file: u.kt\nfun side() = 1\nfun g(a: A) = a.f(side(), side())",
        "a, ",
        RIGHT,
        &Refusal::EvaluationOrder,
    );
}

#[test]
fn multi_file_call_sites_updated_in_one_transaction() {
    check(
        "A.java",
        "\
package p;
public class A { public static int f(int a, int b) { return b; } }
// file: B.java
package p;
class B { int x() { return A.f(1, 2); } }
// file: C.java
package p;
class C { int y() { return A.f(3, 4); } }",
        "a, ",
        REMOVE,
        "\
package p;
public class A { public static int f(int b) { return b; } }
// file: B.java
package p;
class B { int x() { return A.f(2); } }
// file: C.java
package p;
class C { int y() { return A.f(4); } }",
    );
    check(
        "a.kt",
        "\
package p
fun f(a: Int, b: String) = b
// file: b.kt
package p
fun x() = f(1, \"one\")
// file: C.java
package p;
class C { String y() { return AKt.f(2, \"two\"); } }",
        "a: Int",
        RIGHT,
        "\
package p
fun f(b: String, a: Int) = b
// file: b.kt
package p
fun x() = f(\"one\", 1)
// file: C.java
package p;
class C { String y() { return AKt.f(\"two\", 2); } }",
    );
}
