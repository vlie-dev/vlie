// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for automatic name derivation, keyword/scope collision avoidance,
//! statement insertion layout, and bug-fix regressions for Kotlin naming and
//! offset-0 script import merging.

use vlie_core::Language;
use vlie_ide_edit::code_action_api::CodeActionProvider;
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::TestDb;

use crate::common::{apply_tx, compute_action, last_range, range, set_java_version};

#[test]
fn kotlin_auto_name_for_keyword_getters_produces_plain_suffixed_identifiers() {
    for (getter, expected_var) in [
        ("getClass", "class2"),
        ("getObject", "object2"),
        ("getIn", "in2"),
        ("getWhen", "when2"),
        ("getFun", "fun2"),
    ] {
        let source = format!(
            "class Box {{ fun {getter}(): Int = 1 }}\nfun f(x: Box): Int {{\n    return x.{getter}()\n}}"
        );
        let (db, file) = crate::common::single_kotlin(&source);
        let call = format!("x.{getter}()");
        let actions = ExtractLocal.offer_range(db.db(), file, range(&source, &call));
        assert_eq!(actions.len(), 1, "{getter}: {actions:?}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(&source, &tx);
        assert!(
            edited.contains(&format!("val {expected_var} = {call}")),
            "expected plain `{expected_var}`, got:\n{edited}"
        );
        assert!(
            edited.contains(&format!("return {expected_var}")),
            "expected plain reference `{expected_var}`, got:\n{edited}"
        );
        assert!(
            !edited.contains('`'),
            "auto-generated name must not be backticked:\n{edited}"
        );
    }
}

#[test]
fn kotlin_auto_name_for_unqualified_keyword_getters_produces_plain_identifiers() {
    for (getter, expected_var) in [
        ("getObject", "object2"),
        ("getIn", "in2"),
        ("getClass", "class2"),
    ] {
        let source = format!("fun {getter}(): Int = 1\nfun f(): Int {{\n    return {getter}()\n}}");
        let (db, file) = crate::common::single_kotlin(&source);
        let call = format!("{getter}()");
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(&source, &call));
        assert_eq!(actions.len(), 1, "{getter}: {actions:?}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(&source, &tx);
        assert!(
            edited.contains(&format!("val {expected_var} = {call}")),
            "expected plain `{expected_var}`, got:\n{edited}"
        );
        assert!(!edited.contains('`'), "{edited}");
    }
}

#[test]
fn kotlin_script_offset_zero_merges_import_and_declaration_without_overlap() {
    for source in [
        "consume(make())\nfun consume(h: p.Helper) {}\nfun <T> make(): T = throw RuntimeException()",
        "    consume(make())\nfun consume(h: p.Helper) {}\nfun <T> make(): T = throw RuntimeException()",
        "\nconsume(make())\nfun consume(h: p.Helper) {}\nfun <T> make(): T = throw RuntimeException()",
    ] {
        let mut db = TestDb::new();
        db.add_java("package p; public class Helper {}");
        let file = db.add_file_lang(source, Language::KotlinScript).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "make()"));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(edited.starts_with("import p.Helper"), "{edited}");
        assert!(edited.contains("val make2: Helper = make()"), "{edited}");
        assert!(edited.contains("consume(make2)"), "{edited}");
        assert!(
            edited.find("import p.Helper").unwrap() < edited.find("val make2: Helper").unwrap(),
            "import must precede declaration:\n{edited}"
        );
    }
}

#[test]
fn kotlin_dot_and_safe_call_selectors_unwrap_getter_names() {
    for (source, call, expected_var) in [
        (
            "class A { fun getFoo(): Int = 1 }\nfun f(a: A?): Int { return a?.getFoo() ?: 0 }",
            "a?.getFoo()",
            "foo",
        ),
        (
            "class A { fun getBar(): Int = 1 }\nfun f(a: A): Int { return a.getBar() }",
            "a.getBar()",
            "bar",
        ),
        (
            "class A { fun computeTotal(): Int = 1 }\nfun f(a: A?): Int { return a?.computeTotal() ?: 0 }",
            "a?.computeTotal()",
            "computeTotal2",
        ),
        (
            "class A { fun getURL(): Int = 1 }\nfun f(a: A): Int { return a.getURL() }",
            "a.getURL()",
            "uRL",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, call));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(&format!("val {expected_var} = {call}")),
            "expected `{expected_var}` in:\n{edited}"
        );
    }
}

