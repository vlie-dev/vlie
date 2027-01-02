// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::Language;
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionProvider, compute_refactoring_with_options,
};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;

const PROVIDERS: &[&dyn CodeActionProvider] = &[&ExtractLocal];

fn compute_code_action(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_code_action_with_options(db, file, data, options, &[])
}

fn compute_code_action_with_options(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
    refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError> {
    compute_refactoring_with_options(PROVIDERS, db, file, data, options, refactor_options)
}

#[path = "extract_local/constants.rs"]
mod constants;
#[path = "extract_local/movement.rs"]
mod movement;

fn range(text: &str, expression: &str) -> TextRange {
    TextRange::at(
        (text.find(expression).unwrap() as u32).into(),
        rowan::TextSize::of(expression),
    )
}

#[test]
fn extracts_before_statement_and_avoids_existing_name() {
    for (language, text, expected) in [
        (
            Language::Java,
            "class A { int f(int value) {\n    return 12 + 30;\n} }",
            "class A { int f(int value) {\n        final int value2 = 12 + 30;\n    return value2;\n} }",
        ),
        (
            Language::Kotlin,
            "fun f(int: Int): Int {\n    return 12 + 30\n}",
            "fun f(int: Int): Int {\n    val int2 = 12 + 30\n    return int2\n}",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(text, "12 + 30"));
        let action = &actions[0].1;
        let tx = compute_code_action(db.db(), file, action, &FormatOptions::default()).unwrap();
        assert_eq!(
            vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
            expected
        );
        db.set_file_text(file, &text.replace("12 + 30", "12 + 31"));
        assert_eq!(
            compute_code_action(db.db(), file, action, &FormatOptions::default()),
            Err(TransactionError::StaleContent(file.file_id(db.db())))
        );
    }
}

#[test]
fn replaces_repeated_literal_arithmetic_in_one_block() {
    for (language, text) in [
        (
            Language::Java,
            "class A { int f() { int x = 12 + 30; return 12 + 30; } }",
        ),
        (
            Language::Kotlin,
            "fun f(): Int {\n val x = 12 + 30\n return 12 + 30\n}",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(text, "12 + 30"));
        let all = actions
            .iter()
            .find(|(title, _)| title.contains("replace all"))
            .unwrap();
        let tx = compute_code_action(db.db(), file, &all.1, &FormatOptions::default()).unwrap();
        let edited = vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits);
        assert_eq!(edited.matches("12 + 30").count(), 1, "{edited}");
    }
}

#[test]
fn refuses_incomplete_conditional_or_assignment_target() {
    for (language, text, expr) in [
        (
            Language::Java,
            "class A { int f() { return 12 + 30; } }",
            "12 +",
        ),
        (
            Language::Java,
            "class A { void f(int x) { x = 2; } }",
            "x =",
        ),
        (
            Language::Java,
            "class A { boolean f(boolean x) { return x && 12 > 30; } }",
            "12 > 30",
        ),
        (Language::Java, "class A { int n = 12 + 30; }", "12 + 30"),
        (Language::Kotlin, "fun f(): Int = 12 + 30", "12 + 30"),
        (Language::Kotlin, "fun f(): Int { return 12 + 30 }", "12 +"),
        (
            Language::Java,
            "class A { A(int n) {} A() { this(12 + 30); } }",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "class A(n: Int) { constructor(): this(12 + 30) }",
            "12 + 30",
        ),
        (
            Language::Java,
            "@interface A { int value(); } @A(12 + 30) class B {}",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "annotation class A(val x: Int) @A(12 + 30) class B",
            "12 + 30",
        ),
        (
            Language::Java,
            "class A { int f(int n) { switch (n) { case 12 + 30: return 1; default: return 2; } } }",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int): Int { return when (n) { 12 + 30 -> 1; else -> 2 } }",
            "12 + 30",
        ),
        (
            Language::Java,
            "class A { void f(int n) { while (n < 12 + 30) { n++; } } }",
            "n < 12 + 30",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int) { while (n < 12 + 30) {} }",
            "n < 12 + 30",
        ),
        (
            Language::Java,
            "class A { int f(boolean b) { return b ? 12 + 30 : 0; } }",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "fun f(b: Boolean): Int { return if (b) 12 + 30 else 0 }",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "fun f(b: Boolean): Boolean { return b && 12 > 30 }",
            "12 > 30",
        ),
        (Language::Kotlin, "class A { val n = 12 + 30 }", "12 + 30"),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, range(text, expr))
                .is_empty(),
            "{text}"
        );
    }
}

