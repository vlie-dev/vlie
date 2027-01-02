// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parameter type changes, return type changes, varargs/array transitions,
//! boxing/unboxing, body checks, and Java/Kotlin interop type checks.

use super::{assert_changes, assert_refuses};

fn check_java_param_cases(cases: &[(&str, &str, &str, bool)]) {
    for &(old_ty, new_ty, arg, fits) in cases {
        let source = format!(
            "class B {{
    void f({old_ty} a) {{}}
    void use() {{ f({arg}); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            assert_changes(
                "B.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({new_ty} a)")],
            );
        } else {
            assert_refuses(
                "B.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at B.java:3",
            );
        }
    }
}

fn check_java_param_var_cases(cases: &[(&str, &str, bool)]) {
    for &(old_ty, new_ty, fits) in cases {
        let source = format!(
            "class B {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            assert_changes(
                "B.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({new_ty} a)")],
            );
        } else {
            assert_refuses(
                "B.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at B.java:3",
            );
        }
    }
}

#[test]
fn java_primitive_widening_and_narrowing_parameters() {
    check_java_param_cases(&[
        ("byte", "short", "(byte) 1", true),
        ("byte", "int", "(byte) 1", true),
        ("byte", "long", "(byte) 1", true),
        ("short", "int", "(short) 2", true),
        ("short", "long", "(short) 2", true),
        ("char", "int", "'a'", true),
        ("char", "long", "'a'", true),
        ("char", "double", "'a'", true),
        ("int", "long", "42", true),
        ("int", "float", "42", true),
        ("int", "double", "42", true),
        ("long", "float", "42L", true),
        ("long", "double", "42L", true),
        ("float", "double", "1.5f", true),
        ("long", "int", "1L", false),
        ("double", "float", "1.0", false),
        ("double", "long", "1.0", false),
        ("float", "int", "1.0f", false),
        ("int", "short", "1", false),
        ("short", "byte", "(short) 1", false),
        ("int", "char", "65", false),
        ("byte", "char", "(byte) 1", false),
        ("short", "char", "(short) 1", false),
        ("int", "boolean", "1", false),
        ("boolean", "int", "true", false),
    ]);
}

#[test]
fn java_reference_widening_and_narrowing_parameters() {
    let hierarchy = "class Animal {}
class Dog extends Animal {}
class B {
    void f(Dog a) {}
    void use(Dog d) { f(d); }
}";
    assert_changes(
        "B.java",
        hierarchy,
        "f(Dog",
        &[("parameters", "#0 Animal a")],
        &["void f(Animal a)"],
    );
    assert_changes(
        "B.java",
        hierarchy,
        "f(Dog",
        &[("parameters", "#0 Object a")],
        &["void f(Object a)"],
    );

    check_java_param_var_cases(&[
        ("Integer", "Number", true),
        ("Integer", "Object", true),
        ("String", "CharSequence", true),
        ("String", "Object", true),
        ("Number", "Integer", false),
        ("CharSequence", "String", false),
        ("Object", "String", false),
        ("Object", "Number", false),
    ]);
}

#[test]
fn java_boxing_and_unboxing_parameter_conversions() {
    check_java_param_cases(&[
        ("int", "Integer", "5", true),
        ("int", "Number", "5", true),
        ("int", "Object", "5", true),
        ("Integer", "int", "Integer.valueOf(5)", true),
        ("Integer", "long", "Integer.valueOf(5)", true),
        ("Integer", "double", "Integer.valueOf(5)", true),
        ("boolean", "Boolean", "true", true),
        ("Boolean", "boolean", "Boolean.TRUE", true),
        ("char", "Character", "'x'", true),
        ("Character", "int", "Character.valueOf('x')", true),
        ("int", "Long", "5", false),
        ("int", "Double", "5", false),
        ("long", "Integer", "5L", false),
        ("Integer", "Long", "Integer.valueOf(5)", false),
        ("Integer", "int", "null", false),
    ]);
}

#[test]
fn java_array_covariance_and_primitive_invariance() {
    check_java_param_var_cases(&[
        ("String[]", "Object[]", true),
        ("String[]", "CharSequence[]", true),
        ("String[]", "Object", true),
        ("Integer[]", "Number[]", true),
        ("int[]", "Object", true),
        ("String[][]", "Object[][]", true),
        ("String[][]", "Object[]", true),
        ("Object[]", "String[]", false),
        ("Number[]", "Integer[]", false),
        ("CharSequence[]", "String[]", false),
        ("int[]", "long[]", false),
        ("int[]", "Object[]", false),
        ("int[]", "Integer[]", false),
        ("byte[]", "int[]", false),
    ]);
}

