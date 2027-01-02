// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `change_signature::hoist`: `hoist`, `statement_of`,
//! `infers_from_parameter`, `enclosing_statement`, `spread`, `trailing_range`,
//! and end-to-end `RemoveParameter` hoisting and refusals in Java and Kotlin.

use vlie_ide_parameter_edits::change_signature::Refusal;
use vlie_ide_parameter_edits::change_signature::effects::Effects;
use vlie_ide_parameter_edits::change_signature::hoist::{
    enclosing_statement, infers_from_parameter, spread, statement_of, trailing_range,
};
use vlie_parse_queries::queries::full_cst;
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    REMOVE, call_syntax_nth, check, evaluation, find_node_containing, find_node_text, refused,
    workspace,
};

#[test]
fn java_hoists_all_jls_statement_expressions() {
    let source = "\
class Box {}
class A {
    int side() { return 1; }
    void f(int a, Object unused) {}
    void g(int x) {
        f(1, side());
        f(2, new Box());
        f(3, x = 9);
        f(4, x++);
        f(5, ++x);
        f(6, (side()));
    }
}";
    let expected = "\
class Box {}
class A {
    int side() { return 1; }
    void f(int a) {}
    void g(int x) {
        side();
        f(1);
        new Box();
        f(2);
        x = 9;
        f(3);
        x++;
        f(4);
        ++x;
        f(5);
        side();
        f(6);
    }
}";
    check("A.java", source, "Object unused", REMOVE, expected);
}

#[test]
fn java_refuses_non_statement_impure_expressions_and_unboxing() {
    let cases = [
        (
            "division",
            "class A {\n    void f(int unused) {}\n    void g(int a, int b) { f(a / b); }\n}",
        ),
        (
            "array access",
            "class A {\n    void f(int unused) {}\n    void g(int[] a) { f(a[0]); }\n}",
        ),
        (
            "cast",
            "class A {\n    void f(String unused) {}\n    void g(Object o) { f((String) o); }\n}",
        ),
        (
            "nullable field",
            "class Box { final int v = 1; }\nclass A {\n    void f(int unused) {}\n    void g(Box b) { f(b.v); }\n}",
        ),
        (
            "ternary",
            "class A {\n    int side() { return 1; }\n    void f(int unused) {}\n    void g(boolean c) { f(c ? side() : 0); }\n}",
        ),
        (
            "array creation",
            "class A {\n    void f(int[] unused) {}\n    void g() { f(new int[2]); }\n}",
        ),
        (
            "unboxing parameter",
            "class A {\n    void f(int unused) {}\n    void g(Integer x) { f(x); }\n}",
        ),
        (
            "pattern binding",
            "class A {\n    void f(boolean unused) {}\n    void g(Object o) { if (o instanceof String s) {} f(o instanceof String t); }\n}",
        ),
    ];
    for (label, source) in cases {
        let writer = workspace("A.java", source);
        let db = writer.test_db().db();
        let file = writer.source_file(0);
        let root = full_cst(db, file).cst();
        let ev = evaluation(db, file, &root);
        if label == "pattern binding" {
            let call = call_syntax_nth(db, file, "f(o instanceof", 0);
            assert_eq!(
                statement_of(&ev, &call.arguments[0], false),
                Err(Refusal::NoStatement),
                "expected NoStatement for {label}"
            );
        } else {
            refused("A.java", source, "unused", REMOVE, &Refusal::NoStatement);
        }
    }
}

#[test]
fn java_hoists_from_supported_enclosing_statements_and_preserves_formatting() {
    // Return, throw, first local declarator, switch case, if/ternary/switch condition,
    // && LHS, binary RHS with pure LHS, plain assignment RHS, nested call/new arg.
    let source = "\
class Box { Box(int x, int y) {} }
class A {
    int field;
    int side() { return 1; }
    int f(int a, int unused) { return a; }
    int outer(int x, int y) { return x + y; }
    int g(boolean c) {
        int v = f(1, side()), w = 2;
        field = f(2, side());
        int sum = 10 + f(3, side());
        int nested = outer(1, f(4, side()));
        Box box = new Box(1, f(5, side()));
        if (f(6, side()) > 0 && c) { return f(7, side()); }
        switch (f(8, side())) {
            case 1:
                f(9, side());
                break;
            default:
                throw new RuntimeException(String.valueOf(f(10, side())));
        }
        return f(11, side()) > 0 ? 1 : 2;
    }
}";
    let expected = "\
class Box { Box(int x, int y) {} }
class A {
    int field;
    int side() { return 1; }
    int f(int a) { return a; }
    int outer(int x, int y) { return x + y; }
    int g(boolean c) {
        side();
        int v = f(1), w = 2;
        side();
        field = f(2);
        side();
        int sum = 10 + f(3);
        side();
        int nested = outer(1, f(4));
        side();
        Box box = new Box(1, f(5));
        side();
        if (f(6) > 0 && c) { side(); return f(7); }
        side();
        switch (f(8)) {
            case 1:
                side();
                f(9);
                break;
            default:
                side();
                throw new RuntimeException(String.valueOf(f(10)));
        }
        side();
        return f(11) > 0 ? 1 : 2;
    }
}";
    check("A.java", source, "int unused", REMOVE, expected);
}

