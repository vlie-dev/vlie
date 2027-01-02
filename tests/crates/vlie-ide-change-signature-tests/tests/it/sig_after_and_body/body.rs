// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/body.rs` (parameter renames in bodies,
//! removed-parameter usage checks, local/pattern/overrider collisions,
//! field hiding vs qualified access, nested scopes, and return-type changes).

use vlie_ide_edit::code_action_api::Refusal;

use super::{assert_changes, assert_refusal_variant, assert_refuses};

const LOCAL_COLLISION: &str = "collides with a local or pattern variable in the body";
const FIELD_HIDING: &str = "would hide what the body uses that name for";
const OVERRIDER_COLLISION: &str = "collides with an existing parameter in an overrider";

#[test]
fn rename_parameter_in_java_method_and_constructor_bodies() {
    let method_src = "\
class MathBox {
    int scale(int factor, int value) {
        if (factor <= 0) {
            return scale(1, value);
        }
        return factor * value + factor;
    }
}";
    assert_changes(
        "MathBox.java",
        method_src,
        "scale(int",
        &[("parameters", "#0 int mult, #1 int amount")],
        &[
            "int scale(int mult, int amount)",
            "if (mult <= 0)",
            "return scale(1, amount);",
            "return mult * amount + mult;",
        ],
    );

    let ctor_src = "\
class Point {
    final int x;
    final int y;
    Point(int a, int b) {
        this.x = a;
        this.y = b;
    }
}";
    assert_changes(
        "Point.java",
        ctor_src,
        "Point(int",
        &[("parameters", "#0 int px, #1 int py")],
        &["Point(int px, int py)", "this.x = px;", "this.y = py;"],
    );
}

#[test]
fn rename_parameter_in_kotlin_overrider_block_and_expression_bodies() {
    let source = "\
public class Base {
    public int calc(int a, int b) {
        return a + b;
    }
}
// file: KtBlock.kt
class KtBlock : Base() {
    override fun calc(a: Int, b: Int): Int {
        val sum = a + b
        return sum + a
    }
}
// file: KtExpr.kt
class KtExpr : Base() {
    override fun calc(a: Int, b: Int): Int = a * 2 + b
}";

    assert_changes(
        "Base.java",
        source,
        "calc(int",
        &[("parameters", "#0 int lhs, #1 int rhs")],
        &[
            "public int calc(int lhs, int rhs)",
            "return lhs + rhs;",
            "override fun calc(lhs: Int, rhs: Int): Int {",
            "val sum = lhs + rhs",
            "return sum + lhs",
            "override fun calc(lhs: Int, rhs: Int): Int = lhs * 2 + rhs",
        ],
    );
}

#[test]
fn rename_parameter_in_kotlin_lambdas_string_templates_and_named_args() {
    let source = "\
public class Base {
    public String format(String tag, int count) {
        return tag + count;
    }
}
// file: KtSub.kt
class KtSub : Base() {
    private fun helper(tag: String, count: Int): String = \"$tag:$count\"

    override fun format(tag: String, count: Int): String {
        val fn: (Int) -> String = { step -> \"$tag:${count + step}\" }
        return helper(tag = tag, count = count) + fn(1)
    }
}";

    // Named argument labels (`tag =`, `count =`) stay untouched while their
    // value expressions, string template interpolations, and lambda captures
    // are renamed.
    assert_changes(
        "Base.java",
        source,
        "format(String",
        &[("parameters", "#0 String label, #1 int total")],
        &[
            "override fun format(label: String, total: Int): String",
            "\"$label:${total + step}\"",
            "helper(tag = label, count = total)",
        ],
    );
}

#[test]
fn rename_parameter_to_kotlin_keyword_quotes_with_backticks_in_kotlin() {
    let source = "\
public class Base {
    public int check(int x) {
        return x + 1;
    }
}
// file: KtSub.kt
class KtSub : Base() {
    override fun check(x: Int): Int = x * 2
}";

    for kw in ["val", "when", "fun", "object"] {
        let param = format!("#0 int {kw}");
        assert_changes(
            "Base.java",
            source,
            "check(int",
            &[("parameters", param.as_str())],
            &[
                &format!("public int check(int {kw})"),
                &format!("return {kw} + 1;"),
                &format!("override fun check(`{kw}`: Int): Int = `{kw}` * 2"),
            ],
        );
    }
}

#[test]
fn swap_two_parameter_names_in_java_and_kotlin_bodies() {
    // Existing parameters are excluded from `other_simple_names`, so swapping
    // their names does not falsely trigger a hiding refusal.
    let source = "\
public class Base {
    public int sub(int a, int b) {
        return a - b;
    }
}
// file: KtSub.kt
class KtSub : Base() {
    override fun sub(a: Int, b: Int): Int = a - b
}";

    assert_changes(
        "Base.java",
        source,
        "sub(int",
        &[("parameters", "#0 int b, #1 int a")],
        &[
            "public int sub(int b, int a)",
            "return b - a;",
            "override fun sub(b: Int, a: Int): Int = b - a",
        ],
    );
}

