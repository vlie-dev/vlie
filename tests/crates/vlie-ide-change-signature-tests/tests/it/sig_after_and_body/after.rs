// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/after.rs` (post-change inference, overload
//! competition, reached bodies, and override-family signature propagation).

use vlie_ide_edit::code_action_api::Refusal;

use super::{assert_changes, assert_refusal_variant, assert_refuses};

#[test]
fn combined_reorder_rename_add_remove_updates_java_and_kotlin_callers() {
    let source = "\
public class Calc {
    public int combine(int first, String unused, long second) {
        return first + (int) second;
    }
    int useJava() {
        return combine(10, \"drop\", 20L);
    }
}
// file: UseKt.kt
fun useKt(c: Calc): Int = c.combine(3, \"gone\", 4L)";

    assert_changes(
        "Calc.java",
        source,
        "combine(int",
        &[
            ("name", "merge"),
            ("parameters", "#2 long rhs, #0 int lhs, boolean flag = true"),
        ],
        &[
            "public int merge(long rhs, int lhs, boolean flag)",
            "return lhs + (int) rhs;",
            "return merge(20L, 10, true);",
            "c.merge(4L, 3, true)",
        ],
    );
}

#[test]
fn override_family_synchronizes_parameter_names_and_generics_java_and_kotlin() {
    let source = "\
import java.util.List;
public class Base<T> {
    public T process(T item, int count) {
        return item;
    }
}
class StringSub extends Base<String> {
    @Override
    public String process(String item, int count) {
        return item;
    }
}
class Mid<U> extends Base<U> {
    @Override
    public U process(U item, int count) {
        return item;
    }
}
// file: KtSub.kt
class KtSub : Base<Int>() {
    override fun process(item: Int, count: Int): Int = item
}";

    assert_changes(
        "Base.java",
        source,
        "process(T",
        &[(
            "parameters",
            "#1 int limit, #0 T value, List<T> extras = null",
        )],
        &[
            "public T process(int limit, T value, List<T> extras)",
            "return value;",
            "public String process(int limit, String value, List<String> extras)",
            "public U process(int limit, U value, List<U> extras)",
            "override fun process(limit: Int, value: Int, extras:",
            "): Int = value",
        ],
    );
}

#[test]
fn override_family_keeps_distinct_overrider_param_names_when_unrenamed() {
    let source = "\
public class Base {
    public int compute(int a, int b) {
        return a + b;
    }
}
class Sub extends Base {
    @Override
    public int compute(int left, int right) {
        return left - right;
    }
}
// file: KtSub.kt
class KtSub : Base() {
    override fun compute(first: Int, second: Int): Int = first * second
}";

    // Reordering without renaming preserves each overrider's own parameter names.
    assert_changes(
        "Base.java",
        source,
        "compute(int",
        &[("parameters", "#1, #0")],
        &[
            "public int compute(int b, int a)",
            "public int compute(int right, int left)",
            "override fun compute(second: Int, first: Int): Int = first * second",
        ],
    );
}

#[test]
fn generic_return_type_propagation_across_java_and_kotlin_overrides() {
    let source = "\
import java.util.ArrayList;
import java.util.List;
public class Repo<T> {
    public List<T> load() {
        return new ArrayList<>();
    }
}
class StrRepo extends Repo<String> {
    @Override
    public List<String> load() {
        return new ArrayList<>();
    }
}
// file: KtRepo.kt
import java.util.ArrayList
class KtRepo : Repo<Int>() {
    override fun load(): MutableList<Int> = ArrayList()
}";

    assert_changes(
        "Repo.java",
        source,
        "load()",
        &[("return_type", "ArrayList<T>")],
        &[
            "public ArrayList<T> load()",
            "public ArrayList<String> load()",
            "override fun load(): ArrayList<Int",
        ],
    );
}

#[test]
fn generic_return_type_narrowing_refuses_incompatible_overrider_body() {
    let source = "\
import java.util.ArrayList;
import java.util.LinkedList;
import java.util.List;
public class Repo<T> {
    public List<T> load() {
        return new ArrayList<>();
    }
}
class BadRepo extends Repo<String> {
    @Override
    public List<String> load() {
        return new LinkedList<>();
    }
}";

    assert_refuses(
        "Repo.java",
        source,
        "load()",
        &[("return_type", "ArrayList<T>")],
        "a `return`",
    );
}

