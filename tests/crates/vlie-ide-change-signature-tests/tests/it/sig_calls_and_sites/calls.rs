// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/call_sites.rs` and `signature/calls.rs`:
//! multi-file call sites, chained and nested calls, explicit generic type
//! arguments, static and aliased imports, subclass `super` calls with
//! delegating overloads, constructors and enum constants, cross-language
//! Java↔Kotlin calls, Kotlin trailing lambdas, varargs, and list formatting.

use super::assert_changes;

#[test]
fn multi_file_java_and_kotlin_call_sites_update_in_one_transaction() {
    let source = "\
package p;
public class Service {
    public int compute(int a, String b) { return a + b.length(); }
}
// file: p/SamePkg.java
package p;
class SamePkg {
    int run(Service s) { return s.compute(1, \"x\"); }
}
// file: q/OtherPkg.java
package q;
import p.Service;
class OtherPkg {
    int run(Service s) { return s.compute(2, \"y\"); }
}
// file: q/KtClient.kt
package q
import p.Service
fun runKt(s: Service): Int = s.compute(3, \"z\")";
    assert_changes(
        "p/Service.java",
        source,
        "compute(int",
        &[("name", "eval"), ("parameters", "#1, #0, int bias = 10")],
        &[
            "public int eval(String b, int a, int bias)",
            "return s.eval(\"x\", 1, 10);",
            "return s.eval(\"y\", 2, 10);",
            "s.eval(\"z\", 3, 10)",
        ],
    );
}

#[test]
fn nested_calls_to_same_method_rewrite_bottom_up_in_java_and_kotlin() {
    let java = "\
class MathOps {
    int combine(int a, int b) { return a + b; }
    int use() {
        return combine(combine(1, 2), combine(3, 4));
    }
    int deep() {
        return combine(combine(combine(1, 2), 3), 4);
    }
}";
    assert_changes(
        "MathOps.java",
        java,
        "combine(int",
        &[("name", "mix"), ("parameters", "#1, #0, int scale = 1")],
        &[
            "int a = mix(2, 1, 1);",
            "int b = mix(4, 3, 1);",
            "return mix(b, a, 1);",
            "return mix(4, mix(3, mix(2, 1, 1), 1), 1);",
        ],
    );

    let kotlin = "\
package p;
public class MathOps {
    public int combine(int a, int b) { return a + b; }
}
// file: q/K.kt
package q
fun use(m: p.MathOps): Int = m.combine(m.combine(1, 2), 3)";
    assert_changes(
        "p/MathOps.java",
        kotlin,
        "combine(int",
        &[("name", "mix"), ("parameters", "#1, #0, int scale = 1")],
        &["m.mix(3, m.mix(2, 1, 1), 1)"],
    );
}

#[test]
fn chained_fluent_calls_rewrite_every_link_in_java_and_kotlin() {
    let source = "\
package p;
public class Builder {
    public Builder add(String key, int val) { return this; }
    Builder demo() {
        return add(\"a\", 1).add(\"b\", 2).add(\"c\", 3);
    }
}
// file: q/K.kt
package q
fun demo(b: p.Builder): p.Builder = b.add(\"x\", 1).add(\"y\", 2)";
    assert_changes(
        "p/Builder.java",
        source,
        "add(String",
        &[
            ("name", "put"),
            ("parameters", "#1, #0, boolean keep = true"),
        ],
        &[
            "return put(1, \"a\", true).put(2, \"b\", true).put(3, \"c\", true);",
            "b.put(1, \"x\", true).put(2, \"y\", true)",
        ],
    );
}

#[test]
fn explicit_generic_type_arguments_are_preserved_in_java_and_kotlin() {
    let source = "\
package p;
public class Box {
    public <T> T pick(int a, T item) { return item; }
    String self() { return this.<String>pick(1, \"a\"); }
}
// file: q/Sub.java
package q;
class Sub extends p.Box {
    String fromSuper() { return super.<String>pick(2, \"b\"); }
    String fromRef(p.Box b) { return b.<String>pick(3, \"c\"); }
}
// file: q/K.kt
package q
fun fromKt(b: p.Box, nb: p.Box?): String? {
    val first = b.pick<String>(4, \"d\")
    return nb?.pick<String>(5, first)
}";
    assert_changes(
        "p/Box.java",
        source,
        "pick(int",
        &[("name", "choose"), ("parameters", "#1, #0, int tag = 0")],
        &[
            "this.<String>choose(\"a\", 1, 0);",
            "super.<String>choose(\"b\", 2, 0);",
            "b.<String>choose(\"c\", 3, 0);",
            "b.choose<String>(\"d\", 4, 0)",
            "nb?.choose<String>(first, 5, 0)",
        ],
    );
}

#[test]
fn static_imports_and_kotlin_aliased_imports_update_cleanly() {
    let source = "\
package p;
public class Util {
    public static int pair(int a, int b) { return a + b; }
}
// file: q/SingleImport.java
package q;
import static p.Util.pair;
class SingleImport { int r() { return pair(1, 2); } }
// file: q/WildcardImport.java
package q;
import static p.Util.*;
class WildcardImport { int r() { return pair(3, 4); } }
// file: q/KtDirect.kt
package q
import p.Util.pair
fun direct(): Int = pair(5, 6)
// file: q/KtAlias.kt
package q
import p.Util.pair as combine
fun aliased(): Int = combine(7, 8)";
    assert_changes(
        "p/Util.java",
        source,
        "pair(int",
        &[("name", "join"), ("parameters", "#1, #0, int extra = 9")],
        &[
            "import static p.Util.join;",
            "return join(2, 1, 9);",
            "return join(4, 3, 9);",
            "import p.Util.join",
            "fun direct(): Int = join(6, 5, 9)",
            "import p.Util.join as combine",
            "fun aliased(): Int = combine(8, 7, 9)",
        ],
    );
}

#[test]
fn delegating_overload_updates_only_super_calls_in_java_and_kotlin() {
    let source = "\
package p;
public class Base {
    public int work(int a, int b) { return a + b; }
}
// file: q/JavaSub.java
package q;
class JavaSub extends p.Base {
    @Override public int work(int a, int b) { return super.work(a, b); }
    int calls(p.Base base) { return work(1, 2) + base.work(3, 4) + super.work(5, 6); }
}
// file: q/KtSub.kt
package q
class KtSub : p.Base() {
    override fun work(a: Int, b: Int): Int = super.work(a, b)
    fun calls(k: KtSub): Int = k.work(7, 8) + super.work(9, 10)
}";
    assert_changes(
        "p/Base.java",
        source,
        "work(int",
        &[
            ("parameters", "#0, #1, int extra = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "public int work(int a, int b) { return work(a, b, 0); }",
            "return super.work(a, b, 0);",
            "return work(1, 2) + base.work(3, 4) + super.work(5, 6, 0);",
            "override fun work(a: Int, b: Int, extra: Int): Int = super.work(a, b, 0)",
            "fun calls(k: KtSub): Int = k.work(7, 8) + super.work(9, 10, 0)",
        ],
    );
}

#[test]
fn enum_constants_with_and_without_parentheses_rewrite_arguments() {
    // 0-arg enum constants gain parentheses when a parameter is added.
    let zero_arg = "\
enum Color {
    RED,
    GREEN,
    BLUE;
    Color() {}
}";
    assert_changes(
        "Color.java",
        zero_arg,
        "Color()",
        &[("parameters", "int code = 1")],
        &["RED(1),", "GREEN(1),", "BLUE(1);", "Color(int code) {}"],
    );

    // Parameterized enum constants reorder, rename, and remove arguments.
    let with_args = "\
enum Level {
    LOW(1, \"low\"),
    HIGH(2, \"high\");
    Level(int rank, String label) {}
}";
    assert_changes(
        "Level.java",
        with_args,
        "Level(int",
        &[("parameters", "#1, #0, boolean active = true")],
        &[
            "LOW(\"low\", 1, true),",
            "HIGH(\"high\", 2, true);",
            "Level(String label, int rank, boolean active) {}",
        ],
    );
}

#[test]
fn constructor_calls_across_java_and_kotlin_all_rewrite_together() {
    let source = "\
package p;
public class Widget {
    public Widget(int w, int h) {}
    public Widget() { this(10, 20); }
}
// file: p/JavaUse.java
package p;
class JavaSub extends Widget {
    JavaSub() { super(1, 2); }
    Widget make() { return new Widget(3, 4); }
    Widget anon() { return new Widget(5, 6) {}; }
}
// file: q/KtUse.kt
package q
import p.Widget
class KtSub : Widget(7, 8)
class KtDeleg : Widget { constructor() : super(9, 10) }
fun makeKt(): Widget = Widget(11, 12)
fun anonKt(): Widget = object : Widget(13, 14) {}";
    assert_changes(
        "p/Widget.java",
        source,
        "Widget(int",
        &[("parameters", "#1, #0, String tag = \"ok\"")],
        &[
            "this(20, 10, \"ok\");",
            "super(2, 1, \"ok\");",
            "new Widget(4, 3, \"ok\");",
            "new Widget(6, 5, \"ok\") {};",
            "class KtSub : Widget(8, 7, \"ok\")",
            "super(10, 9, \"ok\")",
            "Widget(12, 11, \"ok\")",
            "object : Widget(14, 13, \"ok\") {}",
        ],
    );
}

#[test]
fn cross_language_override_family_updates_java_and_kotlin_callers_together() {
    let source = "\
package p;
public class Base {
    public String format(int a, String b) { return b + a; }
}
// file: q/KtOverride.kt
package q
class KtOverride : p.Base() {
    override fun format(a: Int, b: String): String = b + a
}
// file: q/JavaCaller.java
package q;
class JavaCaller {
    String run(p.Base base, KtOverride kt) {
        return base.format(1, \"a\") + kt.format(2, \"b\");
    }
}
// file: q/KtCaller.kt
package q
fun runKt(base: p.Base, kt: KtOverride): String = base.format(3, \"c\") + kt.format(4, \"d\")";
    assert_changes(
        "p/Base.java",
        source,
        "format(int",
        &[("name", "render"), ("parameters", "#1, #0, int pad = 0")],
        &[
            "public String render(String b, int a, int pad)",
            "override fun render(b: String, a: Int, pad: Int): String",
            "base.render(\"a\", 1, 0) + kt.render(\"b\", 2, 0);",
            "base.render(\"c\", 3, 0) + kt.render(\"d\", 4, 0)",
        ],
    );
}

#[test]
fn kotlin_trailing_lambda_stays_trailing_or_moves_into_parentheses() {
    let with_prefix = "\
package p;
public class Runner {
    public void run(int times, Runnable action) {}
}
// file: q/K.kt
package q
fun use(r: p.Runner) {
    r.run(3) { }
}";
    // Adding a parameter before the trailing lambda keeps the lambda trailing.
    assert_changes(
        "p/Runner.java",
        with_prefix,
        "run(int",
        &[("parameters", "#0, boolean async = false, #1")],
        &["r.run(3, false) { }"],
    );

    // Removing the preceding parameter leaves the lambda trailing with empty parens.
    assert_changes(
        "p/Runner.java",
        with_prefix,
        "run(int",
        &[("parameters", "#1")],
        &["r.run() { }"],
    );

    // Reordering the lambda before `times` pulls it inside the parentheses.
    assert_changes(
        "p/Runner.java",
        with_prefix,
        "run(int",
        &[("parameters", "#1, #0")],
        &["r.run({ }, 3)"],
    );

    // Adding a parameter after the lambda pulls the lambda inside the parentheses.
    assert_changes(
        "p/Runner.java",
        with_prefix,
        "run(int",
        &[("parameters", "#0, #1, int delay = 5")],
        &["r.run(3, { }, 5)"],
    );
}

#[test]
fn kotlin_lambda_only_call_inserts_or_replaces_parentheses() {
    let lambda_only = "\
package p;
public class Runner {
    public void exec(Runnable action) {}
}
// file: q/K.kt
package q
fun use(r: p.Runner) {
    r.exec { }
}";
    // Adding a parameter before the lambda inserts `(1)` before `{ }`.
    assert_changes(
        "p/Runner.java",
        lambda_only,
        "exec(Runnable",
        &[("parameters", "int times = 1, #0")],
        &["r.exec(1) { }"],
    );

    // Adding a parameter after the lambda replaces `{ }` with `({ }, 1)`.
    assert_changes(
        "p/Runner.java",
        lambda_only,
        "exec(Runnable",
        &[("parameters", "#0, int times = 1")],
        &["r.exec({ }, 1)"],
    );
}

#[test]
fn vararg_parameter_addition_removal_and_reordering_preceding_params() {
    // Adding a new vararg parameter with empty default leaves calls with no extra arg.
    let add_empty_vararg = "\
package p;
public class Printer {
    public void show(int a) {}
    void go() { show(1); }
}
// file: q/K.kt
package q
fun go(p: p.Printer) { p.show(2) }";
    assert_changes(
        "p/Printer.java",
        add_empty_vararg,
        "show(int",
        &[("parameters", "#0, String... tags = ")],
        &[
            "public void show(int a, String... tags)",
            "show(1);",
            "p.show(2)",
        ],
    );

    // Removing a vararg parameter drops all 0, 1, or many pure arguments.
    let remove_vararg = "\
package p;
public class Printer {
    public void show(int a, String... tags) {}
    void go() {
        show(1);
        show(2, \"x\");
        show(3, \"x\", \"y\");
    }
}
// file: q/K.kt
package q
fun go(p: p.Printer) {
    p.show(4)
    p.show(5, \"a\", \"b\")
}";
    assert_changes(
        "p/Printer.java",
        remove_vararg,
        "show(int",
        &[("parameters", "#0")],
        &["show(1);", "show(2);", "show(3);", "p.show(4)", "p.show(5)"],
    );

    // Reordering two non-vararg parameters before a vararg parameter preserves all varargs.
    let reorder_before_vararg = "\
class Printer {
    void show(int a, String b, int... rest) {}
    void go() {
        show(1, \"x\");
        show(2, \"y\", 10, 20);
    }
}";
    assert_changes(
        "Printer.java",
        reorder_before_vararg,
        "show(int",
        &[("parameters", "#1, #0, #2")],
        &["show(\"x\", 1);", "show(\"y\", 2, 10, 20);"],
    );
}

#[test]
fn multiline_call_sites_preserve_comments_and_formatting_on_reorder_and_add() {
    let source = "\
class Config {
    void set(int host, int port, int timeout) {}
    void init() {
        set(
            1, // host id
            80, // http port
            30 // seconds
        );
    }
}";
    assert_changes(
        "Config.java",
        source,
        "set(int",
        &[("parameters", "#1, #0, int retries = 3")],
        &[
            "set(\n            80, // http port\n            1, // host id\n            3\n        );",
        ],
    );
}

#[test]
fn side_effect_hoisting_combined_with_nested_call_rewriting() {
    let source = "\
class Pipe {
    int a() { return 1; }
    int b() { return 2; }
    int step(int x, int y) { return x + y; }
    int run() {
        return step(a(), b());
    }
}";
    assert_changes(
        "Pipe.java",
        source,
        "step(int",
        &[("parameters", "#1, #0, int bias = 5")],
        &["int x = a();", "int y = b();", "return step(y, x, 5);"],
    );

    // Side-effecting inner call inside an outer call with conflicting arguments
    // hoists bottom-up while preserving evaluation order.
    let nested_conflict = "\
class Pipe {
    int a() { return 1; }
    int b() { return 2; }
    int step(int x, int y) { return x + y; }
    int run() {
        return step(step(a(), b()), b());
    }
}";
    assert_changes(
        "Pipe.java",
        nested_conflict,
        "step(int",
        &[("parameters", "#1, #0")],
        &[
            "int x = a();",
            "int y = b();",
            "int x0 = step(y, x);",
            "int y0 = b();",
            "return step(y0, x0);",
        ],
    );
}