#[test]
fn overrider_parameter_name_collision_refuses_in_java_and_kotlin() {
    // Java overrider uses `x` for #0; renaming #1 to `x` collides in `Sub`.
    let java_sub = "\
public class Base {
    public int f(int a, int b) { return a + b; }
}
class Sub extends Base {
    @Override
    public int f(int x, int b) { return x + b; }
}";
    assert_refuses(
        "Base.java",
        java_sub,
        "f(int",
        &[("parameters", "#0, #1 int x")],
        OVERRIDER_COLLISION,
    );
    assert_refuses(
        "Base.java",
        java_sub,
        "f(int",
        &[("parameters", "#0, #1, int x = 0")],
        OVERRIDER_COLLISION,
    );

    // Kotlin overrider uses `x` for #0; renaming #1 to `x` or adding `x` collides.
    let kt_sub = "\
public abstract class Base {
    public abstract int f(int a, int b);
}
// file: KtSub.kt
class KtSub : Base() {
    override fun f(x: Int, b: Int): Int = x + b
}";
    assert_refuses(
        "Base.java",
        kt_sub,
        "f(int",
        &[("parameters", "#0, #1 int x")],
        OVERRIDER_COLLISION,
    );
    assert_refuses(
        "Base.java",
        kt_sub,
        "f(int",
        &[("parameters", "#0, #1, int x = 0")],
        OVERRIDER_COLLISION,
    );
}

#[test]
fn removed_parameter_used_in_body_refuses_java_and_kotlin() {
    // Direct use in Java method body.
    let java_used = "\
class B {
    int f(int a, int b) { return a + b; }
}";
    assert_refusal_variant(
        "B.java",
        java_used,
        "f(int",
        &[("parameters", "#0")],
        Refusal::Used,
    );

    // Use inside an anonymous class within Java method body.
    let java_anon_used = "\
class B {
    Runnable f(int a, int b) {
        return new Runnable() {
            @Override public void run() { int v = b; }
        };
    }
}";
    assert_refusal_variant(
        "B.java",
        java_anon_used,
        "f(int",
        &[("parameters", "#0")],
        Refusal::Used,
    );

    // Use inside a Kotlin overrider block body.
    let kt_block_used = "\
public class B {
    public int f(int a, int b) { return a; }
}
// file: K.kt
class K : B() {
    override fun f(a: Int, b: Int): Int {
        return a + b
    }
}";
    assert_refusal_variant(
        "B.java",
        kt_block_used,
        "f(int",
        &[("parameters", "#0")],
        Refusal::Used,
    );

    // Use inside a Kotlin overrider expression body (`= expr`).
    let kt_expr_used = "\
public class B {
    public int f(int a, int b) { return a; }
}
// file: K.kt
class K : B() {
    override fun f(a: Int, b: Int): Int = a + b
}";
    assert_refusal_variant(
        "B.java",
        kt_expr_used,
        "f(int",
        &[("parameters", "#0")],
        Refusal::Used,
    );
}

#[test]
fn removed_parameter_unused_including_kotlin_named_arg_label_succeeds() {
    // `b` is never read in either body; `helper(b = 1)` only uses `b` as a
    // Kotlin named argument label (`is_kotlin_arg_label`).
    let source = "\
public class B {
    public int f(int a, int b) { return a; }
}
// file: K.kt
class K : B() {
    private fun helper(b: Int): Int = b
    override fun f(a: Int, b: Int): Int = a + helper(b = 1)
}";

    assert_changes(
        "B.java",
        source,
        "f(int",
        &[("parameters", "#0")],
        &[
            "public int f(int a)",
            "override fun f(a: Int): Int = a + helper(b = 1)",
        ],
    );
}