#[test]
fn java_hoist_preserves_crlf_line_endings() {
    let source = "class A {\r\n    int side() { return 1; }\r\n    void f(int unused) {}\r\n    void g() {\r\n        f(side());\r\n    }\r\n}";
    let expected = "class A {\r\n    int side() { return 1; }\r\n    void f() {}\r\n    void g() {\r\n        side();\r\n        f();\r\n    }\r\n}";
    check("A.java", source, "int unused", REMOVE, expected);
}

#[test]
fn java_refuses_hoisting_when_no_statement_before() {
    let cases = [
        (
            "unbraced if",
            "class A {\n    int side() { return 1; }\n    void f(int unused) {}\n    void g(boolean c) {\n        if (c) f(side());\n    }\n}",
        ),
        (
            "unbraced else",
            "class A {\n    int side() { return 1; }\n    void f(int unused) {}\n    void g(boolean c) {\n        if (c) {} else f(side());\n    }\n}",
        ),
        (
            "unbraced while",
            "class A {\n    int side() { return 1; }\n    void f(int unused) {}\n    void g(boolean c) {\n        while (c) f(side());\n    }\n}",
        ),
        (
            "unbraced for",
            "class A {\n    int side() { return 1; }\n    void f(int unused) {}\n    void g() {\n        for (int i = 0; i < 1; i++) f(side());\n    }\n}",
        ),
        (
            "expression lambda",
            "class A {\n    int side() { return 1; }\n    void f(int unused) {}\n    void g() { Runnable r = () -> f(side()); }\n}",
        ),
        (
            "field initializer",
            "class A {\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    int x = f(side());\n}",
        ),
        (
            "this constructor delegation",
            "class A {\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    A(int x) {}\n    A() { this(f(side())); }\n}",
        ),
        (
            "super constructor delegation",
            "class Base { Base(int x) {} }\nclass A extends Base {\n    static int side() { return 1; }\n    static int f(int unused) { return 0; }\n    A() { super(f(side())); }\n}",
        ),
        (
            "second local declarator",
            "class A {\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    void g() { int a = 1, b = f(side()); }\n}",
        ),
        (
            "short-circuit && RHS",
            "class A {\n    int side() { return 1; }\n    boolean f(int unused) { return true; }\n    boolean g(boolean c) { return c && f(side()); }\n}",
        ),
        (
            "short-circuit || RHS",
            "class A {\n    int side() { return 1; }\n    boolean f(int unused) { return true; }\n    boolean g(boolean c) { return c || f(side()); }\n}",
        ),
        (
            "ternary then branch",
            "class A {\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    int g(boolean c) { return c ? f(side()) : 1; }\n}",
        ),
    ];
    for (_label, source) in cases {
        refused(
            "A.java",
            source,
            "int unused",
            REMOVE,
            &Refusal::NoStatementBefore,
        );
    }
}