#[test]
fn java_varargs_to_and_from_array_and_element_types() {
    assert_changes(
        "B.java",
        "class B {
    void f(String... a) {}
    void use(String[] arr) { f(arr); }
}",
        "f(String",
        &[("parameters", "#0 String[] a")],
        &["void f(String[] a)"],
    );

    assert_changes(
        "B.java",
        "class B {
    void f(String[] a) {}
    void use(String[] arr) { f(arr); f(null); }
}",
        "f(String",
        &[("parameters", "#0 String... a")],
        &["void f(String... a)"],
    );

    assert_changes(
        "B.java",
        "class B {
    void f(String a) {}
    void use() { f(\"x\"); }
}",
        "f(String",
        &[("parameters", "#0 String... a")],
        &["void f(String... a)"],
    );

    assert_changes(
        "B.java",
        "class B {
    void f(String... a) {}
    void use(String[] arr) { f(\"a\", \"b\"); f(arr); f(); }
}",
        "f(String",
        &[("parameters", "#0 CharSequence... a")],
        &["void f(CharSequence... a)"],
    );

    for (call, reason) in [
        ("f();", "passes other than one argument for `a`"),
        ("f(\"a\", \"b\");", "passes other than one argument for `a`"),
        ("f(\"a\");", "an argument at B.java:3"),
    ] {
        let source = format!(
            "class B {{
    void f(String... a) {{}}
    void use() {{ {call} }}
}}"
        );
        assert_refuses(
            "B.java",
            &source,
            "f(String",
            &[("parameters", "#0 String[] a")],
            reason,
        );
    }

    assert_refuses(
        "B.java",
        "class B {
    void f(Object a) {}
    void use(Object[] arr) { f(arr); }
}",
        "f(Object",
        &[("parameters", "#0 Object... a")],
        "would be the array of all elements",
    );

    assert_refuses(
        "B.java",
        "class B {
    void f(CharSequence... a) {}
    void use(CharSequence cs) { f(\"ok\", cs); }
}",
        "f(CharSequence",
        &[("parameters", "#0 String... a")],
        "an argument at B.java:3",
    );
}

