// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/named_calls.rs` and
//! `signature/own_calls.rs`: Kotlin named-argument rewriting (rename, reorder,
//! remove, add, mixed positional/named, trailing lambdas, side-effect
//! policies, keyword escaping) and own/recursive/super/overload-checked calls.

use vlie_ide_edit::code_action_api::Refusal;

use super::{apply_answers_raw, assert_changes, assert_refuses_kind};

#[test]
fn kotlin_named_call_updates_labels_on_parameter_rename_only() {
    // Even when call argument count and order do not change, renaming a
    // parameter rewrites its Kotlin named-argument labels.
    let source = "\
package p;
public class Api {
    public void send(int host, int port) {}
}
// file: q/K.kt
package q
class KtApi : p.Api() {
    override fun send(host: Int, port: Int) {}
}
fun use(k: KtApi) {
    k.send(host = 1, port = 80)
    k.send(port = 443, host = 2)
}";
    assert_changes(
        "p/Api.java",
        source,
        "send(int",
        &[("parameters", "#0 :target, #1")],
        &[
            "override fun send(target: Int, port: Int)",
            "k.send(target = 1, port = 80)",
            "k.send(port = 443, target = 2)",
        ],
    );
}

#[test]
fn kotlin_named_call_uses_override_parameter_names_when_not_renamed() {
    // Override has its own parameter names `left`, `right`. Reordering converts
    // positional `1` to `left = 1` using the override's name, not Java's `a`.
    let source = "\
package p;
public class Api {
    public void pair(int a, int b) {}
}
// file: q/K.kt
package q
class KtApi : p.Api() {
    override fun pair(left: Int, right: Int) {}
}
fun use(k: KtApi) {
    k.pair(1, right = 2)
}";
    assert_changes(
        "p/Api.java",
        source,
        "pair(int",
        &[("parameters", "#1, #0")],
        &[
            "override fun pair(right: Int, left: Int)",
            "k.pair(left = 1, right = 2)",
        ],
    );

    // Renaming Java `a` -> `first` updates `left` to `first` while keeping `right`.
    assert_changes(
        "p/Api.java",
        source,
        "pair(int",
        &[("parameters", "#1, #0 :first")],
        &[
            "override fun pair(right: Int, first: Int)",
            "k.pair(first = 1, right = 2)",
        ],
    );
}

#[test]
fn kotlin_named_call_keeps_unchanged_positional_prefix_and_names_shifted_args() {
    let source = "\
package p;
public class Api {
    public void tri(int a, int b, int c) {}
}
// file: q/K.kt
package q
class KtApi : p.Api() {
    override fun tri(a: Int, b: Int, c: Int) {}
}
fun use(k: KtApi) {
    k.tri(1, 2, c = 3)
}";
    // Keeping #0 and #1 in place while adding `d` at the end preserves positional `1, 2`.
    assert_changes(
        "p/Api.java",
        source,
        "tri(int",
        &[("parameters", "#0, #1, #2, int d = 4")],
        &["k.tri(1, 2, c = 3, d = 4)"],
    );

    // Removing #0 shifts #1 from index 1 to index 0, so `2` becomes named `b = 2`.
    assert_changes(
        "p/Api.java",
        source,
        "tri(int",
        &[("parameters", "#1, #2")],
        &["k.tri(b = 2, c = 3)"],
    );

    // Inserting a new parameter at index 0 shifts #0 and #1, so both become named.
    assert_changes(
        "p/Api.java",
        source,
        "tri(int",
        &[("parameters", "int lead = 0, #0, #1, #2")],
        &["k.tri(a = 1, b = 2, c = 3, lead = 0)"],
    );

    // Adding an empty-default vararg omits it from the named call.
    assert_changes(
        "p/Api.java",
        source,
        "tri(int",
        &[("parameters", "#0, #1, #2, String... extra = ")],
        &["k.tri(1, 2, c = 3)"],
    );
}

