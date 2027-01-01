// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant expressions of JLS 15.29 that code depends on, which stay
//! constant only when the extracted variable is `final`.

use super::movement::extracted;
use super::*;

/// The text after extracting `expression` to a variable that `declare_final`
/// describes, or `None` where that is refused.
fn declared(member: &str, expression: &str, declare_final: bool) -> Option<String> {
    let source = format!(
        "@interface Tag {{ String value(); }}
class A {{ static boolean flag; {member} }}"
    );
    let options = [("declare_final".to_owned(), declare_final.to_string())];
    match extracted(Language::Java, &source, expression, &options)
        .unwrap_or_else(|| panic!("not offered: {member}"))
    {
        Ok(text) => Some(text),
        Err(TransactionError::InvalidOption { key, .. }) if key == "declare_final" => None,
        Err(error) => panic!("{member}: {error}"),
    }
}

#[track_caller]
fn stays_constant(cases: &[(&str, &str)]) {
    for &(member, expression) in cases {
        assert_eq!(declared(member, expression, false), None, "{member}");
        let text = declared(member, expression, true).unwrap();
        assert!(text.contains("final "), "{text}");
    }
}

#[track_caller]
fn can_vary(cases: &[(&str, &str)]) {
    for &(member, expression) in cases {
        let text = declared(member, expression, false);
        assert!(text.is_some(), "{member}");
    }
}

/// Each operand of a constant that an assignment narrows is a constant,
/// also the condition of a conditional expression.
#[test]
fn an_operand_of_a_narrowed_constant_stays_one() {
    stays_constant(&[
        ("byte f() { return true ? 1 : 2; }", "true"),
        ("byte f() { return (1 < 2) ? 1 : 2; }", "1 < 2"),
        ("byte f() { return 1 < 2 ? 1 : 2; }", "1"),
        (
            "byte f() { byte b = (true || false) ? 1 : 2; return b; }",
            "true",
        ),
        (
            "char f() { char c; c = true ? 'a' : 98; return c; }",
            "true",
        ),
    ]);
    can_vary(&[
        ("int f() { return true ? 1 : 2; }", "true"),
        ("byte f(byte a, byte b) { return true ? a : b; }", "true"),
        ("long f() { return true ? 1 : 2; }", "true"),
    ]);
}

/// A variable with a constant initializer is a constant itself, so all that
/// needs its value needs that of the initializer.
#[test]
fn an_initializer_of_a_needed_constant_variable_stays_constant() {
    let body = |uses: &str| format!("void f(int a) {{ final int x = 1 + 2; {uses} }}");
    let methods = [
        "byte b = x;",
        "byte b = (byte) 1; b = x + 1;",
        "final int y = -x; byte b = y;",
        "byte b = (int) x;",
        "byte[] b = {x};",
        "byte[] b = new byte[] {0, x};",
        "byte n = 0; byte b = a > 0 ? n : x;",
        "byte n = 0; byte b = a > 0 ? x : n;",
        "switch (a) { case x: break; default: }",
        "switch (a) { case 0: break; case x + 1: }",
        "@Tag(\"a\" + x) int q = 1;",
        "new Object() { byte g() { return x; } };",
        "new Object() { byte g = x; };",
        "class L { void g(int a) { switch (a) { case x: } } }",
    ]
    .map(body);
    for method in &methods {
        stays_constant(&[(method, "1 + 2"), (method, "1")]);
    }
    let methods = [
        "int b = x;",
        "byte b = (byte) x;",
        "long b = x + 1;",
        "int n = 0; int b = a > 0 ? n : x;",
        "switch (x) { case 1: }",
        "@Tag(\"a\") int q = x;",
        "int[] b = {x};",
    ]
    .map(body);
    for method in &methods {
        can_vary(&[(method, "1 + 2"), (method, "1")]);
    }
    // Only a `final` variable is a constant.
    can_vary(&[("void f(int a) { int x = 1 + 2; int b = x; }", "1 + 2")]);
}

/// A constant condition decides which statements are reachable (JLS 14.22)
/// and which variables are assigned (JLS 16).
#[test]
fn a_constant_condition_stays_one() {
    let looping = |last: &str| format!("int f() {{ final boolean x = !false; {last} }}");
    let loops = ["while (x) { }", "do { } while (x);", "for (; x; ) { }"].map(looping);
    for method in &loops {
        stays_constant(&[(method, "!false")]);
    }
    stays_constant(&[
        ("int f() { int k; if (true) k = 1; return k; }", "true"),
        (
            "int f() { int k; if (true || flag) k = 1; return k; }",
            "true",
        ),
        ("final int k; A() { if (true) k = 1; }", "true"),
    ]);
    can_vary(&[
        ("int f() { int k = 0; if (true) k = 1; return k; }", "true"),
        (
            "int f(int a) { int k; if (a > 1) k = 1; else k = 2; return k; }",
            "a > 1",
        ),
    ]);
}

/// Equal constant strings are one object (JLS 3.10.5), which `==` tells from
/// a string that code computes.
#[test]
fn a_constant_string_compared_by_identity_stays_constant() {
    stays_constant(&[
        (
            "boolean f(String s) { return \"a\" + \"b\" == s; }",
            "\"a\"",
        ),
        ("boolean f(String s) { return \"a\" + 1 != s; }", "\"a\""),
    ]);
    can_vary(&[
        (
            "boolean f(String s) { return \"a\" + \"b\" == s; }",
            "\"a\" + \"b\"",
        ),
        ("String f() { return \"a\" + \"b\"; }", "\"a\""),
    ]);
}

/// A literal operand has the type its place gives it.
#[test]
fn a_kotlin_operand_keeps_the_type_its_place_gave_it() {
    for (value, expression, declaration) in [
        ("1 + 2", "1", "val long: Long = 1"),
        ("1 + 2 * 3", "2 * 3", "val long: Long = 2 * 3"),
        ("1 - (2)", "2", "val long: Long = 2"),
        ("(1 + 2) * 3", "1 + 2", "val long: Long = 1 + 2"),
        // An operand beside a `Long` is an `Int`.
        ("1 + n", "1", "val int = 1"),
    ] {
        let source = format!("fun f(n: Long): Long {{ return {value} }}");
        let edited = extracted(Language::Kotlin, &source, expression, &[]);
        let edited = edited
            .unwrap_or_else(|| panic!("not offered: {value}"))
            .unwrap();
        assert!(edited.contains(declaration), "{value}: {edited}");
    }
}

/// What a method needs is found once, however many of its expressions are
/// compared with the extracted one.
#[test]
fn many_occurrences_share_one_search_for_constants() {
    let work = |count: usize| {
        let uses = "b = 12 + 30;\n".repeat(count);
        let source = format!("class A {{ void f(byte b) {{\n{uses}}} }}");
        vlie_ide_extract_local::refactor::extract::SEARCHES.set(0);
        let options = [("replace_all_occurrences".to_owned(), "true".to_owned())];
        let edited = extracted(Language::Java, &source, "12 + 30", &options);
        let edited = edited.unwrap().unwrap();
        assert_eq!(edited.matches("= value;").count(), count, "{edited}");
        vlie_ide_extract_local::refactor::extract::SEARCHES.get()
    };
    assert_eq!(work(4), work(40));
}
