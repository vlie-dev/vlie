// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/call_locals.rs`: side-effect hoisting
//! during argument reordering and removal, unboxing effects, `SideEffectPolicy`
//! modes (`KeepAsStatement`, `Drop`, `Refuse`), local name clash resolution,
//! statement separators, Kotlin spreads, and type-inference / statement
//! refusals for Java and Kotlin.

use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::options::{ParameterChange, SideEffectPolicy};
use vlie_ide_edit::code_action_api::Refusal;

use super::{apply_options, assert_changes, assert_refuses_kind};

#[test]
fn pure_and_single_effect_reorders_do_not_hoist_locals() {
    let java = "\
class A {
    int next() { return 1; }
    void f(int a, int b) {}
    void g(int x, int y) {
        f(1, 2);
        f(x, y);
        f(next(), 10);
        f(10, next());
    }
}";
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#1, #0")],
        &["f(2, 1);", "f(y, x);", "f(10, next());", "f(next(), 10);"],
    );

    let kotlin = "\
package p;
public class A { public void f(int a, int b) {} }
// file: q/K.kt
package q
fun next(): Int = 1
fun g(a: p.A, x: Int, y: Int) {
    a.f(1, 2)
    a.f(x, y)
    a.f(next(), 10)
}";
    assert_changes(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#1, #0")],
        &["a.f(2, 1)", "a.f(y, x)", "a.f(10, next())"],
    );
}

#[test]
fn two_side_effecting_arguments_reordered_are_hoisted_in_java_and_kotlin() {
    let java = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    int third() { return 3; }
    void f(int a, int b, int c) {}
    void g() {
        f(first(), second(), third());
    }
}";
    // Swapping only #0 and #1 leaves #2 inline while hoisting #0 and #1.
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#1, #0, #2")],
        &["int a = first();\n        int b = second();\n        f(b, a, third());"],
    );

    // Swapping #1 and #2 with a conflicting #0 transitively hoists #0 as well.
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#0, #2, #1")],
        &[
            "int a = first();\n        int b = second();\n        int c = third();\n        f(a, c, b);",
        ],
    );

    let kotlin = "\
package p;
public class A { public void f(int a, int b, int c) {} }
// file: q/K.kt
package q
fun first(): Int = 1
fun second(): Int = 2
fun third(): Int = 3
fun g(obj: p.A) {
    obj.f(first(), second(), third())
}";
    assert_changes(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#1, #0, #2")],
        &["val a = first()\n    val b = second()\n    obj.f(b, a, third())"],
    );
}

#[test]
fn removed_side_effecting_argument_respects_all_three_side_effect_policies() {
    let java = "\
class A {
    int effect() { return 1; }
    int keep() { return 2; }
    void f(int a, int b) {}
    void g() {
        f(effect(), 10);
    }
    void h() {
        f(keep(), effect());
    }
}";
    // KeepAsStatement (default): hoists removed effect as statement, and hoists
    // earlier conflicting kept argument `keep()` before it.
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#1")],
        &["effect();\n        f(10);"],
    );
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#0")],
        &["int a = keep();\n        effect();\n        f(a);"],
    );

    // Drop: drops the side-effecting call when nothing depends on it.
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#1"), ("keep_side_effects", "drop")],
        &["void g() {\n        f(10);\n    }"],
    );

    // Refuse: refuses when a removed argument has side effects.
    assert_refuses_kind(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#1"), ("keep_side_effects", "refuse")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );

    // Refuse still succeeds when the removed argument is pure.
    let pure_removed = "\
class A {
    void f(int a, int b) {}
    void g(int x) { f(x, 2); }
}";
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Existing {
            old_index: 1,
            new_type: None,
            new_name: None,
            is_vararg: None,
        }]),
        side_effect_policy: SideEffectPolicy::Refuse,
        ..Default::default()
    };
    let out = apply_options("A.java", pure_removed, "f(int", &opts).unwrap();
    assert!(out.contains("void g(int x) { f(2); }"), "{out}");
}