#[test]
fn kotlin_named_call_removing_arguments_respects_all_side_effect_policies() {
    let source = "\
package p;
public class Api {
    public void exec(int a, int b) {}
}
// file: q/K.kt
package q
fun effect(): Int = 1
class KtApi : p.Api() {
    override fun exec(a: Int, b: Int) {}
}
fun use(k: KtApi) {
    k.exec(b = 2, a = effect())
}";
    // Default KeepAsStatement hoists the removed side-effecting named arg.
    assert_changes(
        "p/Api.java",
        source,
        "exec(int",
        &[("parameters", "#1")],
        &["effect()", "k.exec(b = 2)"],
    );

    // Drop drops the removed side-effecting named arg when nothing relies on it.
    assert_changes(
        "p/Api.java",
        source,
        "exec(int",
        &[("parameters", "#1"), ("keep_side_effects", "drop")],
        &["fun use(k: KtApi) {\n    k.exec(b = 2)\n}"],
    );

    // Refuse returns EvaluationOrder.
    assert_refuses_kind(
        "p/Api.java",
        source,
        "exec(int",
        &[("parameters", "#1"), ("keep_side_effects", "refuse")],
        |r| matches!(r, Refusal::EvaluationOrder),
        "Refusal::EvaluationOrder",
    );

    // Removing a pure named arg succeeds even under Refuse.
    let pure = "\
package p;
public class Api { public void exec(int a, int b) {} }
// file: q/K.kt
package q
class KtApi : p.Api() { override fun exec(a: Int, b: Int) {} }
fun use(k: KtApi) { k.exec(b = 2, a = 1) }";
    assert_changes(
        "p/Api.java",
        pure,
        "exec(int",
        &[("parameters", "#1"), ("keep_side_effects", "refuse")],
        &["k.exec(b = 2)"],
    );
}

#[test]
fn kotlin_named_call_with_trailing_lambda_keeps_or_names_lambda() {
    let source = "\
package p;
public class Api {
    public void run(int count, Runnable fn) {}
}
// file: q/K.kt
package q
class KtApi : p.Api() {
    override fun run(count: Int, fn: Runnable) {}
}
fun use(k: KtApi) {
    k.run(count = 1) { }
}";
    // Keeping `fn` last keeps the trailing lambda outside parentheses.
    let kept = apply_answers_raw(
        "p/Api.java",
        source,
        "run(int",
        &[("parameters", "#0 :times, int delay = 5, #1")],
    )
    .unwrap();
    assert!(kept.contains("k.run(times = 1, delay = 5) { }"), "{kept}");

    // Moving `fn` before `count` moves the lambda inside parentheses as `fn = { }`.
    let moved =
        apply_answers_raw("p/Api.java", source, "run(int", &[("parameters", "#1, #0")]).unwrap();
    assert!(moved.contains("k.run(count = 1, fn = { })"), "{moved}");
}

#[test]
fn kotlin_named_call_escapes_keyword_names_and_preserves_arg_comments() {
    let source = "\
package p;
public class Api {
    public void run(int a, int b) {}
}
// file: q/K.kt
package q
class KtApi : p.Api() {
    override fun run(a: Int, b: Int) {}
}
fun use(k: KtApi) {
    k.run(
        a = 1, // first
        b = 2 // second
    )
}";
    assert_changes(
        "p/Api.java",
        source,
        "run(int",
        &[("parameters", "#0 :in, #1 :object, int val = 3")],
        &["`in` = 1, // first", "`object` = 2, // second", "`val` = 3"],
    );
}