#[test]
fn kotlin_varargs_spread_and_element_conversions() {
    assert_changes(
        "B.java",
        "public class B { public void f(String... a) {} }
// file: K.kt
fun k(b: B, arr: Array<String>) {
    b.f(\"a\", \"b\")
    b.f(*arr)
    b.f()
}",
        "f(String",
        &[("parameters", "#0 CharSequence... a")],
        &["public void f(CharSequence... a)"],
    );

    for call in ["b.f(*arr)", "b.f()", "b.f(\"a\", \"b\")"] {
        let source = format!(
            "public class B {{ public void f(String... a) {{}} }}
// file: K.kt
fun k(b: B, arr: Array<String>) {{ {call} }}"
        );
        assert_refuses(
            "B.java",
            &source,
            "f(String",
            &[("parameters", "#0 String[] a")],
            "passes other than one argument for `a`",
        );
    }

    assert_refuses(
        "B.java",
        "public class B { public void f(int... a) {} }
// file: K.kt
fun k(b: B, arr: IntArray) { b.f(*arr) }",
        "f(int",
        &[("parameters", "#0 long... a")],
        "an argument at K.kt:1",
    );
}

#[test]
fn kotlin_primitive_non_widening_and_nullability_checks() {
    for (old_ty, new_ty, kt_ty) in [
        ("byte", "short", "Byte"),
        ("byte", "int", "Byte"),
        ("short", "int", "Short"),
        ("int", "long", "Int"),
        ("int", "double", "Int"),
        ("float", "double", "Float"),
    ] {
        let source = format!(
            "public class B {{ public void f({old_ty} a) {{}} }}
// file: K.kt
fun k(b: B, v: {kt_ty}) {{ b.f(v) }}"
        );
        let params = format!("#0 {new_ty} a");
        assert_refuses(
            "B.java",
            &source,
            "f(",
            &[("parameters", &params)],
            "an argument at K.kt:1",
        );
    }

    assert_changes(
        "B.java",
        "public class B { public void f(Object a) {} }
// file: K.kt
fun k(b: B) { b.f(null) }",
        "f(Object",
        &[("parameters", "#0 String a")],
        &["public void f(String a)"],
    );
    assert_refuses(
        "B.java",
        "public class B { public void f(Integer a) {} }
// file: K.kt
fun k(b: B) { b.f(null) }",
        "f(Integer",
        &[("parameters", "#0 int a")],
        "an argument at K.kt:1",
    );

    assert_changes(
        "B.java",
        "public class B { public void f(Object a) {} }
// file: K.kt
fun k(b: B, s: String?) { b.f(s) }",
        "f(Object",
        &[("parameters", "#0 CharSequence a")],
        &["public void f(CharSequence a)"],
    );
    assert_refuses(
        "B.java",
        "public class B { public void f(Object a) {} }
// file: K.kt
fun k(b: B, s: String?) { b.f(s) }",
        "f(Object",
        &[("parameters", "#0 int a")],
        "an argument at K.kt:1",
    );

    assert_changes(
        "B.java",
        "public class B { public void f(String a) {} }
// file: K.kt
fun k(b: B, s: String) { b.f(s) }",
        "f(String",
        &[("parameters", "#0 CharSequence a")],
        &["public void f(CharSequence a)"],
    );
    assert_refuses(
        "B.java",
        "public class B { public void f(CharSequence a) {} }
// file: K.kt
fun k(b: B, cs: CharSequence) { b.f(cs) }",
        "f(CharSequence",
        &[("parameters", "#0 String a")],
        "an argument at K.kt:1",
    );
}

#[test]
fn kotlin_override_parameter_and_return_type_checks() {
    assert_changes(
        "B.java",
        "public class B {
    public int f(String s) { return s.length(); }
}
// file: K.kt
class K : B() {
    override fun f(s: String?): Int = if (s != null) 1 else 0
}",
        "f(String",
        &[("parameters", "#0 CharSequence s")],
        &[
            "public int f(CharSequence s)",
            "override fun f(s: CharSequence?): Int",
        ],
    );

    assert_refuses(
        "B.java",
        "public class B {
    public int f(String s) { return 0; }
}
// file: K.kt
class K : B() {
    override fun f(s: String): Int = s.length
}",
        "f(String",
        &[("parameters", "#0 Object s")],
        "a use of the parameter at K.kt:2",
    );

    assert_changes(
        "B.java",
        "public class B {
    public String f() { return \"a\"; }
}
// file: K.kt
class K : B() {
    override fun f(): String { return \"b\" }
}",
        "f()",
        &[("return_type", "CharSequence")],
        &["public CharSequence f()", "override fun f(): CharSequence?"],
    );

    assert_refuses(
        "B.java",
        "public class B {
    public Object f() { return \"a\"; }
}
// file: K.kt
class K : B() {
    override fun f(): Any = Any()
}",
        "f()",
        &[("return_type", "String")],
        "a `return` at K.kt:2",
    );

    assert_changes(
        "B.java",
        "public class B { public String f() { return \"x\"; } }
// file: K.kt
fun k(b: B) {
    val cs: CharSequence = b.f()
    val any: Any? = b.f()
}",
        "f()",
        &[("return_type", "CharSequence")],
        &["public CharSequence f()"],
    );
    assert_refuses(
        "B.java",
        "public class B { public String f() { return \"x\"; } }
// file: K.kt
fun k(b: B) {
    val s: String = b.f()
}",
        "f()",
        &[("return_type", "CharSequence")],
        "a use of the result at K.kt:2",
    );
}

#[test]
fn return_type_statements_and_chained_calls() {
    assert_changes(
        "B.java",
        "public class B {
    public int f() { throw new RuntimeException(); }
    void use() { f(); }
}
// file: K.kt
class K(b: B) {
    init { b.f() }
    fun m(b: B) {
        b.f()
        while (false) { b.f() }
        for (i in 0..1) { b.f() }
        try {} finally { b.f() }
    }
}",
        "f()",
        &[("return_type", "void")],
        &["public void f()"],
    );

    assert_changes(
        "B.java",
        "class B {
    String f() { return \"abc\"; }
    int use() { return f().length(); }
}",
        "f()",
        &[("return_type", "CharSequence")],
        &["CharSequence f()"],
    );

    assert_refuses(
        "B.java",
        "class B {
    String f() { return \"abc\"; }
    int use() { return f().length(); }
}",
        "f()",
        &[("return_type", "Object")],
        "a use of the result at B.java:3",
    );

    assert_changes(
        "B.java",
        "class B {
    String f() { return \"abc\"; }
    int use() { return f().hashCode(); }
}",
        "f()",
        &[("return_type", "Object")],
        &["Object f()"],
    );
}

