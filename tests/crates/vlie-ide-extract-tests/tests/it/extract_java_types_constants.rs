// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `java.rs` and `java/constants.rs`: release-sensitive Java naming,
//! `Unrepresentable` fallback to `var`, JLS 5.2 narrowing conversions,
//! initializer blocks, field members, `assigns_late`, `is_narrowed_beside`,
//! expression-body lambdas, switch rules, ternary initializers, and captured
//! locals.

use vlie_core::Language;
use vlie_core::config_defaults::ExtractLocalOptions;
use vlie_ide_edit::code_action_api::CodeActionProvider;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::TestDb;

use crate::common::{
    apply_tx, compute_action, compute_action_with_options, db_with_java_lang_stubs, extract_first,
    last_range, range, set_java_version,
};

fn declared_in_class(class_source: &str, expression: &str, declare_final: bool) -> Option<String> {
    let options = [("declare_final".to_owned(), declare_final.to_string())];
    match extract_first(Language::Java, class_source, expression, &options)
        .unwrap_or_else(|| panic!("not offered:\n{class_source}"))
    {
        Ok(text) => Some(text),
        Err(TransactionError::InvalidOption { key, .. }) if key == "declare_final" => None,
        Err(err) => panic!("{class_source}: {err}"),
    }
}

#[track_caller]
fn assert_stays_constant(class_source: &str, expression: &str) {
    assert_eq!(
        declared_in_class(class_source, expression, false),
        None,
        "expected `{expression}` to require final in:\n{class_source}"
    );
    let edited = declared_in_class(class_source, expression, true)
        .unwrap_or_else(|| panic!("expected final extraction to succeed in:\n{class_source}"));
    assert!(edited.contains("final "), "{edited}");
}

#[track_caller]
fn assert_can_vary(class_source: &str, expression: &str) {
    let edited = declared_in_class(class_source, expression, false);
    assert!(
        edited.is_some(),
        "expected `{expression}` to allow non-final in:\n{class_source}"
    );
}

#[test]
fn java_valid_name_enforces_underscore_keyword_only_from_java_9() {
    let source = "class A { int f() { return 12 + 30; } }";

    // Java 8 allows `_` as an ordinary local variable name.
    let (mut db8, file8) = crate::common::single_java(source);
    set_java_version(&mut db8, file8, 8);
    let actions8 = ExtractLocal.offer_range(db8.db(), file8, range(source, "12 + 30"));
    let tx8 = compute_action_with_options(
        db8.db(),
        file8,
        &actions8[0].1,
        &[("name".to_owned(), "_".to_owned())],
    )
    .unwrap();
    let edited8 = apply_tx(source, &tx8);
    assert!(edited8.contains("final int _ = 12 + 30;"), "{edited8}");

    // Java 9+ rejects `_` as a local variable name.
    for release in [9, 17, 21] {
        let (mut db, file) = crate::common::single_java(source);
        set_java_version(&mut db, file, release);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        let err = compute_action_with_options(
            db.db(),
            file,
            &actions[0].1,
            &[("name".to_owned(), "_".to_owned())],
        );
        assert!(
            matches!(err, Err(TransactionError::InvalidOption { ref key, .. }) if key == "name"),
            "Java {release} should reject `_`: {err:?}"
        );
    }
}

#[test]
fn java_valid_name_accepts_contextual_keywords_and_rejects_reserved_words() {
    let source = "class A { int f() { return 12 + 30; } }";
    let (mut db, file) = crate::common::single_java(source);
    set_java_version(&mut db, file, 21);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));

    // Contextual keywords are valid ordinary local variable names in Java.
    for name in ["var", "yield", "record", "sealed", "permits", "when"] {
        let tx = compute_action_with_options(
            db.db(),
            file,
            &actions[0].1,
            &[("name".to_owned(), name.to_owned())],
        )
        .unwrap_or_else(|err| panic!("expected `{name}` to be accepted: {err:?}"));
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(&format!("final int {name} = 12 + 30;")),
            "{edited}"
        );
    }

    // Hard keywords, literals, and malformed identifiers are rejected.
    for invalid in [
        "", "class", "int", "return", "final", "switch", "enum", "assert", "true", "false", "null",
        "1abc", "a-b", "a.b",
    ] {
        let err = compute_action_with_options(
            db.db(),
            file,
            &actions[0].1,
            &[("name".to_owned(), invalid.to_owned())],
        );
        assert!(
            matches!(err, Err(TransactionError::InvalidOption { ref key, .. }) if key == "name"),
            "expected `{invalid}` to be rejected: {err:?}"
        );
    }
}

