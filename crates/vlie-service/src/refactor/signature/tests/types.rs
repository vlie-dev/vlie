// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Changed parameter, result and exception types against the code that uses
//! them.

use super::{assert_changes, assert_refuses};

#[test]
fn arguments_and_body_uses_fit_a_new_parameter_type() {
    for (source, needle, parameters, expected) in [
        (
            "class B {
    long f(int a) { String s = \"\" + a; g(a); if (a > 2) return a; return 1; }
    void g(long q) {}
    void h() { f(3); byte b = 1; f(b); }
}",
            "f(int",
            "#0 long a",
            "long f(long a)",
        ),
        (
            "class B {
    int f(int n) { return n == 0 ? 0 : f(n - 1); }
}",
            "f(int",
            "#0 long n",
            "int f(long n)",
        ),
        (
            "import java.util.*;
class B {
    int f(List<String> a) { return a.size(); }
    void h(ArrayList<String> l) { f(l); }
}",
            "f(List",
            "#0 Collection<String> a",
            "int f(Collection<String> a)",
        ),
        (
            "class B {
    void f(int a[]) {}
    void g() { f(new int[]{1}); }
}",
            "f(int",
            "#0 int[]... a",
            "void f(int[]... a)",
        ),
    ] {
        assert_changes(
            "B.java",
            source,
            needle,
            &[("parameters", parameters)],
            &[expected],
        );
    }
}

#[test]
fn an_argument_or_body_use_that_does_not_fit_is_refused() {
    for (source, needle, parameters, reason) in [
        (
            "class B {
    void f(int a) {}
    void g() { f(1); }
}",
            "f(int",
            "#0 String a",
            "an argument at B.java:3",
        ),
        (
            "class B {
    int f(int a) { int[] x = new int[3]; return x[a]; }
}",
            "f(int",
            "#0 long a",
            "a use of the parameter at B.java:2",
        ),
        (
            "import java.util.*;
class B {
    String f(List<String> a) { return a.get(0); }
}",
            "f(List",
            "#0 Collection<String> a",
            "a use of the parameter at B.java:3",
        ),
        (
            "class B {
    void f(String s) {}
    void g() { f(null); }
}",
            "f(String",
            "#0 String... s",
            "would be the array of all elements",
        ),
        (
            "class B { public void f(int a) {} }
// file: K.kt
fun k(b: B, a: Int) = b.f(a)",
            "f(int",
            "#0 long a",
            "an argument at K.kt:1",
        ),
        (
            "class B { public void f(String... a) {} }
// file: K.kt
fun k(b: B) = b.f(\"x\")",
            "f(String",
            "#0 String[] a",
            "an argument at K.kt:1",
        ),
    ] {
        assert_refuses(
            "B.java",
            source,
            needle,
            &[("parameters", parameters)],
            reason,
        );
    }
}

#[test]
fn a_new_result_fits_the_body_and_every_use() {
    let list = "import java.util.*;
class B {
    List<String> f() { return new ArrayList<>(); }
    void h() { for (String s : f()) {} f().size(); List<String> k = f(); }
}";
    assert_changes(
        "B.java",
        list,
        "f() {",
        &[("return_type", "ArrayList<String>")],
        &["ArrayList<String> f()"],
    );
    let throwing = "class B {
    void f() { throw new RuntimeException(); }
    void g() { f(); }
}";
    assert_changes(
        "B.java",
        throwing,
        "f()",
        &[("return_type", "int")],
        &["int f()"],
    );

    for (source, result, reason) in [
        ("class B { int f() { return 1; } }", "void", "a `return`"),
        ("class B { void f() {} }", "int", "the end of the body"),
        (
            "abstract class B { abstract int f(); int g() { return f(); } }",
            "void",
            "a use of the result",
        ),
        (
            "abstract class B { abstract int f(); void g() { int x = f(); } }",
            "long",
            "a use of the result",
        ),
    ] {
        assert_refuses("B.java", source, "f()", &[("return_type", result)], reason);
    }
}

#[test]
fn a_changed_throws_clause_fits_bodies_and_callers() {
    let recursive = "class B {
    void f(int n) { if (n > 0) f(n - 1); }
    void h() { try { f(1); } catch (Exception e) {} }
}
class C extends B {
    @Override void f(int n) { super.f(n); }
}";
    assert_changes(
        "B.java",
        recursive,
        "f(int",
        &[("throws", "java.io.IOException")],
        &[
            "void f(int n) throws IOException { if",
            "void f(int n) throws IOException { super",
        ],
    );
    let shared = "import java.io.*;
