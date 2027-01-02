// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `kotlin.rs`: Kotlin identifier validation and escaping, widened
//! integer and unsigned contextual types, nullable contextual integers,
//! unary numeric constants, anonymous functions, callable references, and
//! unrepresentable contextual types.

use vlie_ide_edit::code_action_api::CodeActionProvider;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::TestDb;

use crate::common::{apply_tx, compute_action, compute_action_with_options, range};

#[test]
fn kotlin_valid_name_rejects_empty_backticks_and_disallowed_jvm_chars() {
    let source = "fun f(): Int {\n    return 12 + 30\n}";
    let (db, file) = crate::common::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    assert_eq!(actions.len(), 1);

    for invalid in [
        "", "`foo`", "foo`bar", "a.b", "a;b", "a:b", "a\\b", "a/b", "a[0]", "a]b", "a<b", "a>b",
        "a\nb", "a\rb",
    ] {
        let err = compute_action_with_options(
            db.db(),
            file,
            &actions[0].1,
            &[("name".to_owned(), invalid.to_owned())],
        );
        assert!(
            matches!(err, Err(TransactionError::InvalidOption { ref key, .. }) if key == "name"),
            "Kotlin should reject `{invalid:?}`: {err:?}"
        );
    }
}

#[test]
fn kotlin_explicit_keyword_or_spaced_name_is_escaped_with_backticks() {
    let source = "fun f(): Int {\n    return 12 + 30\n}";
    let (db, file) = crate::common::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    assert_eq!(actions.len(), 1);

    for (raw_name, expected_decl, expected_ref) in [
        ("class", "val `class` = 12 + 30", "return `class`"),
        ("object", "val `object` = 12 + 30", "return `object`"),
        ("in", "val `in` = 12 + 30", "return `in`"),
        ("_", "val `_` = 12 + 30", "return `_`"),
        ("my value", "val `my value` = 12 + 30", "return `my value`"),
    ] {
        let tx = compute_action_with_options(
            db.db(),
            file,
            &actions[0].1,
            &[("name".to_owned(), raw_name.to_owned())],
        )
        .unwrap_or_else(|err| panic!("expected `{raw_name}` to succeed: {err:?}"));
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(expected_decl),
            "for `{raw_name}`, expected `{expected_decl}` in:\n{edited}"
        );
        assert!(
            edited.contains(expected_ref),
            "for `{raw_name}`, expected `{expected_ref}` in:\n{edited}"
        );
    }
}

#[test]
fn kotlin_widened_type_preserves_byte_short_and_unsigned_contextual_types() {
    for (source, expr, expected_decl) in [
        ("fun f(): Byte { return 1 }", "1", "val byte: Byte = 1"),
        ("fun f(): Short { return 2 }", "2", "val short: Short = 2"),
        (
            "fun f(): Long { return 1 + 2 }",
            "1 + 2",
            "val long: Long = 1 + 2",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, expr));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(expected_decl),
            "expected `{expected_decl}` in:\n{edited}"
        );
    }
}

#[test]
fn kotlin_nullable_contextual_integer_preserves_expected_type() {
    for (source, expr, expected_type) in [
        ("fun f(): Long? { return 1 + 2 }", "1 + 2", ": Long"),
        ("fun f(): Long? { return 1 + 2 }", "1", ": Long"),
        ("fun f(): Byte? { return 1 }", "1", ": Byte"),
        ("fun f(): Short? { return 1 }", "1", ": Short"),
        (
            "fun f(c: Boolean): Byte? { return if (c) 1 else null }",
            "if (c) 1 else null",
            ": Byte?",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, expr));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(expected_type),
            "expected `{expected_type}` in:\n{edited}"
        );
    }
}

#[test]
fn kotlin_unary_numeric_constants_emit_contextual_type_annotation() {
    for (source, expr, expected_decl) in [
        ("fun f(): Long { return -1 }", "-1", "val long: Long = -1"),
        ("fun f(): Byte { return -1 }", "-1", "val byte: Byte = -1"),
        (
            "fun f(): Short { return -1 }",
            "-1",
            "val short: Short = -1",
        ),
        (
            "fun take(n: Long) {}\nfun f() { take(-42) }",
            "-42",
            "val long: Long = -42",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, expr));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(expected_decl),
            "expected `{expected_decl}` in:\n{edited}"
        );
    }
}

#[test]
fn kotlin_anonymous_function_and_parenthesized_callable_ref_emit_contextual_type() {
    let anon_fun = "fun f(): (Int) -> Int {\n    return (fun(x: Int): Int = x + 1)\n}";
    let (db, file) = crate::common::single_kotlin(anon_fun);
    let actions =
        ExtractLocal.offer_range(db.db(), file, range(anon_fun, "(fun(x: Int): Int = x + 1)"));
    assert_eq!(actions.len(), 1, "{anon_fun}");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(anon_fun, &tx);
    assert!(
        edited.contains(": (Int) -> Int = (fun(x: Int): Int = x + 1)"),
        "{edited}"
    );

    let callable_ref =
        "fun inc(x: Int): Int = x + 1\nfun f(): (Int) -> Int {\n    return (::inc)\n}";
    let (db, file) = crate::common::single_kotlin(callable_ref);
    let actions = ExtractLocal.offer_range(db.db(), file, range(callable_ref, "(::inc)"));
    assert_eq!(actions.len(), 1, "{callable_ref}");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(callable_ref, &tx);
    assert!(edited.contains(": (Int) -> Int = (::inc)"), "{edited}");
}