#[test]
fn removed_side_effecting_argument_in_kotlin_respects_all_policies() {
    let kotlin = "\
package p;
public class A { public void f(int a, int b) {} }
// file: q/K.kt
package q
fun effect(): Int = 1
fun g(obj: p.A) {
    obj.f(effect(), 2)
}";
    assert_changes(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#1")],
        &["effect()\n    obj.f(2)"],
    );
    assert_changes(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#1"), ("keep_side_effects", "drop")],
        &["fun g(obj: p.A) {\n    obj.f(2)\n}"],
    );
    assert_refuses_kind(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#1"), ("keep_side_effects", "refuse")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );
}

#[test]
fn drop_policy_refuses_local_assignment_and_kotlin_smart_cast_dependencies() {
    // Definite assignment to a local inside the removed argument cannot be dropped.
    let local_assign = "\
class A {
    void f(int a, int b) {}
    int g() {
        int local;
        f(local = 42, 1);
        return local;
    }
}";
    assert_refuses_kind(
        "A.java",
        local_assign,
        "f(int",
        &[("parameters", "#1"), ("keep_side_effects", "drop")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );

    // Kotlin smart-cast established by `x!!` and used later cannot be dropped.
    let smart_cast = "\
package p;
public class A { public void f(Object a, int b) {} }
// file: q/K.kt
package q
fun g(obj: p.A, s: String?): Int {
    obj.f(s!!, 1)
    return s.length
}";
    assert_refuses_kind(
        "p/A.java",
        smart_cast,
        "f(Object",
        &[("parameters", "#1"), ("keep_side_effects", "drop")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );
}

#[test]
fn unboxing_removed_argument_is_refused_under_keep_and_refuse_policies() {
    let java = "\
class A {
    static Integer boxed() { return null; }
    void f(int a, int b) {}
    void g() { f(1, boxed()); }
}";
    assert_refuses_kind(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#0")],
        |r| matches!(r, Refusal::NoStatement),
        "Refusal::NoStatement",
    );
    assert_refuses_kind(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#0"), ("keep_side_effects", "refuse")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );

    let kotlin = "\
package p;
public class A {
    public static Integer boxed() { return null; }
    public void f(int a, int b) {}
}
// file: q/K.kt
package q
fun g(obj: p.A) { obj.f(1, p.A.boxed()) }";
    assert_refuses_kind(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#0")],
        |r| matches!(r, Refusal::NoStatement),
        "Refusal::NoStatement",
    );
    assert_refuses_kind(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#0"), ("keep_side_effects", "refuse")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );
}

#[test]
fn hoisted_local_names_avoid_locals_parameters_fields_nested_scopes_and_defaults() {
    // Existing local `a`, parameter `b`, and already-suffixed `a0` force `a1` and `b0`.
    let clashes = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int b) {}
    void g(int b) {
        int a = 0;
        int a0 = 0;
        f(first(), second());
    }
}";
    assert_changes(
        "A.java",
        clashes,
        "f(int",
        &[("parameters", "#1, #0")],
        &["int a1 = first();", "int b0 = second();", "f(b0, a1);"],
    );

    // Nested block, lambda, and anonymous class identifiers in the enclosing
    // method are all avoided by `enclosing_identifiers`.
    let nested_scopes = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int b) {}
    void g() {
        f(first(), second());
        {
            int a = 1;
        }
        Runnable r = () -> { int b = 2; };
    }
}";
    assert_changes(
        "A.java",
        nested_scopes,
        "f(int",
        &[("parameters", "#1, #0")],
        &["int a0 = first();", "int b0 = second();", "f(b0, a0);"],
    );

    // Multiple calls in the same file pick distinct hoisted local names.
    let multi_calls = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int b) {}
    void g() {
        f(first(), second());
        f(first(), second());
    }
}";
    assert_changes(
        "A.java",
        multi_calls,
        "f(int",
        &[("parameters", "#1, #0")],
        &[
            "int a = first();",
            "int b = second();",
            "f(b, a);",
            "int a0 = first();",
            "int b0 = second();",
            "f(b0, a0);",
        ],
    );

    // Added default declaring lambda parameter `a` prevents hoisted local `a`.
    let default_declares = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int b) {}
    void g() {
        f(first(), second());
    }
}";
    assert_changes(
        "A.java",
        default_declares,
        "f(int",
        &[(
            "parameters",
            "#1, #0, java.util.function.IntUnaryOperator op = a -> a",
        )],
        &[
            "int a0 = first();",
            "int b = second();",
            "f(b, a0, a -> a);",
        ],
    );
}

#[test]
fn hoisted_local_in_kotlin_handles_java_param_named_like_kotlin_keyword() {
    // `val` is a valid Java identifier, but a Kotlin hard keyword, so Kotlin
    // hoisting escapes it with backticks.
    let source = "\
package p;
public class A {
    public void f(int val, int b) {}
}
// file: q/K.kt
package q
fun first(): Int = 1
fun second(): Int = 2
fun g(obj: p.A) {
    obj.f(first(), second())
}";
    assert_changes(
        "p/A.java",
        source,
        "f(int",
        &[("parameters", "#1, #0")],
        &["val `val` = first()", "val b = second()", "obj.f(b, `val`)"],
    );
}

#[test]
fn inline_statement_separator_uses_space_in_java_and_semicolon_in_kotlin() {
    let java = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int b) {}
    void g() { f(first(), second()); }
}";
    assert_changes(
        "A.java",
        java,
        "f(int",
        &[("parameters", "#1, #0")],
        &["void g() { int a = first(); int b = second(); f(b, a); }"],
    );

    let kotlin = "\
package p;
public class A { public void f(int a, int b) {} }
// file: q/K.kt
package q
fun first(): Int = 1
fun second(): Int = 2
fun g(obj: p.A) { obj.f(first(), second()) }";
    assert_changes(
        "p/A.java",
        kotlin,
        "f(int",
        &[("parameters", "#1, #0")],
        &["fun g(obj: p.A) { val a = first(); val b = second(); obj.f(b, a) }"],
    );
}