class B {
    void f() throws IOException {}
    void k() throws IOException {}
    void g() { try { f(); k(); } catch (IOException e) {} }
    void h() { try { f(); } catch (Exception e) {} }
}";
    assert_changes("B.java", shared, "f()", &[("throws", "")], &["void f() {}"]);

    for (source, throws, reason) in [
        (
            "class B {
    void f() {}
    void g() { try { f(); } catch (RuntimeException e) { new java.io.IOException(); } }
}",
            "java.io.IOException",
            "does not handle",
        ),
        ("class B { void f() {} }", "String", "is no exception"),
        (
            "class B { void f() throws java.io.IOException { throw new java.io.IOException(); } }",
            "",
            "the body throws",
        ),
        (
            "class B {
    void f() throws java.io.IOException {}
    void g() { try { f(); } catch (java.io.IOException e) {} }
}",
            "",
            "would catch nothing",
        ),
    ] {
        assert_refuses("B.java", source, "f()", &[("throws", throws)], reason);
    }
}

#[test]
fn a_type_variable_fits_itself_alone() {
    let source = |old: &str| {
        format!(
            "import java.util.*;
class B<T> {{
    void f({old} a) {{}}
    void g(T t, List<T> l) {{ {} }}
}}",
            if old == "Object" { "f(t);" } else { "f(l);" }
        )
    };
    for (old, new, fits) in [
        ("Object", "T", true),
        ("Object", "String", false),
        ("List<T>", "Collection<T>", true),
        ("List<T>", "Collection<String>", false),
        ("List<T>", "Collection<? extends T>", true),
        ("List<T>", "Collection<? extends String>", false),
        ("List<T>", "Object", true),
    ] {
        let source = source(old);
        let parameters = format!("#0 {new} a");
        let answers = &[("parameters", parameters.as_str())];
        if fits {
            let expected = format!("void f({new} a)");
            assert_changes("B.java", &source, "f(", answers, &[&expected]);
        } else {
            assert_refuses("B.java", &source, "f(", answers, "an argument at B.java:4");
        }
    }
}

#[test]
fn a_body_keeps_what_it_calls_and_computes() {
    let refused = [
        // `g(String)` gives no `int`.
        (
            "class B {
    static int g(Object o) { return 1; }
    static String g(String s) { return \"\"; }
    int f(Object x) { return g(x); }
}",
            "#0 String x",
            "would not compile at B.java:4",
        ),
        (
            "class B {
    static int g(Object o) { return 1; }
    static int g(String s) { return 2; }
    int f(Object x) { return g(x); }
}",
            "#0 String x",
            "another method at B.java:4",
        ),
        // The receiver's class has a more specific method.
        (
            "class B {
    static class P { int m(Object o) { return 1; } }
    static class Q extends P { int m(String s) { return 2; } }
    int f(P x) { return x.m(\"\"); }
}",
            "#0 Q x",
            "another method at B.java:4",
        ),
        (
            "class B {
    void f(Object x) { var y = x; y = new Object(); }
}",
            "#0 String x",
            "would not compile at B.java:2",
        ),
        (
            "import java.util.*;
class B {
    void f(Object x) { var l = new ArrayList<>(List.of(x)); l.add(1); }
}",
            "#0 String x",
            "would not compile at B.java:3",
        ),
        (
            "class B {
    static int g(Object o) { return 1; }
    static int g(String s) { return 2; }
    int f(Object x, boolean b) { return g(b ? x : \"\"); }
}",
            "#0 String x, #1 boolean b",
            "another method at B.java:4",
        ),
        (
            "class B {
    static int g(Object o) { return 1; }
    static int g(String s) { return 2; }
    Object f(Object x) { return new Object() { int m() { return g(x); } }; }
}",
            "#0 String x",
            "another method at B.java:4",
        ),
        (
            "class B {
    String f(int x) { return \"\" + x; }
}",
            "#0 double x",
            "another result at B.java:2",
        ),
        (
            "class B {
    double f(int x) { return x / 2; }
}",
            "#0 double x",
            "another result at B.java:2",
        ),
    ];
    for (source, parameters, reason) in refused {
        assert_refuses(
            "B.java",
            source,
            "f(",
            &[("parameters", parameters)],
            reason,
        );
    }
    for (source, parameters, expected) in [
        (
            "class B {
    static int g(Object o) { return 1; }
    static int g(Integer i) { return 2; }
    int f(Object x) { Object y = x; return g(x) + x.hashCode() + (\"\" + x).length(); }
}",
            "#0 String x",
            "int f(String x)",
        ),
        // The library prints a wider integer alike.
        (
            "class B {
    void f(int x) { System.out.println(x); }
}",
            "#0 long x",
            "void f(long x)",
        ),
    ] {
        assert_changes(
            "B.java",
            source,
            "f(",
            &[("parameters", parameters)],
            &[expected],
        );
    }
}