#[test]
fn direct_recursion_in_java_and_kotlin_rewrites_with_rename_reorder_and_default() {
    let source = "\
package p;
public class Rec {
    public int sum(int n, int acc) {
        if (n <= 0) return acc;
        return sum(n - 1, acc + n);
    }
    public int selfThis(int n, int acc) {
        if (n <= 0) return acc;
        return this.selfThis(n - 1, acc + n);
    }
}
// file: q/KtRec.kt
package q
class KtRec : p.Rec() {
    override fun sum(n: Int, acc: Int): Int {
        if (n <= 0) return acc
        return sum(n - 1, acc + n)
    }
}";
    assert_changes(
        "p/Rec.java",
        source,
        "sum(int",
        &[
            ("name", "fold"),
            ("parameters", "#1 :total, #0 :count, int step = 1"),
        ],
        &[
            "public int fold(int total, int count, int step)",
            "return fold(total + count, count - 1, 1);",
            "override fun fold(total: Int, count: Int, step: Int): Int",
            "return fold(total + count, count - 1, 1)",
        ],
    );

    assert_changes(
        "p/Rec.java",
        source,
        "selfThis(int",
        &[
            ("name", "accum"),
            ("parameters", "#1 :total, #0 :count, int step = 1"),
        ],
        &[
            "public int accum(int total, int count, int step)",
            "return this.accum(total + count, count - 1, 1);",
        ],
    );
}

#[test]
fn mutual_recursion_within_class_and_across_classes_updates_cleanly() {
    let same_class = "\
class Parity {
    boolean isEven(int n) {
        if (n == 0) return true;
        return isOdd(n - 1);
    }
    boolean isOdd(int n) {
        if (n == 0) return false;
        return isEven(n - 1);
    }
}";
    assert_changes(
        "Parity.java",
        same_class,
        "isEven(int",
        &[
            ("name", "checkEven"),
            ("parameters", "#0 :value, boolean trace = false"),
        ],
        &[
            "boolean checkEven(int value, boolean trace)",
            "if (value == 0) return true;",
            "return isOdd(value - 1);",
            "return checkEven(n - 1, false);",
        ],
    );

    let cross_class = "\
package p;
public class Left {
    public int ping(Right r, int n) {
        if (n <= 0) return 0;
        return r.pong(this, n - 1);
    }
}
// file: p/Right.java
package p;
public class Right {
    public int pong(Left l, int n) {
        if (n <= 0) return 0;
        return l.ping(this, n - 1);
    }
}";
    assert_changes(
        "p/Left.java",
        cross_class,
        "ping(Right",
        &[
            ("name", "send"),
            ("parameters", "#1 :depth, #0 :peer, int tag = 7"),
        ],
        &[
            "public int send(int depth, Right peer, int tag)",
            "return peer.pong(this, depth - 1);",
            "return l.send(n - 1, this, 7);",
        ],
    );
}

#[test]
fn super_self_call_in_override_handles_rename_reorder_and_delegating_overload() {
    let source = "\
class Base {
    int compute(int a, int b) { return a + b; }
}
class Sub extends Base {
    @Override int compute(int a, int b) {
        return super.compute(a, b) + 1;
    }
}";
    assert_changes(
        "Base.java",
        source,
        "compute(int",
        &[
            ("name", "calc"),
            ("parameters", "#1 :y, #0 :x, int bias = 0"),
        ],
        &[
            "int calc(int y, int x, int bias) { return x + y; }",
            "int calc(int y, int x, int bias) {\n        return super.calc(y, x, 0) + 1;\n    }",
        ],
    );

    // With `keep_delegating_overload`, a `super` call that would resolve to the
    // kept delegating overload is refused (`OtherOverload`).
    let hijacked_super = "\
class Base {
    void f(Object a, String b) {}
}
class Sub extends Base {
    @Override void f(Object a, String b) {
        super.f(\"lit\", b);
    }
}";
    assert_refuses_kind(
        "Base.java",
        hijacked_super,
        "f(Object",
        &[
            ("parameters", "#1, #0"),
            ("keep_delegating_overload", "true"),
        ],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "f"),
        "Refusal::OtherOverload(\"f\")",
    );
}

#[test]
fn direct_recursive_call_hijacked_by_sibling_overload_is_refused() {
    let source = "\
class Rec {
    int f(Object x, int unused) {
        if (x == null) return 0;
        return f(\"next\", 1);
    }
    int f(String x) { return 1; }
}";
    assert_refuses_kind(
        "Rec.java",
        source,
        "f(Object",
        &[("parameters", "#0")],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "f"),
        "Refusal::OtherOverload(\"f\")",
    );
}