#[test]
fn parameter_name_only_and_access_only_changes_skip_overload_competition() {
    // When only parameter names or access change, `adds_overload` is false and
    // existing sibling overloads do not block the change.
    let source = "\
class Sib {
    protected void work(Object a, String b) {}
    void work(String a, Object b) {}
    void call(Object o) { work(o, \"x\"); }
}";

    assert_changes(
        "Sib.java",
        source,
        "work(Object",
        &[("parameters", "#0 Object first, #1 String second")],
        &["protected void work(Object first, String second)"],
    );

    assert_changes(
        "Sib.java",
        source,
        "work(Object",
        &[("access", "public")],
        &["public void work(Object a, String b)"],
    );
}

#[test]
fn vararg_parameter_reordered_and_toggled_rechecks_callers_and_bodies() {
    // Moving a non-last element parameter to last and making it vararg.
    let promote = "\
class Var {
    int sum(int first, String label) {
        return label.length();
    }
    int use() {
        return sum(1, \"a\");
    }
}";
    assert_changes(
        "Var.java",
        promote,
        "sum(int",
        &[("parameters", "#1, #0 int... first")],
        &[
            "int sum(String label, int... first)",
            "return sum(\"a\", 1);",
        ],
    );

    // Turning a vararg parameter into a regular array refuses multi-arg callers.
    let demote_refused = "\
class Var {
    int sum(int... nums) {
        return nums.length;
    }
    int use() {
        return sum(1, 2);
    }
}";
    assert_refuses(
        "Var.java",
        demote_refused,
        "sum(int",
        &[("parameters", "#0 int[] nums")],
        "other than one argument",
    );

    // Turning a vararg parameter into an array succeeds when every caller passes an array.
    let demote_ok = "\
class Var {
    int sum(int... nums) {
        return nums.length;
    }
    int use() {
        return sum(new int[]{1, 2});
    }
}";
    assert_changes(
        "Var.java",
        demote_ok,
        "sum(int",
        &[("parameters", "#0 int[] nums")],
        &["int sum(int[] nums)", "return sum(new int[]{1, 2});"],
    );
}