#[test]
fn java_refuses_hoisting_when_evaluation_order_conflicts() {
    let cases = [
        (
            "impure receiver",
            "class A {\n    int side() { return 1; }\n    A make() { return this; }\n    void f(int unused) {}\n    void g() { make().f(side()); }\n}",
        ),
        (
            "impure earlier argument",
            "class A {\n    int a() { return 1; }\n    int b() { return 2; }\n    void f(int keep, int unused) {}\n    void g() { f(a(), b()); }\n}",
        ),
        (
            "impure earlier binary operand",
            "class A {\n    int a() { return 1; }\n    int b() { return 2; }\n    int f(int unused) { return 0; }\n    int g() { return a() + f(b()); }\n}",
        ),
        (
            "impure earlier outer call argument",
            "class A {\n    int a() { return 1; }\n    int b() { return 2; }\n    int f(int unused) { return 0; }\n    void outer(int x, int y) {}\n    void g() { outer(a(), f(b())); }\n}",
        ),
        (
            "impure earlier new argument",
            "class Box { Box(int x, int y) {} }\nclass A {\n    int a() { return 1; }\n    int b() { return 2; }\n    int f(int unused) { return 0; }\n    void g() { new Box(a(), f(b())); }\n}",
        ),
        (
            "compound assignment reads field before RHS",
            "class A {\n    int field;\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    void g() { this.field += f(side()); }\n}",
        ),
        (
            "qualified field assignment target",
            "class A {\n    int field;\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    void g() { this.field = f(side()); }\n}",
        ),
        (
            "array assignment index runs before RHS",
            "class A {\n    int idx() { return 0; }\n    int side() { return 1; }\n    int f(int unused) { return 0; }\n    void g(int[] arr) { arr[idx()] = f(side()); }\n}",
        ),
    ];
    for (_label, source) in cases {
        refused(
            "A.java",
            source,
            "int unused",
            REMOVE,
            &Refusal::EvaluationOrder,
        );
    }
}

#[test]
fn java_vararg_removal_hoists_multiple_impure_arguments_in_order() {
    let source = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int... unused) {}
    void g() {
        f(0, first(), second());
    }
}";
    let expected = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a) {}
    void g() {
        first();
        second();
        f(0);
    }
}";
    check("A.java", source, "int... unused", REMOVE, expected);
}

#[test]
fn kotlin_hoists_impure_expressions_spreads_and_preserves_indentation() {
    let source = "\
fun side(): Int = 1
fun makeArr(a: IntArray): IntArray = a
fun runBlock(b: () -> Int): Int = b()
fun f(a: Int, vararg unused: Int): Int = a
fun g(arr: IntArray, c: Boolean, s: String?, x: Int, y: Int): Int {
    val v = f(1, side())
    val w = f(2, *makeArr(arr))
    val u = f(3, x / y)
    val t = f(4, if (c) side() else 0)
    val p = runBlock { f(5, side()) }
    return f(6, (s!!).length)
}";
    let expected = "\
fun side(): Int = 1
fun makeArr(a: IntArray): IntArray = a
fun runBlock(b: () -> Int): Int = b()
fun f(a: Int): Int = a
fun g(arr: IntArray, c: Boolean, s: String?, x: Int, y: Int): Int {
    side()
    val v = f(1)
    makeArr(arr)
    val w = f(2)
    x / y
    val u = f(3)
    if (c) side() else 0
    val t = f(4)
    val p = runBlock { side(); f(5) }
    (s!!).length
    return f(6)
}";
    check("A.kt", source, "vararg unused: Int", REMOVE, expected);
}

#[test]
fn kotlin_vararg_removal_hoists_multiple_impure_arguments_in_order() {
    let source = "\
fun first(): Int = 1
fun second(): Int = 2
fun f(a: Int, vararg unused: Int) {}
fun g() {
    f(0, first(), second())
}";
    let expected = "\
fun first(): Int = 1
fun second(): Int = 2
fun f(a: Int) {}
fun g() {
    first()
    second()
    f(0)
}";
    check("A.kt", source, "vararg unused: Int", REMOVE, expected);
}

#[test]
fn kotlin_hoists_in_script_top_level_and_destructuring_and_elvis_lhs() {
    let script = "\
fun side(): Int = 1
object S { fun f(unused: Int): Int = 0 }
S.f(side())";
    let expected_script = "\
fun side(): Int = 1
object S { fun f(): Int = 0 }
side()
S.f()";
    check("a.kts", script, "unused: Int", REMOVE, expected_script);

    let destruct = "\
data class P(val x: Int, val y: Int)
fun side(): Int = 1
fun f(unused: Int): P = P(1, 2)
fun g(): Int {
    val (a, b) = f(side())
    val c = (f(side()) as P?) ?: P(0, 0)
    return a + b + c.x
}";
    let expected_destruct = "\
data class P(val x: Int, val y: Int)
fun side(): Int = 1
fun f(): P = P(1, 2)
fun g(): Int {
    side()
    val (a, b) = f()
    side()
    val c = (f() as P?) ?: P(0, 0)
    return a + b + c.x
}";
    check("A.kt", destruct, "unused: Int", REMOVE, expected_destruct);
}