#[test]
fn java_unrepresentable_types_fall_back_to_var_when_enabled_and_supported() {
    // 1. Intersection type via LUB of two classes implementing two interfaces.
    let intersection_src = "interface I {}
interface J {}
class B implements I, J {}
class C implements I, J {}
class A {
    <T> T pick(T a, T b) { return a; }
    Object f() { return pick(new B(), new C()); }
}";
    for (release, use_var, expected) in [(8, true, false), (10, false, false), (10, true, true)] {
        let (mut db, file) = crate::common::single_java(intersection_src);
        set_java_version(&mut db, file, release);
        db.db_mut().set_extract_local_options(ExtractLocalOptions {
            use_var,
            ..Default::default()
        });
        let actions = ExtractLocal.offer_range(
            db.db(),
            file,
            range(intersection_src, "pick(new B(), new C())"),
        );
        assert_eq!(
            !actions.is_empty(),
            expected,
            "Intersection Java {release} use_var={use_var}"
        );
        if expected {
            let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
            let edited = apply_tx(intersection_src, &tx);
            assert!(edited.contains("final var "), "{edited}");
        }
    }

    // 2. Inaccessible package-private class returned by a public API in another package.
    let caller_inaccessible = "package q;
class Caller {
    Object f() { return p.Api.make(); }
}";
    for (release, use_var, expected) in [(8, true, false), (10, false, false), (10, true, true)] {
        let mut db = TestDb::new();
        db.add_java("package p; class Hidden {}");
        db.add_java("package p; public class Api { public static Hidden make() { return null; } }");
        let file = db.add_java(caller_inaccessible).0;
        db.seal_workspace();
        set_java_version(&mut db, file, release);
        db.db_mut().set_extract_local_options(ExtractLocalOptions {
            use_var,
            ..Default::default()
        });
        let actions =
            ExtractLocal.offer_range(db.db(), file, range(caller_inaccessible, "p.Api.make()"));
        assert_eq!(
            !actions.is_empty(),
            expected,
            "Inaccessible Java {release} use_var={use_var}"
        );
        if expected {
            let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
            let edited = apply_tx(caller_inaccessible, &tx);
            assert!(edited.contains("final var "), "{edited}");
        }
    }

    // 3. Shadowed default-package class (cannot be qualified because package is empty).
    let caller_shadowed = "class Caller {
    static class Foo {}
    Object f() { return Api.make(); }
}";
    for (release, use_var, expected) in [(8, true, false), (10, false, false), (10, true, true)] {
        let mut db = TestDb::new();
        db.add_java("public class Foo {}");
        db.add_java("public class Api { public static Foo make() { return null; } }");
        let file = db.add_java(caller_shadowed).0;
        db.seal_workspace();
        set_java_version(&mut db, file, release);
        db.db_mut().set_extract_local_options(ExtractLocalOptions {
            use_var,
            ..Default::default()
        });
        let actions = ExtractLocal.offer_range(db.db(), file, range(caller_shadowed, "Api.make()"));
        assert_eq!(
            !actions.is_empty(),
            expected,
            "Shadowed Java {release} use_var={use_var}"
        );
        if expected {
            let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
            let edited = apply_tx(caller_shadowed, &tx);
            assert!(edited.contains("final var "), "{edited}");
        }
    }

    // 4. OutOfScope type parameter shadowed by an inner method's type parameter `<T>`.
    let out_of_scope_src = "class Box<T> {
    T item;
    <T> Object f() { return item; }
}";
    for (release, use_var, expected) in [(8, true, false), (10, false, false), (10, true, true)] {
        let (mut db, file) = crate::common::single_java(out_of_scope_src);
        set_java_version(&mut db, file, release);
        db.db_mut().set_extract_local_options(ExtractLocalOptions {
            use_var,
            ..Default::default()
        });
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(out_of_scope_src, "item"));
        assert_eq!(
            !actions.is_empty(),
            expected,
            "OutOfScope Java {release} use_var={use_var}"
        );
        if expected {
            let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
            let edited = apply_tx(out_of_scope_src, &tx);
            assert!(edited.contains("final var "), "{edited}");
        }
    }
}

