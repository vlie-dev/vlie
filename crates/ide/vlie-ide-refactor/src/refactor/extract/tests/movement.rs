// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What moving an expression in front of its statement can change: the type
//! its place gave it, the order of evaluation, and the values it shares.

use super::*;

/// `text` after extracting the first `expression` alone with `options`, or
/// `None` where that isn't offered.
pub(super) fn extracted(
    language: Language,
    text: &str,
    expression: &str,
    options: &[(String, String)],
) -> Option<Result<String, TransactionError>> {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Byte {}");
    db.add_java("package java.lang; public final class String {}");
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(text, expression));
    let (_, action) = actions.first()?;
    Some(
        crate::fixes::compute_fix_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            options,
        )
        .map(|tx| crate::transaction::apply(text, &tx.file_edits[0].edits)),
    )
}

#[track_caller]
fn declares(language: Language, text: &str, expression: &str, declaration: &str) {
    let edited = extracted(language, text, expression, &[])
        .unwrap_or_else(|| panic!("not offered:\n{text}"))
        .unwrap();
    assert!(edited.contains(declaration), "{edited}");
}

/// A branch takes its type from the place of the whole expression.
#[test]
fn a_kotlin_branch_keeps_the_type_its_place_gave_it() {
    for (value, declared) in [
        ("if (c) 1 else 2", "val long: Long = if"),
        ("when (c) { true -> 1; else -> 2 }", "val long: Long = when"),
        ("try { 1 } finally { }", "val long: Long = try"),
    ] {
        let source = format!("fun f(c: Boolean): Long {{ return {value} }}");
        declares(Language::Kotlin, &source, value, declared);
    }
    declares(
        Language::Kotlin,
        "fun f(c: Boolean): Long? { return if (c) 1 else null }",
        "if (c) 1 else null",
        "val long: Long? = if",
    );
    declares(
        Language::Kotlin,
        "fun f(c: Boolean, n: Long): Long { return if (c) 1 else n }",
        "if (c) 1 else n",
        "val long: Long = if",
    );
    let boxes = "class Box<T>(val v: T?)
class P { fun <T> make(): Box<T> = Box(null) }
fun <T> box(): Box<T> = Box(null)
fun f(c: Boolean, p: P?, b: Box<Int>?): Box<Int>? { return ";
    for (value, declared) in [
        ("if (c) box() else box()", "val box2: Box<Int> = if"),
        ("b ?: box()", "val box2: Box<Int> = b ?: box()"),
        ("p?.make()", "val make2: Box<Int>? = p?.make()"),
    ] {
        declares(
            Language::Kotlin,
            &format!("{boxes}{value} }}"),
            value,
            declared,
        );
    }
    for value in ["({ it + 1 })", "if (c) ({ it + 1 }) else ({ it })"] {
        declares(
            Language::Kotlin,
            &format!("fun f(c: Boolean): (Int) -> Int {{ return {value} }}"),
            value,
            "val value: (Int) -> Int = ",
        );
    }
    // Nothing about these depends on their place.
    declares(
        Language::Kotlin,
        "fun f(c: Boolean, n: Long): Long { return if (c) n else n }",
        "if (c) n else n",
        "val long = if (c) n else n",
    );
}

/// JLS 5.2 narrows a constant, but no variable, to `byte`.
#[test]
fn a_java_constant_keeps_the_type_an_assignment_narrows_it_to() {
    let method = |body: &str| format!("class A {{ byte f(boolean c, byte b) {{ {body} }} }}");
    for (body, value) in [
        ("return 12 + 30;", "12 + 30"),
        ("byte x = 12 + 30; return x;", "12 + 30"),
        ("Byte x = 12 + 30; return x;", "12 + 30"),
        ("byte x, y = 0; x = (12 + 30); return x;", "12 + 30"),
        ("b = 12 + 30; return b;", "12 + 30"),
    ] {
        declares(
            Language::Java,
            &method(body),
            value,
            &format!("final byte value = {value};"),
        );
    }
    declares(
        Language::Java,
        &method("int x = 12 + 30; return b;"),
        "12 + 30",
        "final int value = 12 + 30;",
    );
    // An operand stays an `int` and has to stay constant.
    let final_ = |value: &str| [("declare_final".to_owned(), value.to_owned())];
    let source = method("return 12 + 30;");
    assert!(
        extracted(Language::Java, &source, "12", &final_("true"))
            .unwrap()
            .unwrap()
            .contains("final int value = 12;")
    );
    assert!(matches!(
        extracted(Language::Java, &source, "12", &final_("false")),
        Some(Err(TransactionError::InvalidOption { .. }))
    ));
}

/// The value that is called is read before the arguments.
#[test]
fn an_argument_does_not_move_before_the_value_it_is_passed_to() {
    for (language, source) in [
        (
            Language::Kotlin,
            "var h: (Int) -> Unit = {}\nfun f() { h(n()) }\nfun n(): Int { h = {}; return 1 }",
        ),
        (
            Language::Java,
            "class A { A next; void f() { next.<String>k(n()); } int n() { next = null; return 1; } <T> int k(int a) { return a; } }",
        ),
    ] {
        assert_eq!(extracted(language, source, "n()", &[]), None, "{source}");
    }
    declares(
        Language::Kotlin,
        "fun f() { g(1, n()) }\nfun n() = 1\nfun g(a: Int, b: Int) {}",
        "n()",
        "val n2 = n()",
    );
    declares(
        Language::Kotlin,
        "fun f() { g(a = 1, b = n()) }\nfun n() = 1\nfun g(a: Int, b: Int) {}",
        "n()",
        "val n2 = n()",
    );
}

/// A function of a script or of a body is no value that a call reads first.
#[test]
fn an_argument_moves_before_the_call_of_a_script_or_local_function() {
    for (language, source) in [
        (
            Language::KotlinScript,
            "g(n())\nfun g(a: Int) {}\nfun n() = 1",
        ),
        (
            Language::Kotlin,
            "fun f() { fun g(a: Int) {}; g(n()) }\nfun n() = 1",
        ),
    ] {
        declares(language, source, "n()", "val n2 = n()");
    }
    let value = "var g: (Int) -> Unit = {}\ng(n())\nfun n(): Int { g = {}; return 1 }";
    assert_eq!(extracted(Language::KotlinScript, value, "n()", &[]), None);
}

/// Code that shows no write can still run the lambda that writes.
#[test]
fn a_variable_a_lambda_writes_is_not_shared() {
    let source = "infix fun Int.then(run: () -> Int) = run()
fun f(p: Int): Int {
    var n = p
    val add = { n++ }
    val x = n + 1
    1 then add
    return n + 1
}";
    let (db, file) = TestDb::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
    assert_eq!(actions.len(), 1, "{actions:?}");
}

#[test]
fn a_name_in_a_string_is_taken() {
    let mut db = TestDb::new();
    db.add_kotlin("class O { val int = 3 }");
    let source = "fun f(o: O): Int { val a = 12 + 30; with(o) { println(\"$int\") }; return a }";
    let file = db.add_file_lang(source, Language::Kotlin).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    let tx =
        crate::fixes::compute_fix(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
    let edited = crate::transaction::apply(source, &tx.file_edits[0].edits);
    assert!(edited.contains("val int2 = 12 + 30"), "{edited}");
}

/// A lambda converts what it returns as an assignment does (JLS 15.27.3), so
/// a constant it returns stays one.
#[test]
fn a_java_constant_a_lambda_returns_stays_a_constant() {
    let source = "interface S { byte get(); }
class A { S f() { return () -> { return 12 + 30; }; } }";
    let options = |value: &str| [("declare_final".to_owned(), value.to_owned())];
    for expression in ["12 + 30", "12"] {
        assert!(matches!(
            extracted(Language::Java, source, expression, &options("false")),
            Some(Err(TransactionError::InvalidOption { .. }))
        ));
        let edited = extracted(Language::Java, source, expression, &options("true"));
        let edited = edited.unwrap().unwrap();
        assert!(
            edited.contains(&format!("final int value = {expression};")),
            "{edited}"
        );
    }
    // No constant, so nothing narrows it.
    let source = "interface S { int get(); }
class A { S f(int a) { return () -> { return a + 1; }; } }";
    let edited = extracted(Language::Java, source, "a + 1", &options("false"));
    let edited = edited.unwrap().unwrap();
    assert!(edited.contains(" int value = a + 1;"), "{edited}");
}

/// No statement stands in front of these alone, and an extracted variable of
/// type `int` would not convert to `byte`.
#[test]
fn a_java_constant_without_a_statement_of_its_own_is_not_extracted() {
    for member in [
        "void f() { byte[] a = {12 + 30}; }",
        "void f() { byte[] a = new byte[] {12 + 30}; }",
        "void f() { byte[][] a = {{12 + 30}}; }",
        "byte a = 12 + 30;",
        "byte[] a = {12 + 30};",
        "@B(12 + 30) void f() {}",
        "void f() { @B(12 + 30) int a; }",
    ] {
        let source = format!("@interface B {{ byte value(); }}\nclass A {{ {member} }}");
        assert_eq!(
            extracted(Language::Java, &source, "12 + 30", &[]),
            None,
            "{member}"
        );
    }
}