#[test]
fn kotlin_trailing_lambda_removal_and_trailing_range() {
    let source = "\
fun f(a: Int, unused: () -> Unit) {}
fun g() {
    f(1) { }
}";
    let expected = "\
fun f(a: Int) {}
fun g() {
    f(1)
}";
    check("A.kt", source, "unused: () -> Unit", REMOVE, expected);

    let no_parens = "\
fun f(unused: () -> Unit) {}
fun g() {
    f { }
}";
    let expected_no_parens = "\
fun f() {}
fun g() {
    f()
}";
    check(
        "A.kt",
        no_parens,
        "unused: () -> Unit",
        REMOVE,
        expected_no_parens,
    );

    let writer = workspace(
        "A.kt",
        "fun <T> f(unused: () -> Unit) {}\nfun g() { f<Int> { } }",
    );
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let call = call_syntax_nth(db, file, "f<Int>", 0);
    let range = trailing_range(&call).expect("expected trailing range");
    let text = &file.content(db)[usize::from(range.start())..usize::from(range.end())];
    assert_eq!(text, " { }");
}

#[test]
fn kotlin_refuses_hoisting_when_no_statement_before() {
    let cases = [
        (
            "expression-bodied function",
            "fun side(): Int = 1\nfun f(unused: Int): Int = 0\nfun g(): Int = f(side())",
        ),
        (
            "unbraced if",
            "fun side(): Int = 1\nfun f(unused: Int) {}\nfun g(c: Boolean) {\n    if (c) f(side())\n}",
        ),
        (
            "unbraced while",
            "fun side(): Int = 1\nfun f(unused: Int) {}\nfun g(c: Boolean) {\n    while (c) f(side())\n}",
        ),
        (
            "unbraced for",
            "fun side(): Int = 1\nfun f(unused: Int) {}\nfun g() {\n    for (i in 1..2) f(side())\n}",
        ),
        (
            "class property initializer",
            "fun side(): Int = 1\nfun f(unused: Int): Int = 0\nclass C { val x = f(side()) }",
        ),
        (
            "safe call receiver",
            "fun side(): Int = 1\nclass C { fun f(unused: Int) {} }\nfun g(c: C?) { c?.f(side()) }",
        ),
        (
            "short-circuit && RHS",
            "fun side(): Int = 1\nfun f(unused: Int): Boolean = true\nfun g(c: Boolean): Boolean { return c && f(side()) }",
        ),
        (
            "elvis RHS",
            "fun side(): Int = 1\nfun f(unused: Int): Int = 0\nfun g(x: Int?): Int { return x ?: f(side()) }",
        ),
    ];
    for (_label, source) in cases {
        refused(
            "A.kt",
            source,
            "unused: Int",
            REMOVE,
            &Refusal::NoStatementBefore,
        );
    }
}

#[test]
fn kotlin_refuses_hoisting_when_evaluation_order_or_smart_cast_conflicts() {
    // Impure earlier argument.
    refused(
        "A.kt",
        "fun a(): Int = 1\nfun b(): Int = 2\nfun f(keep: Int, unused: Int) {}\nfun g() { f(a(), b()) }",
        "unused: Int",
        REMOVE,
        &Refusal::EvaluationOrder,
    );

    // Impure receiver.
    refused(
        "A.kt",
        "fun side(): Int = 1\nclass C { fun f(unused: Int) {} }\nfun make(): C = C()\nfun g() { make().f(side()) }",
        "unused: Int",
        REMOVE,
        &Refusal::EvaluationOrder,
    );

    // Smart-cast dependency: THROW vs THROW does not conflict in order_matters,
    // so only `relies_on` prevents hoisting `x.length / b` ahead of `x!!`.
    refused(
        "A.kt",
        "fun f(keep: Any, unused: Int) {}\nfun g(x: String?, b: Int) { f(x!!, x.length / b) }",
        "unused: Int",
        REMOVE,
        &Refusal::EvaluationOrder,
    );
}