#[test]
fn keep_delegating_overload_preserves_caller_types_and_checks_new_overload() {
    // Caller stays on the kept overload, so changing parameter type on the new
    // overload doesn't break callers that still call the old signature.
    let ok = "\
class Del {
    long f(int a) { return a; }
    long use() { return f(1); }
}";
    assert_changes(
        "Del.java",
        ok,
        "f(int",
        &[
            ("parameters", "#0 long a, int extra = 0"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "long f(int a) {",
            "return f(a, 0);",
            "long f(long a, int extra)",
            "return f(1);",
        ],
    );

    // Even with `keep_delegating_overload`, the newly introduced overload must
    // not steal or make ambiguous calls to another existing overload.
    let clash = "\
class Del {
    void f(Object a, String b) {}
    void g(String a, int b) {}
    void use() { f(\"a\", \"b\"); }
}";
    assert_refusal_variant(
        "Del.java",
        clash,
        "g(String",
        &[
            ("name", "f"),
            ("parameters", "#0 String a, #1 Object b"),
            ("keep_delegating_overload", "true"),
        ],
        Refusal::OtherOverload("f".into()),
    );
}

#[test]
fn constructor_new_and_anonymous_subclass_and_kotlin_typealias_overload_competition() {
    // `new B(...)` call made ambiguous by changing a sibling constructor.
    let new_expr = "\
class B {
    B(Object a, String b) {}
    B(String a, int b) {}
    B make() { return new B(\"a\", \"b\"); }
}";
    assert_refusal_variant(
        "B.java",
        new_expr,
        "B(String",
        &[("parameters", "#0 String a, #1 Object b")],
        Refusal::OtherOverload("B".into()),
    );

    // Anonymous subclass `new B(...) {}` made ambiguous.
    let new_anon = "\
class B {
    B(Object a, String b) {}
    B(String a, int b) {}
    B make() { return new B(\"a\", \"b\") {}; }
}";
    assert_refusal_variant(
        "B.java",
        new_anon,
        "B(String",
        &[("parameters", "#0 String a, #1 Object b")],
        Refusal::OtherOverload("B".into()),
    );

    // Kotlin `typealias` constructing Java class `B` competes with changed constructor.
    let kt_alias = "\
public class B {
    public B(Object a, String b) {}
    public B(String a, int b) {}
}
// file: K.kt
typealias BoxAlias = B
fun make(): B = BoxAlias(\"a\", \"b\")";
    assert_refusal_variant(
        "B.java",
        kt_alias,
        "B(String",
        &[("parameters", "#0 String a, #1 Object b")],
        Refusal::OtherOverload("B".into()),
    );
}

#[test]
fn static_import_and_kotlin_aliased_import_reach_other_overload_checks() {
    // Java static import of another method `f` hidden by renaming `g` -> `f`.
    let java_static = "\
import static p.Other.f;
class Host {
    void g(String s) {}
    void run() { f(\"hi\"); }
}
// file: p/Other.java
package p;
public class Other {
    public static void f(String s) {}
}";
    assert_refusal_variant(
        "Host.java",
        java_static,
        "g(String",
        &[("name", "f")],
        Refusal::OtherOverload("f".into()),
    );

    // Kotlin aliased top-level import calling a changed Java static method whose
    // new return type changes an unannotated Kotlin declaration's inferred type.
    let kt_aliased = "\
package p;
public class Api {
    public static Object fetch() { return \"ok\"; }
}
// file: K.kt
import p.Api.fetch as loadItem
fun read() = loadItem()";
    assert_refuses(
        "p/Api.java",
        kt_aliased,
        "fetch()",
        &[("return_type", "String")],
        "without a written type would have another one at K.kt:2",
    );
}

#[test]
fn method_ref_rename_affecting_enclosing_overload_resolution_is_refused() {
    // Before renaming `g` -> `f`, `B::g` is an exact reference and `take(B::g)`
    // unambiguously selects `take(I1)`. After renaming, `B::f` is overloaded
    // (`f(int)` and `f(String)`), making `take(B::f)` ambiguous.
    let source = "\
class B {
    interface I1 { void m(String s); }
    interface I2 { void m(int i); }
    static void take(I1 a) {}
    static void take(I2 a) {}
    static void f(int i) {}
    static void g(String s) {}
    static void run() { take(B::g); }
}";
    assert_refusal_variant(
        "B.java",
        source,
        "g(String",
        &[("name", "f")],
        Refusal::OtherOverload("f".into()),
    );
}

#[test]
fn check_bodies_refuses_operator_meaning_changes_div_concat_and_java_equality() {
    // Integer division turning into floating-point division.
    let div_change = "\
class Ops {
    double half(int n) { return n / 2; }
}";
    assert_refuses(
        "Ops.java",
        div_change,
        "half(int",
        &[("parameters", "#0 double n")],
        "an operator would give another result at Ops.java:2",
    );

    // String concatenation printing a char instead of an int.
    let concat_char = "\
class Ops {
    String show(int n) { return \"v=\" + n; }
}";
    assert_refuses(
        "Ops.java",
        concat_char,
        "show(int",
        &[("parameters", "#0 char n")],
        "an operator would give another result at Ops.java:2",
    );

    // String concatenation printing a wider integer (`int` -> `long`) is allowed.
    let concat_long = "\
class Ops {
    String show(int n) { return \"v=\" + n; }
}";
    assert_changes(
        "Ops.java",
        concat_long,
        "show(int",
        &[("parameters", "#0 long n")],
        &["String show(long n)"],
    );

    // Java `==` switching from primitive value comparison to boxed identity comparison.
    let eq_box = "\
class Ops {
    boolean same(int a, Integer b) { return a == b; }
}";
    assert_refuses(
        "Ops.java",
        eq_box,
        "same(int",
        &[("parameters", "#0 Integer a, #1 Integer b")],
        "an operator would give another result at Ops.java:2",
    );

    // Java `!=` switching from boxed identity to primitive value comparison.
    let ne_unbox = "\
class Ops {
    boolean diff(Integer a, Integer b) { return a != b; }
}";
    assert_refuses(
        "Ops.java",
        ne_unbox,
        "diff(Integer",
        &[("parameters", "#0 int a, #1 Integer b")],
        "an operator would give another result at Ops.java:2",
    );
}

#[test]
fn check_bodies_allows_library_widening_and_override_related_targets() {
    // `Math.abs(int)` -> `Math.abs(long)` is a library integer widening.
    let lib_widen = "\
class W {
    long mag(int x) { return Math.abs(x); }
}";
    assert_changes(
        "W.java",
        lib_widen,
        "mag(int",
        &[("parameters", "#0 long x")],
        &["long mag(long x)"],
    );

    // Narrowing a parameter from `Base` to `Sub` when `Sub.ping` overrides
    // `Base.ping` keeps the same logical target (not a different overload).
    let override_target = "\
class Base { int ping() { return 1; } }
class Sub extends Base { @Override int ping() { return 2; } }
class Use {
    int run(Base b) { return b.ping(); }
}";
    assert_changes(
        "Use.java",
        override_target,
        "run(Base",
        &[("parameters", "#0 Sub b")],
        &["int run(Sub b)"],
    );
}

#[test]
fn check_bodies_reaches_inner_and_anonymous_classes_inside_method_and_caller() {
    // Anonymous class inside the changed method's own body switches overload.
    let in_body = "\
class B {
    static int pick(Object o) { return 1; }
    static int pick(String s) { return 2; }
    Object wrap(Object x) {
        return new Object() {
            int eval() { return pick(x); }
        };
    }
}";
    assert_refuses(
        "B.java",
        in_body,
        "wrap(Object",
        &[("parameters", "#0 String x")],
        "another method at B.java:6",
    );

    // Local class inside a caller's body switches overload when return type narrows.
    let in_caller = "\
class B {
    Object produce() { return \"x\"; }
    static int pick(Object o) { return 1; }
    static int pick(String s) { return 2; }
    void caller() {
        class Inner {
            int eval() { return pick(produce()); }
        }
        new Inner().eval();
    }
}";
    assert_refuses(
        "B.java",
        in_caller,
        "produce()",
        &[("return_type", "String")],
        "another method at B.java:7",
    );
}

