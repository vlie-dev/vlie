// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering Kotlin overriding declaration updates
//! (`signature/kotlin_decl.rs`): visibility widening, renames with keyword
//! escaping, return type addition/removal/change, parameter modifiers and
//! vararg toggles, KDoc updates, expression vs block bodies, and trailing
//! commas.

use super::{assert_changes, assert_changes_with_absent};

#[test]
fn kotlin_override_visibility_widens_protected_to_public_and_keeps_implicit_public() {
    // Kotlin `protected override fun` widens to `public override fun` when Java base becomes `public`.
    let protected_kt = "\
package p;
public class Base {
    protected void f() {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    protected override fun f() {}
}";
    assert_changes_with_absent(
        "p/Base.java",
        protected_kt,
        "f()",
        &[("access", "public")],
        &["public void f() {}", "public override fun f() {}"],
        &["protected override fun f()"],
    );

    // Kotlin override with omitted default `public` is not rewritten to add `public`.
    let implicit_public_kt = "\
package p;
public class Base {
    protected void f() {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f() {}
}";
    assert_changes_with_absent(
        "p/Base.java",
        implicit_public_kt,
        "f()",
        &[("access", "public")],
        &["public void f() {}", "    override fun f() {}"],
        &["public override fun"],
    );

    // Kotlin override that is already explicitly `public` stays `public`.
    let explicit_public_kt = "\
package p;
public class Base {
    protected void f() {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    public override fun f() {}
}";
    assert_changes(
        "p/Base.java",
        explicit_public_kt,
        "f()",
        &[("access", "public")],
        &["public void f() {}", "public override fun f() {}"],
    );
}

#[test]
fn kotlin_override_visibility_not_narrowed_when_java_narrows_to_protected() {
    let source = "\
package p;
public class Base {
    public void f() {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f() {}
}";
    assert_changes_with_absent(
        "p/Base.java",
        source,
        "f()",
        &[("access", "protected")],
        &["protected void f() {}", "    override fun f() {}"],
        &["protected override fun"],
    );
}

#[test]
fn kotlin_override_rename_plain_and_kotlin_keyword_escaping() {
    // Plain rename across block-bodied and expression-bodied Kotlin overrides.
    let plain = "\
package p;
public class Base {
    public int f(int a) { return a; }
}
// file: p/BlockSub.kt
package p
class BlockSub : Base() {
    override fun f(a: Int): Int {
        return a + 1
    }
}
// file: p/ExprSub.kt
package p
class ExprSub : Base() {
    override fun f(a: Int): Int = a * 2
}";
    assert_changes(
        "p/Base.java",
        plain,
        "f(int",
        &[("name", "compute")],
        &[
            "public int compute(int a)",
            "override fun compute(a: Int): Int {",
            "override fun compute(a: Int): Int = a * 2",
        ],
    );

    // Renaming a Java method to Kotlin hard keywords escapes the Kotlin override name.
    for kw in ["in", "val", "object", "when", "fun"] {
        let source = "\
package p;
public class Base {
    public void f() {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f() {}
}";
        assert_changes(
            "p/Base.java",
            source,
            "f()",
            &[("name", kw)],
            &[
                &format!("public void {kw}()"),
                &format!("override fun `{kw}`()"),
            ],
        );
    }
}

#[test]
fn kotlin_override_return_type_change_add_and_remove_unit() {
    // Non-void -> non-void on block-bodied Kotlin override.
    let block_change = "\
package p;
public class Base {
    public int f() { throw new RuntimeException(); }
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(): Int { throw RuntimeException() }
}";
    assert_changes_with_absent(
        "p/Base.java",
        block_change,
        "f()",
        &[("return_type", "long")],
        &[
            "public long f()",
            "override fun f(): Long { throw RuntimeException() }",
        ],
        &[": Int"],
    );

    // Non-void -> narrower non-void on expression-bodied Kotlin override.
    let expr_change = "\
package p;
public class Base {
    public Object f() { return \"base\"; }
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(): Any = \"sub\"
}";
    assert_changes_with_absent(
        "p/Base.java",
        expr_change,
        "f()",
        &[("return_type", "String")],
        &["public String f()", "override fun f(): String? = \"sub\""],
        &[": Any"],
    );

    // Non-void -> void strips explicit `: Int` from Kotlin override.
    assert_changes_with_absent(
        "p/Base.java",
        block_change,
        "f()",
        &[("return_type", "void")],
        &[
            "public void f()",
            "override fun f() { throw RuntimeException() }",
        ],
        &[": Int"],
    );

    // void -> non-void inserts `: Int` when Kotlin override omitted `Unit`.
    let omitted_unit = "\
package p;
public class Base {
    public void f() { throw new RuntimeException(); }
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f() { throw RuntimeException() }
}";
    assert_changes(
        "p/Base.java",
        omitted_unit,
        "f()",
        &[("return_type", "int")],
        &[
            "public int f()",
            "override fun f(): Int { throw RuntimeException() }",
        ],
    );

    // void -> non-void replaces explicit `: Unit` with `: Int`.
    let explicit_unit = "\
package p;
public class Base {
    public void f() { throw new RuntimeException(); }
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(): Unit { throw RuntimeException() }
}";
    assert_changes_with_absent(
        "p/Base.java",
        explicit_unit,
        "f()",
        &[("return_type", "int")],
        &[
            "public int f()",
            "override fun f(): Int { throw RuntimeException() }",
        ],
        &[": Unit"],
    );
}

#[test]
fn kotlin_override_parameter_reorder_rename_remove_and_add() {
    // Reorder, rename (including Kotlin keyword), remove, and add.
    let source = "\
package p;
public class Base {
    public void f(int a, String b, boolean c) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(a: Int, b: String, c: Boolean) {}
}";
    assert_changes_with_absent(
        "p/Base.java",
        source,
        "f(int",
        &[("parameters", "#1 :val, #0 :count, double rate = 1.0")],
        &[
            "public void f(String val, int count, double rate)",
            "override fun f(`val`: String, count: Int, rate: Double)",
        ],
        &["c: Boolean"],
    );

    // Removing all parameters produces an empty parameter list.
    assert_changes(
        "p/Base.java",
        source,
        "f(int",
        &[("parameters", "")],
        &["public void f()", "override fun f()"],
    );

    // Adding parameters to an empty parameter list (including keyword parameter name).
    let empty_params = "\
package p;
public class Base {
    public void f() {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f() {}
}";
    assert_changes(
        "p/Base.java",
        empty_params,
        "f()",
        &[("parameters", "int in = 0, String label = \"ok\"")],
        &[
            "public void f(int in, String label)",
            "override fun f(`in`: Int, label: String?)",
        ],
    );
}

#[test]
fn kotlin_override_parameter_type_changes_and_generic_adaptation() {
    // Primitive and collection type changes in Kotlin override.
    let typed = "\
package p;
import java.util.List;
public class Base {
    public void f(int count, List<String> items) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(count: Int, items: List<String>) {}
}";
    assert_changes(
        "p/Base.java",
        typed,
        "f(int",
        &[(
            "parameters",
            "#0 long count, #1 java.util.Collection<String> items",
        )],
        &[
            "public void f(long count, Collection<String> items)",
            "override fun f(count: Long, items: MutableCollection<String?>?)",
        ],
    );

    // Nullable parameter type in Kotlin override is replaced cleanly.
    let nullable_param = "\
package p;
public class Base {
    public void f(Object x) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(x: Any?) {}
}";
    assert_changes(
        "p/Base.java",
        nullable_param,
        "f(Object",
        &[("parameters", "#0 String x")],
        &["public void f(String x)", "override fun f(x: String?)"],
    );

    // Generic type variable on Java base adapts to concrete type argument in Kotlin subclass.
    let generic_adapt = "\
package p;
public class Base<T> {
    public void f(Object x) {}
}
// file: p/Sub.kt
package p
class Sub : Base<String>() {
    override fun f(x: Any?) {}
}";
    assert_changes(
        "p/Base.java",
        generic_adapt,
        "f(Object",
        &[("parameters", "#0 T x")],
        &["public void f(T x)", "override fun f(x: String?)"],
    );

    // Cross-package parameter type adds a Kotlin import.
    let cross_pkg = "\
package p;
public class Base {
    public void f() {}
}
// file: other/Token.java
package other;
public class Token {}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f() {}
}";
    assert_changes(
        "p/Base.java",
        cross_pkg,
        "f()",
        &[("parameters", "other.Token token = null")],
        &[
            "import other.Token;",
            "public void f(Token token)",
            "import other.Token\n",
            "override fun f(token: Token?)",
        ],
    );
}

#[test]
fn kotlin_override_parameter_vararg_toggles_and_added_vararg() {
    // Non-vararg -> vararg inserts `vararg ` before parameter name, preserving annotation.
    let to_vararg = "\
package p;
public class Base {
    public void f(String item) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(@Suppress(\"UNUSED_PARAMETER\") item: String) {}
}";
    assert_changes(
        "p/Base.java",
        to_vararg,
        "f(String",
        &[("parameters", "#0 String... items")],
        &[
            "public void f(String... items)",
            "override fun f(@Suppress(\"UNUSED_PARAMETER\") vararg items: String)",
        ],
    );

    // Vararg -> non-vararg removes `vararg ` cleanly when array type matches.
    let from_vararg = "\
package p;
public class Base {
    public void f(String[] items) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(items: Array<String>) {}
}";
    assert_changes_with_absent(
        "p/Base.java",
        from_vararg,
        "f(String",
        &[("parameters", "#0 String items")],
        &[
            "public void f(String items)",
            "override fun f(items: String?)",
        ],
        &["Array"],
    );

    // Adding a new vararg parameter emits `vararg name: Type`.
    let add_vararg = "\
package p;
public class Base {
    public void f(int a) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(a: Int) {}
}";
    assert_changes(
        "p/Base.java",
        add_vararg,
        "f(int",
        &[("parameters", "#0, String... tags = \"a\"")],
        &[
            "public void f(int a, String... tags)",
            "override fun f(a: Int, vararg tags: String?)",
        ],
    );
}

#[test]
fn kotlin_override_preserves_function_modifiers_annotations_and_type_params() {
    // `open`, `final`, annotations, and type parameters are preserved.
    let modifiers = "\
package p;
public class Base {
    public int plus(int other) { return other; }
}
// file: p/OpenSub.kt
package p
open class OpenSub : Base() {
    @Suppress(\"UNUSED_PARAMETER\")
    open override fun plus(other: Int): Int = other
}
// file: p/FinalSub.kt
package p
class FinalSub : Base() {
    final override fun plus(other: Int): Int = other
}";
    assert_changes(
        "p/Base.java",
        modifiers,
        "plus(int",
        &[("parameters", "#0 :rhs")],
        &[
            "@Suppress(\"UNUSED_PARAMETER\")\n    open override fun plus(rhs: Int): Int = rhs",
            "final override fun plus(rhs: Int): Int = rhs",
        ],
    );

    // Generic override `<T>` preserves its type parameter list across rename and param changes.
    let generic_fun = "\
package p;
public class Base {
    public <T> void f(T item, int n) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun <T> f(item: T, n: Int) {}
}";
    assert_changes(
        "p/Base.java",
        generic_fun,
        "f(T",
        &[("name", "handle"), ("parameters", "#1, #0")],
        &[
            "public <T> void handle(int n, T item)",
            "override fun <T> handle(n: Int, item: T)",
        ],
    );
}

#[test]
fn kotlin_override_multiline_trailing_comma_and_comments() {
    let multiline = "\
package p;
public class Base {
    public void f(int a, String b) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override fun f(
        a: Int, // first
        b: String, // second
    ) {}
}";
    // Reorder keeps trailing comma, indentation, and each parameter's inline comment.
    assert_changes(
        "p/Base.java",
        multiline,
        "f(int",
        &[("parameters", "#1, #0")],
        &["override fun f(\n        b: String, // second\n        a: Int, // first\n    ) {}"],
    );

    // Adding a third parameter keeps trailing comma and multiline indentation.
    assert_changes(
        "p/Base.java",
        multiline,
        "f(int",
        &[("parameters", "#0, #1, boolean flag = false")],
        &[
            "override fun f(\n        a: Int, // first\n        b: String, // second\n        flag: Boolean,\n    ) {}",
        ],
    );
}

#[test]
fn kotlin_override_kdoc_param_updates() {
    let source = "\
package p;
public class Base {
    public int f(int first, int unused, int last) { return first + last; }
}
// file: p/Sub.kt
package p
class Sub : Base() {
    /**
     * Combines values.
     *
     * @param first the first value
     * @param unused ignored value
     * @param[last] the final value
     * @return the sum
     */
    override fun f(first: Int, unused: Int, last: Int): Int = first + last
}";
    assert_changes_with_absent(
        "p/Base.java",
        source,
        "f(int",
        &[("parameters", "#0 :left, #2 :right")],
        &[
            "@param left the first value",
            "@param[right] the final value",
            "@return the sum",
            "override fun f(left: Int, right: Int): Int = left + right",
        ],
        &["@param first", "@param unused", "@param[last]"],
    );
}

#[test]
fn kotlin_interface_implementation_and_mixed_java_kotlin_family() {
    // Java interface implemented by both a Java class and a Kotlin class.
    let mixed = "\
package p;
public interface Worker {
    int run(int a, String b);
    void reset();
}
// file: p/JavaWorker.java
package p;
public class JavaWorker implements Worker {
    @Override
    public int run(int a, String b) { return a; }
    @Override
    public void reset() {}
}
// file: p/KotlinWorker.kt
package p
class KotlinWorker : Worker {
    override fun run(a: Int, b: String): Int = a
    override fun reset() {}
}
// file: p/Caller.kt
package p
fun invoke(w: Worker): Int = w.run(1, \"go\")";
    assert_changes(
        "p/Worker.java",
        mixed,
        "run(int",
        &[
            ("name", "execute"),
            ("parameters", "#1 :label, #0 :count, boolean dryRun = false"),
        ],
        &[
            "int execute(String label, int count, boolean dryRun);",
            "public int execute(String label, int count, boolean dryRun) { return count; }",
            "override fun execute(label: String, count: Int, dryRun: Boolean): Int = count",
            "w.execute(\"go\", 1, false)",
        ],
    );
}