#[test]
fn a_getter_supplies_the_name_and_settings_control_final() {
    let source = "class A { int getFoo() { return 1; } int f(int foo) { return getFoo(); } }";
    let (mut db, file) = TestDb::single_java(source);
    db.db_mut()
        .set_extract_local_options(vlie_core::config_defaults::ExtractLocalOptions {
            declare_final: false,
            ..Default::default()
        });
    let selected = source.rfind("getFoo()").unwrap();
    let actions = ExtractLocal.offer_range(
        db.db(),
        file,
        TextRange::at((selected as u32).into(), rowan::TextSize::of("getFoo()")),
    );
    let tx = compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
    let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
    assert!(edited.contains("int foo2 = getFoo();"), "{edited}");
    assert!(!edited.contains("final int foo2"), "{edited}");
    assert!(edited.contains("return foo2;"), "{edited}");
}

#[test]
fn local_read_occurrences_are_separated_by_writes() {
    for (language, before, after) in [
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; return n + 1; } }",
            "class A { int f(int n) { int x = n + 1; n++; return n + 1; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int): Int {\n var n = p\n val x = n + 1\n return n + 1\n}",
            "fun f(p: Int): Int {\n var n = p\n val x = n + 1\n n++\n return n + 1\n}",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(before, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(before, "n + 1"));
        assert_eq!(actions.len(), 2, "{before}");
        db.set_file_text(file, after);
        let actions = ExtractLocal.offer_range(db.db(), file, range(after, "n + 1"));
        assert_eq!(actions.len(), 1, "{after}");
    }
}

#[test]
fn var_is_only_available_for_an_unwritable_type_at_a_supported_release() {
    let source = "class A { Object f() { return new Object() {}; } }";
    for (release, enabled, expected) in [(8, true, false), (10, false, false), (10, true, true)] {
        let (mut db, file) = TestDb::single_java(source);
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            [(
                file.file_id(db.db()),
                vlie_core::TargetVersions {
                    java: vlie_core::JavaVersion(release),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            Default::default(),
        );
        db.db_mut().set_language_versions(versions);
        db.db_mut()
            .set_extract_local_options(vlie_core::config_defaults::ExtractLocalOptions {
                use_var: enabled,
                ..Default::default()
            });
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "new Object() {}"));
        assert_eq!(
            !actions.is_empty(),
            expected,
            "Java {release}, use_var={enabled}"
        );
        if expected {
            let tx = compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default())
                .unwrap();
            assert!(
                vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits)
                    .contains("final var ")
            );
        }
    }
}

#[test]
fn an_assignment_target_is_refused_at_the_cursor_and_as_a_selection() {
    for (language, source) in [
        (Language::Java, "class A { void f(int n) { n = 2; } }"),
        (Language::Kotlin, "fun f() { var n = 1; n = 2 }"),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let at = rowan::TextSize::from(source.rfind("n = 2").unwrap() as u32);
        for selected in [TextRange::empty(at), TextRange::at(at, 1.into())] {
            assert!(ExtractLocal.offer_range(db.db(), file, selected).is_empty());
        }
    }
}

#[test]
fn extraction_preserves_internal_and_surrounding_comments() {
    let source = "class A { int f() {\r\n\t// keep this line\r\n\treturn 12 /* keep this too */ + 30; // trailing\r\n} }";
    let (db, file) = TestDb::single_java(source);
    let actions =
        ExtractLocal.offer_range(db.db(), file, range(source, "12 /* keep this too */ + 30"));
    let tx = compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
    let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
    assert_eq!(
        edited,
        "class A { int f() {\r\n\t// keep this line\r\n\tfinal int value = 12 /* keep this too */ + 30;\r\n\treturn value; // trailing\r\n} }"
    );
}