#[test]
fn check_bodies_refuses_caller_var_and_kotlin_unannotated_val_on_narrowed_return() {
    // Java `var` local whose inferred type narrows breaks a later reassignment.
    let java_var = "\
class B {
    Object item() { return \"a\"; }
    void use() {
        var v = item();
        v = Integer.valueOf(1);
    }
}";
    assert_refuses(
        "B.java",
        java_var,
        "item()",
        &[("return_type", "String")],
        "would not compile at B.java:5",
    );

    // Kotlin unannotated top-level property changes inferred type.
    let kt_val = "\
public class B {
    public static Object item() { return \"a\"; }
}
// file: K.kt
val shared = B.item()";
    assert_refuses(
        "B.java",
        kt_val,
        "item()",
        &[("return_type", "String")],
        "without a written type would have another one at K.kt:1",
    );

    // With an explicit `: Any` annotation in Kotlin, narrowing to `String` succeeds.
    let kt_typed = "\
public class B {
    public static Object item() { return \"a\"; }
}
// file: K.kt
val shared: Any = B.item()";
    assert_changes(
        "B.java",
        kt_typed,
        "item()",
        &[("return_type", "String")],
        &["public static String item()"],
    );
}

#[test]
fn keeps_calls_refuses_rewritten_call_stolen_by_sibling_overload() {
    // Removing the second parameter makes `f(1)` resolve to the sibling `f(int)`
    // instead of `f(long)`.
    let source = "\
class B {
    void f(int a) {}
    void f(long a, String b) {}
    void use() { f(1, \"x\"); }
}";
    assert_refuses(
        "B.java",
        source,
        "f(long",
        &[("parameters", "#0")],
        "another overload",
    );
}

#[test]
fn type_at_checks_kotlin_contextual_integer_constants_at_boundaries() {
    let source = |old: &str, expr: &str| {
        format!(
            "public class B {{ public void put({old} v) {{}} }}\n\
             // file: K.kt\n\
             fun k(b: B) {{ b.put({expr}) }}"
        )
    };

    for (old, new_ty, expr, ok) in [
        ("int", "short", "32767", true),
        ("int", "short", "-32768", true),
        ("int", "short", "-32769", false),
        ("long", "byte", "127", true),
        ("long", "byte", "-129", false),
        ("int", "long", "0", true),
    ] {
        let src = source(old, expr);
        let param = format!("#0 {new_ty} v");
        if ok {
            assert_changes(
                "B.java",
                &src,
                "put(",
                &[("parameters", param.as_str())],
                &[&format!("public void put({new_ty} v)")],
            );
        } else {
            assert_refuses(
                "B.java",
                &src,
                "put(",
                &[("parameters", param.as_str())],
                "an argument at K.kt:1",
            );
        }
    }
}