#[test]
fn return_type_in_expressions_casts_instanceof_and_calls() {
    assert_changes(
        "B.java",
        "class B {
    int f() { return 1; }
    void use() {
        long a = -(f());
        long b = f() + 2;
        boolean c = f() > 0;
        boolean d = f() == 1;
        String s = \"v=\" + f();
        int e = (int) f();
        long g;
        g = f();
        int h = 0;
        h += f();
    }
}",
        "f()",
        &[("return_type", "long")],
        &["long f()"],
    );

    assert_changes(
        "B.java",
        "class B {
    byte f() { return 0; }
    int use(int[] arr) { return arr[f()]; }
}",
        "f()",
        &[("return_type", "int")],
        &["int f()"],
    );

    assert_changes(
        "B.java",
        "class B {
    String f() { return \"\"; }
    void take(CharSequence cs) {}
    void varargs(CharSequence... cs) {}
    boolean use() {
        take(f());
        varargs(\"a\", f());
        return f() instanceof String;
    }
}",
        "f()",
        &[("return_type", "CharSequence")],
        &["CharSequence f()"],
    );

    for (source, ret, reason) in [
        (
            "class B {
    int f() { return 1; }
    double use() { return f() & 1; }
}",
            "double",
            "a use of the result at B.java:3",
        ),
        (
            "class B {
    int f() { return 0; }
    int use(int[] arr) { return arr[f()]; }
}",
            "long",
            "a use of the result at B.java:3",
        ),
        (
            "class B {
    Object f() { return 1; }
    boolean use() { return f() instanceof Integer; }
}",
            "int",
            "a use of the result at B.java:3",
        ),
        (
            "class B {
    Object f() { return 1; }
    String use() { return (String) f(); }
}",
            "int",
            "a use of the result at B.java:3",
        ),
        (
            "class B {
    String f() { return \"x\"; }
    void take(String s) {}
    void use() { take(f()); }
}",
            "CharSequence",
            "a use of the result at B.java:4",
        ),
    ] {
        assert_refuses("B.java", source, "f()", &[("return_type", ret)], reason);
    }

    assert_changes(
        "B.java",
        "public class B { public String f() { return \"x\"; } }
// file: K.kt
class Sink { fun sink(label: CharSequence) {} }
fun k(b: B, s: Sink) { s.sink(label = b.f()) }",
        "f()",
        &[("return_type", "CharSequence")],
        &["public CharSequence f()"],
    );
    assert_refuses(
        "B.java",
        "public class B { public String f() { return \"x\"; } }
// file: K.kt
fun sink(label: String) {}
fun k(b: B) { sink(label = b.f()) }",
        "f()",
        &[("return_type", "CharSequence")],
        "a use of the result at K.kt:2",
    );
}

#[test]
fn body_return_and_parameter_use_edge_cases() {
    assert_changes(
        "B.java",
        "class B {
    int f(int n) {
        if (n <= 0) return 0;
        return f(n - 1);
    }
}",
        "f(int",
        &[("return_type", "long")],
        &["long f(int n)"],
    );

    assert_refuses(
        "B.java",
        "class B {
    Object f(boolean flag) {
        if (flag) return \"ok\";
        return Integer.valueOf(1);
    }
}",
        "f(boolean",
        &[("return_type", "String")],
        "a `return` at B.java:4",
    );

    assert_refuses(
        "B.java",
        "class B {
    void f(boolean flag) {
        if (flag) return;
        throw new RuntimeException();
    }
}",
        "f(boolean",
        &[("return_type", "int")],
        "a `return` at B.java:3",
    );

    assert_changes(
        "B.java",
        "class B {
    void f(int a) { a = 5; }
}",
        "f(int",
        &[("parameters", "#0 long a")],
        &["void f(long a)"],
    );
    assert_refuses(
        "B.java",
        "class B {
    void f(long a) { a = 5L; }
}",
        "f(long",
        &[("parameters", "#0 int a")],
        "a use of the parameter at B.java:2",
    );

    assert_refuses(
        "B.java",
        "class B {
    void f(int a) { long x = a & 1; }
}",
        "f(int",
        &[("parameters", "#0 double a")],
        "a use of the parameter at B.java:2",
    );

    assert_changes(
        "B.java",
        "class B {
    int f(String s) { return s.length(); }
}",
        "f(String",
        &[("parameters", "#0 CharSequence s")],
        &["int f(CharSequence s)"],
    );
    assert_refuses(
        "B.java",
        "class B {
    int f(String s) { return s.length(); }
}",
        "f(String",
        &[("parameters", "#0 Object s")],
        "a use of the parameter at B.java:2",
    );
}