#[test]
fn replaces_repeated_reads_within_one_statement() {
    for (language, text) in [
        (
            Language::Java,
            "class A { int f(int n) { return (n + 1) * (n + 1); } }",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int): Int { return (n + 1) * (n + 1) }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(text, "n + 1"));
        let action = actions
            .iter()
            .find(|(title, _)| title.contains("replace all"))
            .unwrap();
        let tx = compute_code_action(db.db(), file, &action.1, &FormatOptions::default()).unwrap();
        let edited = vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits);
        assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");
    }
}

#[test]
fn assignment_completion_is_a_write_barrier() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n) { n = n + 1; return n + 1; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int): Int { var n = p; n = n + 1; return n + 1 }",
        ),
        (
            Language::Java,
            "class A { int foo(int a, int b) { return b; } int f(int n) { return foo(n = n + 1, n + 1); } }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
        assert_eq!(actions.len(), 1, "{source}: {actions:?}");
    }
}

#[test]
fn an_outer_evaluation_dominates_nested_occurrences() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n, boolean b) { int x = n + 1; if (b) { return n + 1; } return x; } }",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int, b: Boolean): Int { val x = n + 1; if (b) { return n + 1 }; return x }",
        ),
        (
            Language::Java,
            "class A { int f(int n, boolean b) { { int x = n + 1; } if (b) { return n + 1; } return 0; } }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        for at in [
            source.find("n + 1").unwrap(),
            source.rfind("n + 1").unwrap(),
        ] {
            let actions = ExtractLocal.offer_range(
                db.db(),
                file,
                TextRange::at((at as u32).into(), rowan::TextSize::of("n + 1")),
            );
            let all = actions
                .iter()
                .find(|(title, _)| title.contains("replace all"))
                .unwrap_or_else(|| panic!("{source}: {actions:?}"));
            let tx = compute_code_action(db.db(), file, &all.1, &FormatOptions::default()).unwrap();
            let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
            assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");
            assert!(
                edited.find("n + 1").unwrap() < edited.find("if (b)").unwrap(),
                "{edited}"
            );
        }
    }
}

#[test]
fn conditional_siblings_do_not_supply_an_outer_initializer() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n, boolean b) { if (b) { return n + 1; } else { return n + 1; } } }",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int, b: Boolean): Int { if (b) { return n + 1 } else { return n + 1 } }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
        assert_eq!(actions.len(), 1, "{source}: {actions:?}");
    }
}

#[test]
fn extracts_from_kotlin_call_statements_and_script_statements() {
    for (language, source) in [
        (
            Language::Kotlin,
            "fun consume(n: Int) {}\nfun f() { consume(12 + 30) }",
        ),
        (
            Language::KotlinScript,
            "consume(12 + 30)\nfun consume(n: Int) {}",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        let tx =
            compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
        let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
        assert!(edited.contains("val int = 12 + 30"), "{edited}");
        assert!(edited.contains("consume(int)"), "{edited}");
    }
}

#[test]
fn replace_all_setting_changes_the_default_action() {
    let source = "class A { int f(int n) { int x = n + 1; return n + 1; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.db_mut()
        .set_extract_local_options(vlie_core::config_defaults::ExtractLocalOptions {
            replace_all_occurrences: true,
            ..Default::default()
        });
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
    assert_eq!(actions.len(), 1);
    let tx = compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits)
            .matches("n + 1")
            .count(),
        1
    );
}