#[test]
fn kotlin_added_integer_default_and_named_call_beside_rival_overload_refuse() {
    // Kotlin integer constants have no fixed Int/Long type, so adding an int
    // default when a rival overload exists conservatively refuses.
    let int_default_rival = "\
package p;
public class Api {
    public void f(String a) {}
    public void f(String a, long b) {}
}
// file: q/K.kt
package q
fun use(api: p.Api) { api.f(\"x\") }";
    assert_refuses_kind(
        "p/Api.java",
        int_default_rival,
        "f(String a) ",
        &[("parameters", "#0, int b = 1")],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "f"),
        "Refusal::OtherOverload(\"f\")",
    );

    // Without a rival overload, adding an int default in Kotlin succeeds.
    let int_default_no_rival = "\
package p;
public class Api {
    public void f(String a) {}
}
// file: q/K.kt
package q
fun use(api: p.Api) { api.f(\"x\") }";
    assert_changes(
        "p/Api.java",
        int_default_no_rival,
        "f(String a)",
        &[("parameters", "#0, int b = 1")],
        &["api.f(\"x\", 1)"],
    );

    // Kotlin named-argument call beside a rival overload of the new name refuses.
    let named_rival = "\
package p;
public class Api {
    public void g(Object a, int b) {}
    public void f(String a, int b) {}
}
// file: q/K.kt
package q
class KtApi : p.Api() {
    override fun g(a: Any?, b: Int) {}
}
fun use(k: KtApi) { k.g(a = \"x\", b = 1) }";
    assert_refuses_kind(
        "p/Api.java",
        named_rival,
        "g(Object",
        &[("name", "f")],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "f"),
        "Refusal::OtherOverload(\"f\")",
    );
}

#[test]
fn kotlin_local_function_and_enum_constructor_overloads_are_checked() {
    // A local Kotlin function of the new name shadows a wildcard-imported static Java method.
    let local_fn = "\
package p;
public class Util {
    public static void oldName(Object a) {}
}
// file: q/K.kt
package q
import p.Util.*
fun outer() {
    fun target(s: String) {}
    oldName(\"hi\")
}";
    assert_refuses_kind(
        "p/Util.java",
        local_fn,
        "oldName(Object",
        &[("name", "target")],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "target"),
        "Refusal::OtherOverload(\"target\")",
    );

    // Enum constant constructor call beside another constructor overload:
    // refused when the other overload is more specific, allowed when distinct.
    let enum_hijack = "\
enum Kind {
    ONE(\"a\");
    Kind(Object a) {}
    Kind(String a, int b) {}
}";
    assert_refuses_kind(
        "Kind.java",
        enum_hijack,
        "Kind(Object",
        &[("parameters", "#0, int b = 0")],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "Kind"),
        "Refusal::OtherOverload(\"Kind\")",
    );

    let enum_ok = "\
enum Kind {
    ONE(1),
    TWO(\"x\", 2);
    Kind(int a) {}
    Kind(String a, int b) {}
}";
    assert_changes(
        "Kind.java",
        enum_ok,
        "Kind(int",
        &[("parameters", "#0, int b = 9")],
        &["ONE(1, 9),", "TWO(\"x\", 2);"],
    );
}

#[test]
fn constructor_this_and_super_calls_check_sibling_constructor_overloads() {
    let ok = "\
class Base {
    Base(int a) {}
    Base(String a, int b) {}
    Base() { this(1); }
}
class Sub extends Base {
    Sub() { super(2); }
}";
    assert_changes(
        "Base.java",
        ok,
        "Base(int",
        &[("parameters", "#0, int b = 3")],
        &["this(1, 3);", "super(2, 3);"],
    );

    let hijacked = "\
class Base {
    Base(Object a) {}
    Base(String a, int b) {}
    Base() { this(\"x\"); }
}";
    assert_refuses_kind(
        "Base.java",
        hijacked,
        "Base(Object",
        &[("parameters", "#0, int b = 3")],
        |r| matches!(r, Refusal::OtherOverload(name) if name == "Base"),
        "Refusal::OtherOverload(\"Base\")",
    );
}