#[test]
fn java_narrowed_type_covers_all_primitive_and_boxed_narrowing_pairs() {
    for (source, expr, expected_decl) in [
        // Int -> Short
        (
            "class A { short f() { return 12 + 30; } }",
            "12 + 30",
            "final short value = 12 + 30;",
        ),
        // Int -> Char
        (
            "class A { char f() { return 65 + 1; } }",
            "65 + 1",
            "final char value = 65 + 1;",
        ),
        // Short -> Byte
        (
            "class A { byte f() { final short s = 12; return s; } }",
            "s",
            "final byte value = s;",
        ),
        // Short -> Char
        (
            "class A { char f() { final short s = 65; return s; } }",
            "s",
            "final char value = s;",
        ),
        // Char -> Byte
        (
            "class A { byte f() { final char c = 65; return c; } }",
            "c",
            "final byte value = c;",
        ),
        // Char -> Short
        (
            "class A { short f() { final char c = 65; return c; } }",
            "c",
            "final short value = c;",
        ),
        // Byte -> Char
        (
            "class A { char f() { final byte b = 65; return b; } }",
            "b",
            "final char value = b;",
        ),
        // Boxed Short
        (
            "class A { Short f() { Short x = 12 + 30; return x; } }",
            "12 + 30",
            "final short value = 12 + 30;",
        ),
        // Boxed Character
        (
            "class A { Character f() { Character x = 65 + 1; return x; } }",
            "65 + 1",
            "final char value = 65 + 1;",
        ),
    ] {
        let mut db = db_with_java_lang_stubs();
        let file = db.add_java(source).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, expr));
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
fn initializer_blocks_and_field_declarations_act_as_outer_constant_members() {
    // Instance initializer block assigning a blank final field under a constant condition.
    assert_stays_constant("class A { final int k; { if (true) k = 1; } }", "true");

    // Static initializer block assigning a static blank final field.
    assert_stays_constant(
        "class A { static final int k; static { if (true) k = 1; } }",
        "true",
    );

    // Narrowed constant operand inside an instance initializer block.
    assert_stays_constant("class A { byte b; { b = 12 + 30; } }", "12");

    // Field initializer containing an anonymous class with a narrowed return.
    assert_stays_constant(
        "class A { Object o = new Object() { byte g() { return 12 + 30; } }; }",
        "12",
    );

    // Field initializer containing an anonymous class whose local constant feeds a field.
    assert_stays_constant(
        "class A { Object o = new Object() { void m() { final int x = 1 + 2; new Object() { byte f = x; }; } }; }",
        "1 + 2",
    );
}

#[test]
fn assigns_late_protects_boolean_constants_in_and_or_and_ternary() {
    // `&&` with a late-assigned local.
    assert_stays_constant(
        "class A { static boolean flag; int f() { int k; if (false && flag) {} else { k = 1; } return k; } }",
        "false",
    );

    // Ternary `cond ? a : b` in an `if` condition with a late-assigned local.
    assert_stays_constant(
        "class A { static boolean flag; int f() { int k; if (true ? true : flag) k = 1; return k; } }",
        "true",
    );

    // Without any late-assigned local or field, `&&` boolean constant can vary.
    assert_can_vary(
        "class A { static boolean flag; int f() { int k = 0; if (false && flag) {} return k; } }",
        "false",
    );
}

#[test]
fn is_narrowed_beside_checks_short_char_boxed_types_and_range_fit() {
    // Primitive `short` beside `int` constant `x = 1 + 2`.
    assert_stays_constant(
        "class A { void f(boolean c, short s) { final int x = 1 + 2; short r = c ? s : x; } }",
        "1 + 2",
    );
    // Primitive `char` beside `int` constant `x = 65 + 1`.
    assert_stays_constant(
        "class A { void f(boolean c, char ch) { final int x = 65 + 1; char r = c ? ch : x; } }",
        "65 + 1",
    );
    // Boxed `Byte` beside `int` constant `x = 1 + 2`.
    assert_stays_constant(
        "class A { void f(boolean c, Byte b) { final int x = 1 + 2; int r = c ? b : x; } }",
        "1 + 2",
    );
    // Boxed `Short` beside `int` constant `x = 1 + 2`.
    assert_stays_constant(
        "class A { void f(boolean c, Short s) { final int x = 1 + 2; int r = c ? s : x; } }",
        "1 + 2",
    );
    // Boxed `Character` beside `int` constant `x = 65 + 1`.
    assert_stays_constant(
        "class A { void f(boolean c, Character ch) { final int x = 65 + 1; int r = c ? ch : x; } }",
        "65 + 1",
    );
    // Out-of-range int (`200`) does NOT fit in `byte`, so JLS 15.25 does not narrow it.
    assert_can_vary(
        "class A { void f(boolean c, byte b) { final int x = 100 + 100; int r = c ? b : x; } }",
        "100 + 100",
    );
}

