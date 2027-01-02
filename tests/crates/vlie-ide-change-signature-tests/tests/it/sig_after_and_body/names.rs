// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `signature/names.rs` and identifier/name validation
//! across Java releases, Kotlin keyword escaping, Unicode identifiers, and
//! combined method + parameter renames.

use vlie_core::Language;

use super::{
    assert_changes, assert_changes_with_versions, assert_refuses, assert_refuses_with_versions,
};

#[test]
fn java_keywords_and_literals_rejected_for_method_and_parameter_names() {
    let source = "class B { void f(int a) {} }";
    for bad in [
        "class", "int", "return", "static", "void", "public", "true", "false", "null",
    ] {
        assert_refuses(
            "B.java",
            source,
            "f(int",
            &[("name", bad)],
            "is not a valid Java identifier",
        );
        let rename_param = format!("#0 int {bad}");
        assert_refuses(
            "B.java",
            source,
            "f(int",
            &[("parameters", rename_param.as_str())],
            "is not a valid Java identifier",
        );
        let add_param = format!("#0, int {bad} = 0");
        assert_refuses(
            "B.java",
            source,
            "f(int",
            &[("parameters", add_param.as_str())],
            "is not a valid Java identifier",
        );
    }
}

#[test]
fn empty_whitespace_malformed_and_constructor_rename_rejected() {
    let source = "class B { B(int a) {} void f(int a) {} }";

    for empty in ["", "   ", "\t"] {
        assert_refuses(
            "B.java",
            source,
            "f(int",
            &[("name", empty)],
            "method name must not be empty",
        );
    }

    for malformed in ["1abc", "a-b", "a.b", "a b"] {
        assert_refuses(
            "B.java",
            source,
            "f(int",
            &[("name", malformed)],
            "is not a valid Java identifier",
        );
    }

    assert_refuses(
        "B.java",
        source,
        "f(int",
        &[("parameters", "#0 :")],
        "expected parameter name after `:`",
    );

    assert_refuses(
        "B.java",
        source,
        "f(int",
        &[("parameters", "#0, int 1bad = 0")],
        "is not a valid Java identifier",
    );

    assert_refuses(
        "B.java",
        source,
        "B(int",
        &[("name", "Other")],
        "cannot rename a constructor",
    );
}

#[test]
fn duplicate_parameter_names_rejected_on_rename_and_add() {
    let source = "class B { void f(int a, int b) {} }";

    for params in [
        "#0, #1 int a",
        "#0 int x, #1 int x",
        "#0, #1, int a = 0",
        "#0, int dup = 1, int dup = 2",
    ] {
        assert_refuses(
            "B.java",
            source,
            "f(int",
            &[("parameters", params)],
            "duplicate parameter name",
        );
    }
}

#[test]
fn unicode_and_dollar_identifiers_accepted_in_java_and_kotlin() {
    let source = "\
public class B {
    public int f(int a) { return a; }
    int use() { return f(1); }
}
// file: K.kt
class K : B() {
    override fun f(a: Int): Int = a
}
fun call(b: B): Int = b.f(2)";

    for (method, kt_method, param) in [
        ("café", "café", "αβγ"),
        ("$compute", "`$compute`", "_value"),
        ("计算", "计算", "数量"),
    ] {
        let param_spec = format!("#0 int {param}");
        assert_changes(
            "B.java",
            source,
            "f(int",
            &[("name", method), ("parameters", param_spec.as_str())],
            &[
                &format!("public int {method}(int {param})"),
                &format!("return {param};"),
                &format!("return {method}(1);"),
                &format!("override fun {kt_method}({param}: Int): Int = {param}"),
                &format!("b.{kt_method}(2)"),
            ],
        );
    }
}

#[test]
fn kotlin_hard_and_soft_keywords_as_java_names_escaped_in_kotlin() {
    let source = "\
public class B {
    public int f(int a) { return a; }
    int use() { return f(1); }
}
// file: K.kt
class K : B() {
    override fun f(a: Int): Int = a
}
fun call(b: B): Int = b.f(2)";

    // Kotlin hard keywords are valid Java identifiers and become backticked in Kotlin.
    for (method, param) in [("when", "val"), ("fun", "object"), ("in", "var")] {
        let param_spec = format!("#0 int {param}");
        assert_changes(
            "B.java",
            source,
            "f(int",
            &[("name", method), ("parameters", param_spec.as_str())],
            &[
                &format!("public int {method}(int {param})"),
                &format!("return {method}(1);"),
                &format!("override fun `{method}`(`{param}`: Int): Int = `{param}`"),
                &format!("b.`{method}`(2)"),
            ],
        );
    }

    // Kotlin soft keywords (`data`, `sealed`, `inline`, `suspend`) are valid
    // plain identifiers in both Java and Kotlin.
    for (method, param) in [("data", "sealed"), ("inline", "suspend")] {
        let param_spec = format!("#0 int {param}");
        assert_changes(
            "B.java",
            source,
            "f(int",
            &[("name", method), ("parameters", param_spec.as_str())],
            &[
                &format!("public int {method}(int {param})"),
                &format!("return {method}(1);"),
                &format!("override fun {method}({param}: Int): Int = {param}"),
                &format!("b.{method}(2)"),
            ],
        );
    }
}