#[test]
fn hoisting_refuses_conflicting_callee_earlier_expr_and_non_statement_sites() {
    // Side-effecting callee conflicts with hoisted arguments.
    let effect_callee = "\
class A {
    A target() { return this; }
    int first() { return 1; }
    int second() { return 2; }
    void f(int a, int b) {}
    void g() { target().f(first(), second()); }
}";
    assert_refuses_kind(
        "A.java",
        effect_callee,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );

    // Earlier side-effecting operand in the same statement conflicts with hoisting.
    let earlier_operand = "\
class A {
    int first() { return 1; }
    int second() { return 2; }
    int f(int a, int b) { return a + b; }
    int g() { return first() + f(first(), second()); }
}";
    assert_refuses_kind(
        "A.java",
        earlier_operand,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );

    // Short-circuit RHS and ternary branch cannot hoist statements before the outer stmt.
    for expr in [
        "boolean r = flag && f(first(), second());",
        "boolean r = flag ? f(first(), second()) : false;",
    ] {
        let source = format!(
            "class A {{
    int first() {{ return 1; }}
    int second() {{ return 2; }}
    boolean f(int a, int b) {{ return a == b; }}
    void g(boolean flag) {{ {expr} }}
}}"
        );
        assert_refuses_kind(
            "A.java",
            &source,
            "f(int",
            &[("parameters", "#1, #0")],
            |r| matches!(r, Refusal::NoStatementBefore),
            "Refusal::NoStatementBefore",
        );
    }

    // Kotlin expression-body function has no statement list to hoist into.
    let kt_expr_body = "\
package p;
public class A { public int f(int a, int b) { return a + b; } }
// file: q/K.kt
package q
fun first(): Int = 1
fun second(): Int = 2
fun g(obj: p.A): Int = obj.f(first(), second())";
    assert_refuses_kind(
        "p/A.java",
        kt_expr_body,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::NoStatementBefore),
        "Refusal::NoStatementBefore",
    );
}

#[test]
fn kotlin_spread_argument_with_hoisted_prefix_and_expected_type_refusals() {
    // Hoisting earlier conflicting arguments leaves a trailing Kotlin spread intact.
    let spread_reorder = "\
package p;
public class A {
    public void f(int a, int b, String... rest) {}
}
// file: q/K.kt
package q
fun first(): Int = 1
fun second(): Int = 2
fun g(obj: p.A, arr: Array<String>) {
    obj.f(first(), second(), *arr)
}";
    assert_changes(
        "p/A.java",
        spread_reorder,
        "f(int",
        &[("parameters", "#1, #0, #2")],
        &["val a = first()", "val b = second()", "obj.f(b, a, *arr)"],
    );

    // Numeric literal for `long` parameter cannot be hoisted into an untyped Kotlin `val`.
    let long_literal = "\
package p;
public class A { public void f(int a, long b) {} }
// file: q/K.kt
package q
fun first(): Int = 1
fun flag(): Boolean = true
fun g(obj: p.A) {
    obj.f(first(), if (flag()) 1 else -2)
}";
    assert_refuses_kind(
        "p/A.java",
        long_literal,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::NoStatement),
        "Refusal::NoStatement",
    );

    // Generic call whose type argument is inferred from the parameter cannot be hoisted.
    let generic_inferred = "\
package p;
import java.util.List;
public class A { public void f(int a, List<String> b) {} }
// file: q/K.kt
package q
fun first(): Int = 1
fun <T> mkList(): List<T> = throw IllegalStateException()
fun g(obj: p.A) {
    obj.f(first(), mkList())
}";
    assert_refuses_kind(
        "p/A.java",
        generic_inferred,
        "f(int",
        &[("parameters", "#1, #0")],
        |r| matches!(r, Refusal::NoStatement),
        "Refusal::NoStatement",
    );
}

#[test]
fn hoisted_java_local_adds_import_for_cross_package_type() {
    let source = "\
package q;
import p.Item;
public class Api {
    public Item make() { return new Item(); }
    public int next() { return 1; }
    public void f(Item item, int n) {}
}
// file: p/Item.java
package p;
public class Item {}
// file: r/Client.java
package r;
import q.Api;
class Client {
    void g(Api api) {
        api.f(api.make(), api.next());
    }
}";
    assert_changes(
        "q/Api.java",
        source,
        "f(Item",
        &[("parameters", "#1, #0")],
        &[
            "import p.Item;",
            "Item item = api.make();",
            "int n = api.next();",
            "api.f(n, item);",
        ],
    );
}