#[test]
fn lambda_expression_and_block_bodies_keep_narrowable_constants_only() {
    // Expression-body lambda `() -> x` returning `byte` forces `x`'s initializer constant.
    assert_stays_constant(
        "interface S { byte get(); } class A { S f() { final int x = 12 + 30; return () -> x; } }",
        "12 + 30",
    );
    // Block-body lambdas returning `short`, `char`, and `byte` keep their constants.
    assert_stays_constant(
        "interface S { short get(); } class A { S f() { return () -> { return 12 + 30; }; } }",
        "12 + 30",
    );
    assert_stays_constant(
        "interface S { char get(); } class A { S f() { return () -> { return 65 + 1; }; } }",
        "65 + 1",
    );
    assert_stays_constant(
        "interface S { byte get(); } class A { S f() { return () -> { return 12 + 30; }; } }",
        "12 + 30",
    );
    // Block-body lambdas returning `long` or `String` are not narrowed, so they can vary.
    assert_can_vary(
        "interface S { long get(); } class A { S f() { return () -> { return 12L + 30L; }; } }",
        "12L + 30L",
    );
    assert_can_vary(
        "interface S { String get(); } class A { S f() { return () -> { return \"a\" + \"b\"; }; } }",
        "\"a\" + \"b\"",
    );
}

#[test]
fn switch_rule_and_ternary_initializer_and_captured_path_propagate_constants() {
    // `SWITCH_RULE` (`case x -> ...`) requires `x`'s initializer to stay constant.
    assert_stays_constant(
        "class A { int f(int a) { final int x = 1 + 2; return switch (a) { case x -> 1; default -> 2; }; } }",
        "1 + 2",
    );

    // `Expr::If` ternary inside a `final` local initializer used in a narrowed context.
    assert_stays_constant(
        "class A { byte f() { final int x = true ? 1 : 2; return x; } }",
        "true",
    );

    // `Expr::Path` referencing a captured outer local vs a static field.
    assert_stays_constant(
        "class A { void f() { final int x = 1 + 2; new Object() { byte g() { return x; } }; } }",
        "1 + 2",
    );
    assert_can_vary(
        "class A { static final int K = 1 + 2; int f() { final int x = K + 1; return x; } }",
        "K + 1",
    );
}

#[test]
fn java_occurrences_with_different_narrowed_types_are_not_grouped_together() {
    let mixed = "class A { void f() { byte b = 12; int i = 12; } }";
    let (db, file) = crate::common::single_java(mixed);
    for selected in [range(mixed, "12"), last_range(mixed, "12")] {
        let actions = ExtractLocal.offer_range(db.db(), file, selected);
        assert_eq!(
            actions.len(),
            1,
            "byte and int occurrences must not be grouped: {actions:?}"
        );
    }

    let same_narrowed = "class A { void f() { byte b = 12; byte c = 12; } }";
    let (db_same, file_same) = crate::common::single_java(same_narrowed);
    let actions_same =
        ExtractLocal.offer_range(db_same.db(), file_same, range(same_narrowed, "12"));
    assert_eq!(
        actions_same.len(),
        2,
        "two byte occurrences should offer replace-all: {actions_same:?}"
    );
    let all = actions_same
        .iter()
        .find(|(title, _)| title.contains("replace all"))
        .unwrap();
    let tx = compute_action(db_same.db(), file_same, &all.1).unwrap();
    let edited = apply_tx(same_narrowed, &tx);
    assert!(edited.contains("final byte value = 12;"), "{edited}");
    assert_eq!(edited.matches("12").count(), 1, "{edited}");
}