#[test]
fn java_yield_method_name_checked_by_file_release_and_call_slot() {
    const DECL: &str =
        "package p;\npublic class B {\n    public static void f() {}\n    public void m() {}\n}";
    const UNQUAL_SUB: &str =
        "package p;\nclass C extends B {\n    void g() {\n        m();\n    }\n}";
    const QUAL_SUB: &str = "package p;\nclass C extends B {\n    void g() {\n        this.m();\n        super.m();\n    }\n}";
    const METHOD_REF: &str = "package p;\nclass C {\n    Runnable r(B b) { return b::m; }\n}";
    const STATIC_IMPORT: &str =
        "package q;\nimport static p.B.f;\nclass Use {\n    void g() {\n        f();\n    }\n}";

    // Unqualified call in Java 17 is refused with exact file:line, while Java 8 allows it.
    assert_refuses_with_versions(
        &[
            ("p/B.java", DECL, Language::Java, 8),
            ("p/C.java", UNQUAL_SUB, Language::Java, 17),
        ],
        "m()",
        &[("name", "yield")],
        "the call at p/C.java:4 can't name `yield` without a qualifier in its Java release",
    );
    assert_changes_with_versions(
        &[
            ("p/B.java", DECL, Language::Java, 17),
            ("p/C.java", UNQUAL_SUB, Language::Java, 8),
        ],
        "m()",
        &[("name", "yield")],
        &["public void yield()", "yield();"],
    );

    // Qualified calls (`this.yield()`, `super.yield()`) and method references (`b::yield`)
    // are allowed in Java 17.
    assert_changes_with_versions(
        &[
            ("p/B.java", DECL, Language::Java, 17),
            ("p/C.java", QUAL_SUB, Language::Java, 17),
        ],
        "m()",
        &[("name", "yield")],
        &["this.yield();", "super.yield();"],
    );
    assert_changes_with_versions(
        &[
            ("p/B.java", DECL, Language::Java, 17),
            ("p/C.java", METHOD_REF, Language::Java, 17),
        ],
        "m()",
        &[("name", "yield")],
        &["return b::yield;"],
    );

    // Static import followed by unqualified call in Java 17 is refused at the call line.
    assert_refuses_with_versions(
        &[
            ("p/B.java", DECL, Language::Java, 8),
            ("q/Use.java", STATIC_IMPORT, Language::Java, 17),
        ],
        "f()",
        &[("name", "yield")],
        "the call at q/Use.java:5 can't name `yield` without a qualifier in its Java release",
    );

    // Kotlin caller is not restricted by Java 14+ `yield` call-slot rule.
    let kt_caller = "package p\nfun call(b: B) { b.m() }";
    assert_changes_with_versions(
        &[
            ("p/B.java", DECL, Language::Java, 17),
            ("p/K.kt", kt_caller, Language::Kotlin, 0),
        ],
        "m()",
        &[("name", "yield")],
        &["public void yield()", "b.yield()"],
    );
}

#[test]
fn java_yield_kept_delegating_overload_checked_with_and_without_rename() {
    // Method already named `yield` in Java 17: keeping a delegating overload
    // without renaming would emit an unqualified `yield(1)` call and is refused.
    let already_yield = "class B {\n    void yield() {}\n}";
    assert_refuses_with_versions(
        &[("B.java", already_yield, Language::Java, 17)],
        "yield()",
        &[
            ("parameters", "int x = 1"),
            ("keep_delegating_overload", "true"),
        ],
        "the call at B.java:2 can't name `yield` without a qualifier in its Java release",
    );

    // In Java 8, keeping a delegating overload for `yield` is allowed.
    assert_changes_with_versions(
        &[("B.java", already_yield, Language::Java, 8)],
        "yield()",
        &[
            ("parameters", "int x = 1"),
            ("keep_delegating_overload", "true"),
        ],
        &["void yield() { yield(1); }", "void yield(int x) {}"],
    );

    // Renaming `f` -> `yield` on a Java 8 declaration with `keep_delegating_overload = true`
    // leaves a Java 17 unqualified caller calling `f()`, so it succeeds.
    let decl = "public class B { public void f() {} }";
    let caller = "class C extends B { void g() { f(); } }";
    assert_changes_with_versions(
        &[
            ("B.java", decl, Language::Java, 8),
            ("C.java", caller, Language::Java, 17),
        ],
        "f()",
        &[("name", "yield"), ("keep_delegating_overload", "true")],
        &[
            "public void f() { yield(); }",
            "public void yield() {}",
            "{ f(); }",
        ],
    );
}