#[test]
fn a_caller_keeps_what_it_calls_with_the_result() {
    for (source, reason) in [
        (
            "class B {
    Object f() { return \"\"; }
    static int g(Object o) { return 1; }
    static int g(String s) { return 2; }
    int h() { return g(f()); }
}",
            "another method at B.java:5",
        ),
        (
            "class B {
    Object f() { return \"\"; }
    void h() { var y = f(); y = new Object(); }
}",
            "would not compile at B.java:3",
        ),
        (
            "public class B { public Object f() { return \"\"; } }
// file: K.kt
fun k(b: B) = b.f()",
            "without a written type would have another one at K.kt:1",
        ),
    ] {
        assert_refuses(
            "B.java",
            source,
            "f()",
            &[("return_type", "String")],
            reason,
        );
    }
    assert_changes(
        "B.java",
        "public class B { public Object f() { return \"\"; } }
// file: K.kt
fun k(b: B): Any = b.f()",
        "f()",
        &[("return_type", "String")],
        &["String f()"],
    );
}

#[test]
fn a_kotlin_constant_fits_by_its_value() {
    let source = |old: &str, value: &str| {
        format!(
            "public class B {{ public void f({old} a) {{}} }}
// file: K.kt
fun k(b: B) {{ b.f({value}) }}"
        )
    };
    for (old, new, value, fits) in [
        ("long", "int", "2147483647", true),
        ("long", "int", "2147483648", false),
        ("long", "int", "-2147483648", true),
        ("long", "int", "-2147483649", false),
        ("long", "int", "0x7FFFFFFF", true),
        ("long", "int", "0xFFFFFFFF", false),
        ("long", "int", "0b101", true),
        ("long", "int", "1L", false),
        ("int", "long", "1", true),
        ("int", "byte", "127", true),
        ("int", "byte", "128", false),
        ("int", "byte", "-128", true),
        ("int", "short", "32768", false),
        ("int", "double", "1", false),
    ] {
        let source = source(old, value);
        let parameters = format!("#0 {new} a");
        let answers = &[("parameters", parameters.as_str())];
        if fits {
            let expected = format!("void f({new} a)");
            assert_changes("B.java", &source, "f(", answers, &[&expected]);
        } else {
            assert_refuses("B.java", &source, "f(", answers, "an argument at K.kt:1");
        }
    }
}

#[test]
fn a_java_constant_is_not_narrowed_as_an_argument() {
    assert_refuses(
        "B.java",
        "class B {
    void f(int a) {}
    void g() { f(1); }
}",
        "f(int",
        &[("parameters", "#0 byte a")],
        "an argument at B.java:3",
    );
}

#[test]
fn a_returned_constant_is_narrowed_by_its_value() {
    let source = |value: &str| {
        format!(
            "class B {{
    static final int HIGH = 127;
    static int variable = 1;
    int f(boolean c) {{ final int local = 5; return {value}; }}
}}"
        )
    };
    for (value, result, fits) in [
        ("127", "byte", true),
        ("128", "byte", false),
        ("-128", "byte", true),
        ("-129", "byte", false),
        ("0x7f", "byte", true),
        ("(1)", "byte", true),
        ("1 + 2", "byte", true),
        ("HIGH", "byte", true),
        ("HIGH + 1", "byte", false),
        ("B.HIGH", "byte", true),
        ("local", "byte", true),
        ("'a'", "byte", true),
        ("variable", "byte", false),
        // Neither branch is narrowed for itself.
        ("c ? 1 : 2", "byte", false),
        ("true ? 1 : 2", "byte", true),
        ("32767", "short", true),
        ("32768", "short", false),
        ("65535", "char", true),
        ("65536", "char", false),
        ("-1", "char", false),
        ("127", "Byte", true),
        ("128", "Byte", false),
        ("32767", "Short", true),
        ("97", "Character", true),
        ("-1", "Character", false),
        // Only the narrower types take an `int` constant this way.
        ("5", "Long", false),
    ] {
        let source = source(value);
        let answers = &[("return_type", result)];
        if fits {
            assert_changes("B.java", &source, "f(", answers, &[&format!("{result} f(")]);
        } else {
            assert_refuses("B.java", &source, "f(", answers, "a `return`");
        }
    }
}