#[test]
fn get_prefix_is_not_stripped_unless_followed_by_uppercase() {
    for (language, source, call, expected_name) in [
        (
            Language::Java,
            "class A { int getfoo() { return 1; } int f() { return getfoo(); } }",
            "getfoo()",
            "getfoo2",
        ),
        (
            Language::Java,
            "class A { int get1() { return 1; } int f() { return get1(); } }",
            "get1()",
            "get12",
        ),
        (
            Language::Java,
            "class A { int get() { return 1; } int f() { return get(); } }",
            "get()",
            "get2",
        ),
        (
            Language::Kotlin,
            "fun getfoo(): Int = 1\nfun f(): Int { return getfoo() }",
            "getfoo()",
            "getfoo2",
        ),
        (
            Language::Kotlin,
            "fun get1(): Int = 1\nfun f(): Int { return get1() }",
            "get1()",
            "get12",
        ),
        (
            Language::Kotlin,
            "fun get(): Int = 1\nfun f(): Int { return get() }",
            "get()",
            "get2",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, call));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(
            edited.contains(&format!("{expected_name} = {call}")),
            "expected `{expected_name}` in:\n{edited}"
        );
    }
}

#[test]
fn java_auto_name_handles_keyword_underscore_and_fallback_to_value() {
    // getClass() -> "class" is a keyword -> "class2"
    let class_src = "class A { int getClass() { return 1; } int f() { return getClass(); } }";
    let (db, file) = crate::common::single_java(class_src);
    let actions = ExtractLocal.offer_range(db.db(), file, last_range(class_src, "getClass()"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(class_src, &tx);
    assert!(
        edited.contains("final int class2 = getClass();"),
        "{edited}"
    );

    // `_()` on Java 9+ -> "_" is invalid, "_2" is valid -> "_2"
    let under_src = "class A { int get_() { return 1; } int f() { return get_(); } }";
    let (mut db, file) = crate::common::single_java(under_src);
    set_java_version(&mut db, file, 21);
    let actions = ExtractLocal.offer_range(db.db(), file, last_range(under_src, "get_()"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(under_src, &tx);
    assert!(edited.contains("final int get_2 = get_();"), "{edited}");

    // Directly calling `_()` on Java 8 vs Java 9+
    let bare_under = "class A { int _() { return 1; } int f() { return _(); } }";
    let (mut db, file) = crate::common::single_java(bare_under);
    set_java_version(&mut db, file, 21);
    let actions = ExtractLocal.offer_range(db.db(), file, last_range(bare_under, "_()"));
    assert_eq!(actions.len(), 1);
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(bare_under, &tx);
    assert!(edited.contains("final int _2 = _();"), "{edited}");

    // Backticked Kotlin method whose stripped name starts with a digit or space
    // so neither `base` nor `base2` is a plain Kotlin identifier -> falls back to `value`.
    let kt_invalid = "fun `123`(): Int = 1\nfun f(): Int { return `123`() }";
    let (db, file) = crate::common::single_kotlin(kt_invalid);
    let actions = ExtractLocal.offer_range(db.db(), file, last_range(kt_invalid, "`123`()"));
    assert_eq!(actions.len(), 1);
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(kt_invalid, &tx);
    assert!(edited.contains("val value = `123`()"), "{edited}");

    let kt_spaced = "fun `my getter`(): Int = 1\nfun f(): Int { return `my getter`() }";
    let (db, file) = crate::common::single_kotlin(kt_spaced);
    let actions = ExtractLocal.offer_range(db.db(), file, last_range(kt_spaced, "`my getter`()"));
    assert_eq!(actions.len(), 1);
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(kt_spaced, &tx);
    assert!(edited.contains("val value = `my getter`()"), "{edited}");
}

#[test]
fn auto_name_avoids_inherited_and_statically_imported_fields() {
    // Inherited field `value` from superclass `Base` (not mentioned as a token in `Sub`).
    let mut db = TestDb::new();
    db.add_java("class Base { protected int value = 10; }");
    let sub = "class Sub extends Base { int f() { return (12 + 30) + value; } }";
    let file = db.add_java(sub).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(sub, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(sub, &tx);
    assert!(edited.contains("final int value2 = 12 + 30;"), "{edited}");

    // Statically imported field `value` via on-demand static import.
    let mut db = TestDb::new();
    db.add_java("package p; public class Consts { public static final int value = 10; }");
    let caller =
        "import static p.Consts.*;\nclass Caller { int f() { return (12 + 30) + value; } }";
    let file = db.add_java(caller).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(caller, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(caller, &tx);
    assert!(edited.contains("final int value2 = 12 + 30;"), "{edited}");
}

#[test]
fn auto_name_increments_past_multiple_occupied_suffixes() {
    let source = "class A { int f(int value, int value2, int value3) { return 12 + 30 + value + value2 + value3; } }";
    let (db, file) = crate::common::single_java(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(source, &tx);
    assert!(edited.contains("final int value4 = 12 + 30;"), "{edited}");
    assert!(
        edited.contains("return value4 + value + value2 + value3;"),
        "{edited}"
    );
}

#[test]
fn auto_name_derives_from_applied_type_name_when_not_a_call() {
    let mut db = TestDb::new();
    db.add_java("class Widget {}");
    let source = "class A { Widget f(Widget w) { return (w); } }";
    let file = db.add_java(source).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "(w)"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(source, &tx);
    assert!(edited.contains("final Widget widget = (w);"), "{edited}");
    assert!(edited.contains("return widget;"), "{edited}");
}

#[test]
fn inline_statement_insertion_after_comment_or_opening_brace_preserves_prefix() {
    let after_comment = "class A {\n    int f() {\n        /* c */ return 12 + 30;\n    }\n}";
    let (db, file) = crate::common::single_java(after_comment);
    let actions = ExtractLocal.offer_range(db.db(), file, range(after_comment, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(after_comment, &tx);
    assert!(
        edited.contains("/* c */ final int value = 12 + 30;\n        return value;"),
        "{edited}"
    );

    let after_brace = "class A { int f() { return 12 + 30; } }";
    let (db, file) = crate::common::single_java(after_brace);
    let actions = ExtractLocal.offer_range(db.db(), file, range(after_brace, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(after_brace, &tx);
    assert!(
        edited.contains("{ final int value = 12 + 30;\nreturn value; }"),
        "{edited}"
    );

    let kt_after_comment = "fun f(): Int {\n    /* c */ return 12 + 30\n}";
    let (db, file) = crate::common::single_kotlin(kt_after_comment);
    let actions = ExtractLocal.offer_range(db.db(), file, range(kt_after_comment, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(kt_after_comment, &tx);
    assert!(
        edited.contains("/* c */ val int = 12 + 30\n    return int"),
        "{edited}"
    );
}

#[test]
fn crlf_line_endings_are_preserved_in_kotlin_extraction() {
    let source = "fun f(): Int {\r\n    return 12 + 30\r\n}";
    let (db, file) = crate::common::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(source, &tx);
    assert_eq!(
        edited,
        "fun f(): Int {\r\n    val int = 12 + 30\r\n    return int\r\n}"
    );
}

#[test]
fn java_qualified_and_this_method_calls_derive_getter_and_method_names() {
    for (source, call, expected_decl) in [
        (
            "class B { int getTotal() { return 1; } }\nclass A { int f(B obj) { return obj.getTotal(); } }",
            "obj.getTotal()",
            "final int total = obj.getTotal();",
        ),
        (
            "class B { static int getCount() { return 1; } }\nclass A { int f() { return B.getCount(); } }",
            "B.getCount()",
            "final int count = B.getCount();",
        ),
        (
            "class A { int getScore() { return 1; } int f() { return this.getScore(); } }",
            "this.getScore()",
            "final int score = this.getScore();",
        ),
        (
            "class B { int computeSum() { return 1; } }\nclass A { int f(B obj) { return obj.computeSum(); } }",
            "obj.computeSum()",
            "final int computeSum2 = obj.computeSum();",
        ),
    ] {
        let (db, file) = crate::common::single_java(source);
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, call));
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
fn import_insertion_preserves_existing_package_and_imports_in_java_and_kotlin() {
    // Java file with package and existing import
    let mut java_db = TestDb::new();
    java_db.add_java("package p; public class Helper {}");
    java_db.add_java("package p; public class Other {}");
    java_db.add_java(
        "package p; public class Factory { public static Helper make() { return null; } }",
    );
    let java_src = "package q;\n\nimport p.Other;\n\nclass A {\n    Other o;\n    Object f() {\n        return p.Factory.make();\n    }\n}";
    let java_file = java_db.add_java(java_src).0;
    java_db.seal_workspace();
    let actions =
        ExtractLocal.offer_range(java_db.db(), java_file, range(java_src, "p.Factory.make()"));
    assert_eq!(actions.len(), 1);
    let tx = compute_action(java_db.db(), java_file, &actions[0].1).unwrap();
    let edited = apply_tx(java_src, &tx);
    assert!(edited.contains("package q;"), "{edited}");
    assert!(edited.contains("import p.Helper;"), "{edited}");
    assert!(edited.contains("import p.Other;"), "{edited}");
    assert!(
        edited.contains("final Helper make2 = p.Factory.make();"),
        "{edited}"
    );
    assert!(
        edited.find("package q;").unwrap() < edited.find("import p.Helper;").unwrap(),
        "{edited}"
    );

    // Kotlin file with package and existing import
    let mut kt_db = TestDb::new();
    kt_db.add_java("package p; public class Helper {}");
    kt_db.add_java("package p; public class Other {}");
    let kt_src = "package q\n\nimport p.Other\n\nfun <T> make(): T = throw RuntimeException()\nfun f(o: Other): p.Helper {\n    return (make())\n}";
    let kt_file = kt_db.add_kotlin(kt_src).0;
    kt_db.seal_workspace();
    let actions = ExtractLocal.offer_range(kt_db.db(), kt_file, range(kt_src, "(make())"));
    assert_eq!(actions.len(), 1);
    let tx = compute_action(kt_db.db(), kt_file, &actions[0].1).unwrap();
    let edited = apply_tx(kt_src, &tx);
    assert!(edited.contains("package q"), "{edited}");
    assert!(edited.contains("import p.Helper"), "{edited}");
    assert!(edited.contains("import p.Other"), "{edited}");
    assert!(edited.contains(": Helper = (make())"), "{edited}");
}

#[test]
fn declare_final_option_overrides_config_in_both_directions() {
    let source = "class A {\n    int f() {\n        return 12 + 30;\n    }\n}";
    let (mut db, file) = crate::common::single_java(source);
    db.db_mut()
        .set_extract_local_options(vlie_core::config_defaults::ExtractLocalOptions {
            declare_final: false,
            ..Default::default()
        });
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
    assert_eq!(actions.len(), 1);

    // Config false without override -> non-final.
    let tx_default = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited_default = apply_tx(source, &tx_default);
    assert!(
        edited_default.contains("int value = 12 + 30;"),
        "{edited_default}"
    );
    assert!(
        !edited_default.contains("final int value"),
        "{edited_default}"
    );

    // Config false overridden with declare_final=true -> final.
    let tx_forced = crate::common::compute_action_with_options(
        db.db(),
        file,
        &actions[0].1,
        &[("declare_final".to_owned(), "true".to_owned())],
    )
    .unwrap();
    let edited_forced = apply_tx(source, &tx_forced);
    assert!(
        edited_forced.contains("final int value = 12 + 30;"),
        "{edited_forced}"
    );
}

#[test]
fn nested_block_indentation_respects_format_options_in_kotlin() {
    let source = "fun f(c: Boolean): Int {\n  if (c) {\n    return 12+30\n  }\n  return 0\n}";
    let (db, file) = crate::common::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12+30"));
    let options = vlie_ide_edit::formatting::FormatOptions::new(
        vlie_ide_edit::formatting::IndentStyle::Tabs,
        4,
        120,
    );
    let tx = vlie_ide_edit::code_action_api::compute_refactoring_with_options(
        crate::common::PROVIDERS,
        db.db(),
        file,
        &actions[0].1,
        &options,
        &[],
    )
    .unwrap();
    let edited = apply_tx(source, &tx);
    assert!(
        edited.contains("\n\t\tval int = 12 + 30\n    return int"),
        "{edited}"
    );
}