#[test]
fn java_body_declared_names_refuse_rename_and_add_collisions() {
    let cases = [
        // Local variable (`DECLARATOR`)
        ("class B { void f(int a) { int x = 1; } }", "x"),
        // Enhanced-for variable (`FOR_EACH_STMT`)
        (
            "class B { void f(int a) { for (String item : new String[0]) {} } }",
            "item",
        ),
        // Catch parameter (`CATCH_CLAUSE`)
        (
            "class B { void f(int a) { try {} catch (RuntimeException ex) {} } }",
            "ex",
        ),
        // Lambda parameter (`PARAM`)
        (
            "import java.util.function.IntUnaryOperator;\n\
             class B { void f(int a) { IntUnaryOperator fn = (int p) -> p + 1; } }",
            "p",
        ),
        // Instanceof type pattern (`TYPE_PATTERN`)
        (
            "class B { void f(Object a) { if (a instanceof String text) {} } }",
            "text",
        ),
        // Record pattern component (`RECORD_PATTERN` / nested `TYPE_PATTERN`)
        (
            "record Pair(int first, int second) {}\n\
             class B { void f(Object a) { if (a instanceof Pair(int k, int v)) {} } }",
            "k",
        ),
    ];

    for (source, name) in cases {
        let rename = format!("#0 :{name}");
        assert_refuses(
            "B.java",
            source,
            "f(",
            &[("parameters", rename.as_str())],
            LOCAL_COLLISION,
        );
        let add = format!("#0, int {name} = 0");
        assert_refuses(
            "B.java",
            source,
            "f(",
            &[("parameters", add.as_str())],
            LOCAL_COLLISION,
        );
    }
}

#[test]
fn kotlin_body_declared_names_refuse_rename_and_add_collisions() {
    let cases = [
        // Local val (`KT_PROPERTY_DECL`)
        (
            "override fun f(a: Int): Int { val localVal = 1; return a + localVal }",
            "localVal",
        ),
        // Local var (`KT_PROPERTY_DECL`)
        (
            "override fun f(a: Int): Int { var localVar = 1; return a + localVar }",
            "localVar",
        ),
        // Lambda parameter (`KT_PARAM`)
        (
            "override fun f(a: Int): Int { val fn = { step: Int -> step + a }; return fn(1) }",
            "step",
        ),
        // Destructuring component (`KT_DESTRUCTURING_COMPONENT`)
        (
            "override fun f(a: Int): Int { val (left, right) = Pair(1, 2); return a + left + right }",
            "left",
        ),
    ];

    for (kt_body, name) in cases {
        let source = format!(
            "public class B {{ public int f(int a) {{ return a; }} }}\n\
             // file: K.kt\n\
             class K : B() {{\n    {kt_body}\n}}"
        );
        let rename = format!("#0 int {name}");
        assert_refuses(
            "B.java",
            &source,
            "f(int",
            &[("parameters", rename.as_str())],
            LOCAL_COLLISION,
        );
        let add = format!("#0, int {name} = 0");
        assert_refuses(
            "B.java",
            &source,
            "f(int",
            &[("parameters", add.as_str())],
            LOCAL_COLLISION,
        );
    }
}

#[test]
fn nested_and_anonymous_class_declarations_do_not_collide_with_enclosing_params() {
    // Java local class and anonymous class have their own scope (JLS 6.4).
    let java_nested = "\
class B {
    int f(int a) {
        class Local {
            int hidden;
            int helper(int innerParam) {
                int localVar = innerParam;
                return localVar;
            }
        }
        Runnable r = new Runnable() {
            @Override public void run() {
                int anonLocal = 1;
            }
        };
        r.run();
        return a + new Local().helper(1);
    }
}";
    assert_changes(
        "B.java",
        java_nested,
        "f(int",
        &[("parameters", "#0 int localVar, int anonLocal = 0")],
        &[
            "int f(int localVar, int anonLocal)",
            "return localVar + new Local().helper(1);",
        ],
    );

    // Kotlin anonymous object inside method body has its own scope.
    let kt_nested = "\
public class B {
    public int f(int a) { return a; }
}
// file: K.kt
class K : B() {
    override fun f(a: Int): Int {
        val r = object : Runnable {
            override fun run() {
                val innerVal = 1
            }
        }
        r.run()
        return a
    }
}";
    assert_changes(
        "B.java",
        kt_nested,
        "f(int",
        &[("parameters", "#0 int innerVal")],
        &[
            "public int f(int innerVal)",
            "override fun f(innerVal: Int): Int",
        ],
    );
}