#[test]
fn java_underscore_identifier_checked_across_java_8_and_java_17_files() {
    let base = "public class B {\n    public void f() {}\n}";
    let sub = "class C extends B {\n    @Override\n    public void f() {}\n}";
    let caller = "class Use {\n    void g(B b) {\n        b.f();\n    }\n}";

    // Single Java 8 file allows `_`.
    assert_changes_with_versions(
        &[("B.java", base, Language::Java, 8)],
        "f()",
        &[("name", "_")],
        &["public void _() {}"],
    );

    // Single Java 17 file rejects `_` during option resolution.
    assert_refuses_with_versions(
        &[("B.java", base, Language::Java, 17)],
        "f()",
        &[("name", "_")],
        "`_` is not a valid Java identifier",
    );

    // Mixed release: Java 8 base + Java 17 overrider is caught by `check_written_names`.
    assert_refuses_with_versions(
        &[
            ("B.java", base, Language::Java, 8),
            ("C.java", sub, Language::Java, 17),
        ],
        "f()",
        &[("name", "_")],
        "`_` isn't an identifier at C.java:3 in its Java release",
    );

    // Mixed release: Java 8 base + Java 17 caller is caught by `check_written_names`.
    assert_refuses_with_versions(
        &[
            ("B.java", base, Language::Java, 8),
            ("Use.java", caller, Language::Java, 17),
        ],
        "f()",
        &[("name", "_")],
        "`_` isn't an identifier at Use.java:3 in its Java release",
    );
}

#[test]
fn method_rename_and_parameter_rename_combined_java_and_kotlin() {
    let source = "\
public class Service {
    public String greet(String target, int times) {
        return target + times;
    }
    String run() {
        return greet(\"world\", 2);
    }
}
class LoudService extends Service {
    @Override
    public String greet(String target, int times) {
        return target.toUpperCase() + times;
    }
}
// file: KtService.kt
class KtService : Service() {
    override fun greet(target: String, times: Int): String = \"$target#$times\"
}
fun invokeService(s: Service): String = s.greet(\"kt\", 3)";

    assert_changes(
        "Service.java",
        source,
        "greet(String",
        &[
            ("name", "welcome"),
            ("parameters", "#0 String recipient, #1 int repeat"),
        ],
        &[
            "public String welcome(String recipient, int repeat)",
            "return recipient + repeat;",
            "return welcome(\"world\", 2);",
            "return recipient.toUpperCase() + repeat;",
            "override fun welcome(recipient: String, repeat: Int): String = \"$recipient#$repeat\"",
            "s.welcome(\"kt\", 3)",
        ],
    );
}

#[test]
fn constructor_change_with_delegating_overload_skips_written_name_checks() {
    let source = "\
class Box {
    final int value;
    Box(int value) {
        this.value = value;
    }
    Box make() {
        return new Box(1);
    }
}";

    assert_changes(
        "Box.java",
        source,
        "Box(int",
        &[
            ("parameters", "#0 int seed, int scale = 2"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "Box(int value) {",
            "this(value, 2);",
            "Box(int seed, int scale)",
            "this.value = seed;",
            "return new Box(1);",
        ],
    );
}

#[test]
fn yield_boundary_between_java_13_and_java_14_and_multiline_place_numbers() {
    let decl = "package p;\npublic class B {\n    public void run() {}\n}";
    let caller = "\
package p;

class Caller extends B {
    void a() {}
    void b() {
        run();
    }
}";

    // Java 13 still allows an unqualified call to `yield()`.
    assert_changes_with_versions(
        &[
            ("p/B.java", decl, Language::Java, 13),
            ("p/Caller.java", caller, Language::Java, 13),
        ],
        "run()",
        &[("name", "yield")],
        &["public void yield()", "yield();"],
    );

    // Java 14 forbids unqualified `yield()` and reports the exact 1-based line (`p/Caller.java:6`).
    assert_refuses_with_versions(
        &[
            ("p/B.java", decl, Language::Java, 13),
            ("p/Caller.java", caller, Language::Java, 14),
        ],
        "run()",
        &[("name", "yield")],
        "the call at p/Caller.java:6 can't name `yield` without a qualifier in its Java release",
    );
}