#[test]
fn generated_declaration_uses_format_options() {
    let source = "class A {\n  int f() {\n    return 12+30;\n  }\n}";
    let (db, file) = TestDb::single_java(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12+30"));
    let options = FormatOptions::new(vlie_ide_edit::formatting::IndentStyle::Tabs, 4, 120);
    let tx = compute_code_action(db.db(), file, &actions[0].1, &options).unwrap();
    let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
    assert!(
        edited.contains("\n\t\tfinal int value = 12 + 30;\n    return value;"),
        "{edited}"
    );
}

#[test]
fn extraction_preserves_kotlin_numeric_and_generic_contexts_and_imports() {
    for (language, source, selected) in [
        (
            Language::Java,
            "class A { Object f() { return p.Factory.make(); } }",
            "p.Factory.make()",
        ),
        (
            Language::Kotlin,
            "fun f(): p.Helper { return (make()) }\nfun <T> make(): T = throw RuntimeException()",
            "(make())",
        ),
        (
            Language::KotlinScript,
            "consume(make())\nfun consume(h: p.Helper) {}\nfun <T> make(): T = throw RuntimeException()",
            "make()",
        ),
    ] {
        let mut db = TestDb::new();
        db.add_java("package p; public class Helper {}");
        db.add_java(
            "package p; public class Factory { public static Helper make() { return null; } }",
        );
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, selected));
        assert!(!actions.is_empty(), "{source}");
        let tx =
            compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
        let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
        assert!(edited.starts_with("import p.Helper"), "{edited}");
        if language.is_kotlin() {
            assert!(edited.contains(": Helper ="), "{edited}");
        }
    }
    for source in [
        "fun f(): Long { return 12 }",
        "fun f(): Long { val v: Long = 12; return v }",
        "fun take(n: Long): Long = n\nfun f(): Long { return take(12) }",
    ] {
        let (db, file) = TestDb::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12"));
        let tx =
            compute_code_action(db.db(), file, &actions[0].1, &FormatOptions::default()).unwrap();
        let edited = vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits);
        assert!(edited.contains(": Long = 12"), "{edited}");
    }
}

#[test]
fn a_nullable_receiver_operator_is_not_shared() {
    let source = "operator fun Int?.plus(x: Int): Int = 1\nfun f(n: Int?): Int { val x = n + 1; return n + 1 }";
    let (db, file) = TestDb::single_kotlin(source);
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
    assert_eq!(actions.len(), 1, "{actions:?}");
}

#[test]
fn occurrences_with_different_contextual_types_are_not_offered_together() {
    let source = "fun f(): Long { val x: Int = 12; return 12 }";
    let (db, file) = TestDb::single_kotlin(source);
    for at in [source.find("12").unwrap(), source.rfind("12").unwrap()] {
        let actions = ExtractLocal.offer_range(
            db.db(),
            file,
            TextRange::at((at as u32).into(), rowan::TextSize::of("12")),
        );
        assert_eq!(actions.len(), 1, "{actions:?}");
    }
}

#[test]
fn option_overrides_rename_and_validate_options() {
    for (language, text, options, expected_decl) in [
        (
            Language::Java,
            "class A { int f() {\n    return 12 + 30;\n} }",
            vec![
                ("name".to_owned(), "sum".to_owned()),
                ("declare_final".to_owned(), "false".to_owned()),
            ],
            "int sum = 12 + 30;",
        ),
        (
            Language::Kotlin,
            "fun f(): Int {\n    return 12 + 30\n}",
            vec![("name".to_owned(), "sum".to_owned())],
            "val sum = 12 + 30",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(text, "12 + 30"));
        let action = &actions[0].1;

        let tx = compute_code_action_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            &options,
        )
        .unwrap();
        let edited = vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits);
        assert!(edited.contains(expected_decl), "{edited}");
        assert!(edited.contains("return sum"), "{edited}");

        let bad_name = compute_code_action_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            &[("name".to_owned(), "bad.name".to_owned())],
        );
        assert!(
            matches!(bad_name, Err(TransactionError::InvalidOption { .. })),
            "{language:?}: {bad_name:?}"
        );

        let dup = compute_code_action_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            &[
                ("name".to_owned(), "first".to_owned()),
                ("name".to_owned(), "second".to_owned()),
            ],
        );
        assert!(
            matches!(dup, Err(TransactionError::InvalidOption { .. })),
            "{language:?}: {dup:?}"
        );

        let bad_bool = compute_code_action_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            &[("replace_all_occurrences".to_owned(), "maybe".to_owned())],
        );
        assert!(matches!(
            bad_bool,
            Err(TransactionError::InvalidOption { .. })
        ));

        let unknown = compute_code_action_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            &[("bogus".to_owned(), "1".to_owned())],
        );
        assert!(matches!(
            unknown,
            Err(TransactionError::InvalidOption { .. })
        ));

        if language.is_kotlin() {
            for java_only in ["declare_final", "use_var"] {
                let refused = compute_code_action_with_options(
                    db.db(),
                    file,
                    action,
                    &FormatOptions::default(),
                    &[(java_only.to_owned(), "false".to_owned())],
                );
                assert!(
                    matches!(refused, Err(TransactionError::InvalidOption { .. })),
                    "Kotlin should reject {java_only}: {refused:?}"
                );
            }
        }
    }
}