#[test]
fn kotlin_statement_of_and_infers_from_parameter_edge_cases() {
    let source = "\
class Box<T>
fun <T> openCall(): T = throw RuntimeException()
fun <T> id(x: T): T = x
fun <T> withLambda(block: () -> T): T = block()
fun take(a: Any, b: Any, c: Any, d: Any, e: Any, f: Any, g: Any, h: Any, i: Any) {}
fun test(cond: Boolean) {
    take(
        openCall(),
        openCall<Int>(),
        Box(),
        Box<String>(),
        id(1),
        if (cond) openCall() else 1,
        l@openCall<Int>(),
        @Suppress(\"X\") openCall<Int>(),
        withLambda<Int> { 1 }
    )
}";
    let writer = workspace("A.kt", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let call = call_syntax_nth(db, file, "take(", 1);
    let args = &call.arguments;

    // 0: openCall() -> infers from parameter -> NoStatement
    assert!(infers_from_parameter(&ev, &args[0].value));
    assert_eq!(
        statement_of(&ev, &args[0], false),
        Err(Refusal::NoStatement)
    );

    // 1: openCall<Int>() -> explicit type arg -> allowed
    assert!(!infers_from_parameter(&ev, &args[1].value));
    assert!(statement_of(&ev, &args[1], false).is_ok());

    // 2: Box() -> default constructor of generic class -> infers from parameter -> NoStatement
    assert!(infers_from_parameter(&ev, &args[2].value));
    assert_eq!(
        statement_of(&ev, &args[2], false),
        Err(Refusal::NoStatement)
    );

    // 3: Box<String>() -> explicit type arg -> allowed
    assert!(!infers_from_parameter(&ev, &args[3].value));
    assert!(statement_of(&ev, &args[3], false).is_ok());

    // 4: id(1) -> T is mentioned in parameter type -> allowed
    assert!(!infers_from_parameter(&ev, &args[4].value));
    assert!(statement_of(&ev, &args[4], false).is_ok());

    // 5: if (cond) openCall() else 1 -> one result branch infers -> NoStatement
    assert!(infers_from_parameter(&ev, &args[5].value));
    assert_eq!(
        statement_of(&ev, &args[5], false),
        Err(Refusal::NoStatement)
    );

    // 6: l@openCall<Int>() -> labeled expression -> NoStatement
    assert_eq!(
        statement_of(&ev, &args[6], false),
        Err(Refusal::NoStatement)
    );

    // 7: @Suppress("X") openCall<Int>() -> annotated expression -> NoStatement
    assert_eq!(
        statement_of(&ev, &args[7], false),
        Err(Refusal::NoStatement)
    );

    // 8: withLambda<Int> { 1 } -> explicit type arg with trailing lambda -> allowed
    assert!(!infers_from_parameter(&ev, &args[8].value));
    assert!(statement_of(&ev, &args[8], false).is_ok());
}

#[test]
fn kotlin_infers_from_parameter_for_lambda_and_explicit_generic_constructor() {
    let source = "\
class Holder<T>(val x: Int)
fun take(a: Any, b: (Int) -> Int) {}
fun test() {
    take(Holder(1), { it + 1 })
}";
    let writer = workspace("A.kt", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let call = call_syntax_nth(db, file, "take(", 1);
    // Holder(1) has explicit constructor whose param doesn't mention T.
    assert!(infers_from_parameter(&ev, &call.arguments[0].value));
    assert_eq!(
        statement_of(&ev, &call.arguments[0], false),
        Err(Refusal::NoStatement)
    );
    // Lambda always infers from parameter.
    assert!(infers_from_parameter(&ev, &call.arguments[1].value));
    assert_eq!(
        statement_of(&ev, &call.arguments[1], false),
        Err(Refusal::NoStatement)
    );
}

#[test]
fn direct_spread_and_enclosing_statement_helpers() {
    let kt = "\
fun f(vararg xs: Int) {}
fun side(): Int = 1
fun g(arr: IntArray) {
    f(*arr)
    val a = 1 + side()
}";
    let writer = workspace("A.kt", kt);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let spread_node = find_node_text(&root, SyntaxKind::KT_SPREAD_EXPR, "*arr");
    let inner = spread(&spread_node).expect("expected spread inner");
    assert_eq!(inner.text().to_string().trim(), "arr");

    let non_spread = find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "arr");
    assert!(spread(&non_spread).is_none());

    let call = find_node_containing(&root, SyntaxKind::KT_CALL_EXPR, "side()");
    let mut before = Effects::NONE;
    let stmt = enclosing_statement(&ev, &call, &mut before).expect("expected enclosing stmt");
    assert_eq!(stmt.kind(), SyntaxKind::KT_PROPERTY_DECL);
    assert_eq!(before, Effects::NONE);
}