#[test]
fn field_hiding_unqualified_refuses_while_qualified_access_succeeds() {
    // Java unqualified field read refuses both rename and add.
    let java_unqual = "\
class B {
    int count = 5;
    int f(int a) { return a + count; }
}";
    assert_refuses(
        "B.java",
        java_unqual,
        "f(int",
        &[("parameters", "#0 int count")],
        FIELD_HIDING,
    );
    assert_refuses(
        "B.java",
        java_unqual,
        "f(int",
        &[("parameters", "#0, int count = 0")],
        FIELD_HIDING,
    );

    // Java qualified `this.count` and `other.count` succeed.
    let java_qual = "\
class B {
    int count = 5;
    int f(int a, B other) { return a + this.count + other.count; }
}";
    assert_changes(
        "B.java",
        java_qual,
        "f(int",
        &[("parameters", "#0 int count, #1")],
        &[
            "int f(int count, B other)",
            "return count + this.count + other.count;",
        ],
    );

    // Kotlin unqualified property read refuses.
    let kt_unqual = "\
public class B {
    public int f(int a) { return a; }
}
// file: K.kt
class K : B() {
    val count: Int = 5
    override fun f(a: Int): Int = a + count
}";
    assert_refuses(
        "B.java",
        kt_unqual,
        "f(int",
        &[("parameters", "#0 int count")],
        FIELD_HIDING,
    );

    // Kotlin qualified `this.count`, `other.count`, and safe `other?.count` succeed.
    let kt_qual = "\
public class B {
    public int f(int a) { return a; }
}
// file: K.kt
class Box(val count: Int)
class K : B() {
    val count: Int = 5
    fun read(other: Box?): Int = other?.count ?: 0
    override fun f(a: Int): Int {
        val box: Box? = Box(1)
        return a + this.count + (box?.count ?: 0)
    }
}";
    assert_changes(
        "B.java",
        kt_qual,
        "f(int",
        &[("parameters", "#0 int count")],
        &[
            "override fun f(count: Int): Int",
            "return count + this.count + (box?.count ?: 0)",
        ],
    );

    // Anonymous class inside body using enclosing unqualified field `count` refuses.
    let anon_field = "\
class B {
    int count = 5;
    Runnable f(int a) {
        return new Runnable() {
            @Override public void run() { int v = count + a; }
        };
    }
}";
    assert_refuses(
        "B.java",
        anon_field,
        "f(int",
        &[("parameters", "#0 int count")],
        FIELD_HIDING,
    );
}

#[test]
fn unqualified_method_call_not_hidden_while_class_name_is_protected() {
    // Calling `helper()` does not prevent naming a parameter `helper`.
    let method_call = "\
class B {
    int helper() { return 1; }
    int f(int a) { return a + helper(); }
}";
    assert_changes(
        "B.java",
        method_call,
        "f(int",
        &[("parameters", "#0 int helper")],
        &["int f(int helper)", "return helper + helper();"],
    );

    // Using `Math.max(...)` prevents naming a parameter `Math` (JLS 6.4.2).
    let class_obscured = "\
class B {
    int f(int a) { return Math.max(a, 1); }
}";
    assert_refuses(
        "B.java",
        class_obscured,
        "f(int",
        &[("parameters", "#0 int Math")],
        FIELD_HIDING,
    );
}

#[test]
fn return_type_changes_void_non_void_widening_narrowing_and_kotlin_unit() {
    // Java `void -> int` succeeds when both Java and Kotlin bodies throw.
    let void_to_int = "\
public class B {
    public void f(int a) { throw new RuntimeException(); }
    void use() { f(1); }
}
// file: K.kt
class K : B() {
    override fun f(a: Int) { throw RuntimeException() }
}";
    assert_changes(
        "B.java",
        void_to_int,
        "f(int",
        &[("return_type", "int")],
        &["public int f(int a)", "override fun f(a: Int): Int {"],
    );

    // Java `int -> void` succeeds on throwing bodies and removes `: Int` in Kotlin.
    let int_to_void = "\
public class B {
    public int f(int a) { throw new RuntimeException(); }
    void use() { f(1); }
}
// file: K.kt
class K : B() {
    override fun f(a: Int): Int { throw RuntimeException() }
}";
    assert_changes(
        "B.java",
        int_to_void,
        "f(int",
        &[("return_type", "void")],
        &["public void f(int a)", "override fun f(a: Int) {"],
    );

    // Widening `String -> Object` updates Kotlin expression body `= s` to `: Any`.
    let widen_kt_expr = "\
public class B {
    public String f(String s) { return s; }
}
// file: K.kt
class K : B() {
    override fun f(s: String): String = s
}";
    assert_changes(
        "B.java",
        widen_kt_expr,
        "f(String",
        &[("return_type", "Object")],
        &[
            "public Object f(String s)",
            "override fun f(s: String): Any",
        ],
    );

    // Java `void -> int` refuses when body falls through without returning.
    assert_refuses(
        "B.java",
        "class B { void f() {} }",
        "f()",
        &[("return_type", "int")],
        "the end of the body",
    );

    // Java `int -> void` refuses when body returns a value.
    assert_refuses(
        "B.java",
        "class B { int f() { return 42; } }",
        "f()",
        &[("return_type", "void")],
        "a `return`",
    );

    // Abstract method `int -> void` refuses when a caller uses the return value.
    assert_refuses(
        "B.java",
        "abstract class B { abstract int f(); void g() { int x = f(); } }",
        "f()",
        &[("return_type", "void")],
        "a use of the result",
    );
}