#[test]
fn explicit_name_option_rejects_local_parameter_and_field_conflicts() {
    for (language, text, conflicting_name) in [
        (
            Language::Java,
            "class A { int f() { int other = 1; return 12 + 30 + other; } }",
            "other",
        ),
        (
            Language::Java,
            "class A { int f(int param) { return 12 + 30 + param; } }",
            "param",
        ),
        (
            Language::Java,
            "class A { int total = 5; int f() { return 12 + 30 + total; } }",
            "total",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { val other = 1; return 12 + 30 + other }",
            "other",
        ),
        (
            Language::Kotlin,
            "fun f(param: Int): Int { return 12 + 30 + param }",
            "param",
        ),
        (
            Language::Kotlin,
            "class A { val total = 5; fun f(): Int { return 12 + 30 + total } }",
            "total",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(text, "12 + 30"));
        let err = compute_code_action_with_options(
            db.db(),
            file,
            &actions[0].1,
            &FormatOptions::default(),
            &[("name".to_owned(), conflicting_name.to_owned())],
        );
        assert!(
            matches!(err, Err(TransactionError::InvalidOption { .. })),
            "{language:?} conflict `{conflicting_name}`: {err:?}"
        );
    }
}

#[test]
fn use_var_option_controls_anonymous_class_offer_and_error() {
    let source = "class A { Object f() { return new Object() {}; } }";
    let mut db = TestDb::new();
    let file = db.add_file_lang(source, Language::Java).0;
    db.seal_workspace();
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        [(
            file.file_id(db.db()),
            vlie_core::TargetVersions {
                java: vlie_core::JavaVersion(21),
                ..Default::default()
            },
        )]
        .into_iter()
        .collect(),
        Default::default(),
    );
    db.db_mut().set_language_versions(versions);

    // With config `use_var = false`, passing `--option use_var=true` offers and extracts `var`.
    db.db_mut()
        .set_extract_local_options(vlie_core::config_defaults::ExtractLocalOptions {
            use_var: false,
            ..Default::default()
        });
    let opt_true = vec![("use_var".to_owned(), "true".to_owned())];
    let actions = ExtractLocal.offer_range_with_options(
        db.db(),
        file,
        range(source, "new Object() {}"),
        &opt_true,
    );
    assert_eq!(actions.len(), 1);
    let tx = compute_code_action_with_options(
        db.db(),
        file,
        &actions[0].1,
        &FormatOptions::default(),
        &opt_true,
    )
    .unwrap();
    assert!(
        vlie_ide_edit::transaction::apply(source, &tx.file_edits[0].edits).contains("final var ")
    );

    // With config `use_var = true`, passing `--option use_var=false` returns InvalidOption.
    db.db_mut()
        .set_extract_local_options(vlie_core::config_defaults::ExtractLocalOptions {
            use_var: true,
            ..Default::default()
        });
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, "new Object() {}"));
    let err = compute_code_action_with_options(
        db.db(),
        file,
        &actions[0].1,
        &FormatOptions::default(),
        &[("use_var".to_owned(), "false".to_owned())],
    );
    assert!(
        matches!(
            err,
            Err(TransactionError::InvalidOption { ref reason, .. }) if reason.contains("use_var=false")
        ),
        "{err:?}"
    );
}