#[test]
fn kotlin_unrepresentable_contextual_type_is_refused() {
    // Generic call `id(...)` has `infers_type_arguments == true`, so Kotlin
    // must emit an explicit type annotation; an anonymous object type is
    // unrepresentable, so `kotlin::declaration` returns `None`.
    let source = "fun <T> id(x: T): T = x\nfun f(): Any {\n    return id(object { val a = 1 })\n}";
    let (db, file) = crate::common::single_kotlin(source);
    let actions =
        ExtractLocal.offer_range(db.db(), file, range(source, "id(object { val a = 1 })"));
    assert!(
        actions.is_empty(),
        "unrepresentable contextual Kotlin type should be refused: {actions:?}"
    );
}

#[test]
fn kotlin_non_contextual_expressions_omit_redundant_type_annotations() {
    for (source, expr, expected_decl) in [
        (
            "fun f(): Int { return 12 + 30 }",
            "12 + 30",
            "val int = 12 + 30",
        ),
        (
            "fun f(): Double { return 1.5 + 2.5 }",
            "1.5 + 2.5",
            "val double = 1.5 + 2.5",
        ),
        (
            "fun f(): Boolean { return true && false }",
            "true && false",
            "val boolean = true && false",
        ),
        ("fun f(): Char { return 'a' }", "'a'", "val char = 'a'"),
        (
            "class Item\nfun make(): Item = Item()\nfun f(): Item { return make() }",
            "make()",
            "val make2 = make()",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions =
            ExtractLocal.offer_range(db.db(), file, crate::common::last_range(source, expr));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(expected_decl),
            "expected `{expected_decl}` in:\n{edited}"
        );
    }
}

#[test]
fn kotlin_nested_parenthesized_arithmetic_widens_inner_literal_operand() {
    let source = "fun f(): Long { return ((1 + (2 + 3))) }";
    let (db, file) = crate::common::single_kotlin(source);
    for expr in ["2", "2 + 3", "1"] {
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, expr));
        assert_eq!(actions.len(), 1, "{expr}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(&format!(": Long = {expr}")),
            "expected Long widening for `{expr}`:\n{edited}"
        );
    }
}

#[test]
fn kotlin_branches_with_byte_and_short_contextual_types_preserve_type() {
    for (source, expr, expected_decl) in [
        (
            "fun f(c: Boolean): Byte { return if (c) 1 else 2 }",
            "if (c) 1 else 2",
            "val byte: Byte = if (c) 1 else 2",
        ),
        (
            "fun f(c: Boolean): Short { return when (c) { true -> 1; else -> 2 } }",
            "when (c) { true -> 1; else -> 2 }",
            "val short: Short = when (c)",
        ),
        (
            "fun f(c: Boolean): Short? { return if (c) 1 else null }",
            "if (c) 1 else null",
            "val short: Short? = if (c) 1 else null",
        ),
        (
            "fun take(b: Byte) {}\nfun f() { take(-1) }",
            "-1",
            "val byte: Byte = -1",
        ),
        (
            "fun take(s: Short) {}\nfun f() { take(+7) }",
            "+7",
            "val short: Short = +7",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, expr));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(expected_decl),
            "expected `{expected_decl}` in:\n{edited}"
        );
    }
}

#[test]
fn kotlin_generic_call_with_cross_package_type_argument_imports_argument_type() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Widget {}");
    let source = "class Box<T>(val item: T?)\nfun <T> wrap(): Box<T> = Box(null)\nfun f(): Box<p.Widget> {\n    return wrap<p.Widget>()\n}";
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "wrap<p.Widget>()"));
    assert_eq!(actions.len(), 1, "{actions:?}");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(source, &tx);
    assert!(edited.starts_with("import p.Widget"), "{edited}");
    assert!(
        edited.contains("val widget: Box<Widget> = wrap<p.Widget>()"),
        "{edited}"
    );
    assert!(edited.contains("return widget"), "{edited}");
}

#[test]
fn kotlin_script_contextual_numeric_property_preserves_expected_type() {
    let mut db = TestDb::new();
    let source = "val total: Long = 1 + 2";
    let file = db
        .add_file_lang(source, vlie_core::Language::KotlinScript)
        .0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "1 + 2"));
    assert_eq!(actions.len(), 1, "{actions:?}");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(source, &tx);
    assert!(edited.contains("val long: Long = 1 + 2"), "{edited}");
    assert!(edited.contains("val total: Long = long"), "{edited}");
}

#[test]
fn kotlin_explicit_keyword_name_still_checks_scope_conflicts() {
    let source = "fun f(): Int {\n    val `class` = 1\n    return 12 + 30 + `class`\n}";
    let (db, file) = crate::common::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    assert_eq!(actions.len(), 1);
    let err = compute_action_with_options(
        db.db(),
        file,
        &actions[0].1,
        &[("name".to_owned(), "class".to_owned())],
    );
    assert!(
        matches!(err, Err(TransactionError::InvalidOption { ref key, .. }) if key == "name"),
        "expected conflict with existing backticked `class`: {err:?}"
    );
}
