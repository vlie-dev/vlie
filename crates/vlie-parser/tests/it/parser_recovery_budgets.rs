// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The budgets that bound parser recovery (`SPC-0440`): the per-file error
//! cap, the missing-operand stop in the Pratt loop, and recovery that keeps
//! the declarations around a fault.

use vlie_common::SyntaxKind;
use vlie_parser::{
    AstNode, DiagnosticKind, ParseMode, SyntaxNode, parse_java, parse_java_module, parse_kotlin,
    parse_kotlin_script,
};

fn count(root: &SyntaxNode, kind: SyntaxKind) -> usize {
    root.descendants().filter(|n| n.kind() == kind).count()
}

#[test]
fn java_error_cap_keeps_the_tree_lossless() {
    let source = format!("class A {{ {} }}", "int x = ) ; ".repeat(200));
    let parse = parse_java(&source, ParseMode::Full);
    assert_eq!(parse.errors().len(), 100);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_error_cap_keeps_the_tree_lossless() {
    let source = "val x = )\n".repeat(200);
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert_eq!(parse.errors().len(), 100);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_fuel_exhaustion_keeps_every_byte_in_the_tree() {
    // A run of `+` in lambda parameters stalls the parser until fuel runs out;
    // the tokens after that point must still land in the tree.
    let source = format!("val f = {{ a, {}-> 1 }}\n", "+ ".repeat(200));
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_script_error_cap_and_fuel_keep_the_tree_lossless() {
    for source in [
        "val x = )\n".repeat(200),
        format!("val f = {{ a, {}-> 1 }}\n", "+ ".repeat(200)),
        "} ".repeat(300),
    ] {
        let parse = parse_kotlin_script(&source, ParseMode::Full);
        assert!(parse.errors().len() <= 100, "`{source}`");
        assert_eq!(parse.tree().syntax().text().to_string(), source);
    }
}

#[test]
fn java_missing_right_operand_reports_once() {
    let parse = parse_java("class A { int x = a + ); }", ParseMode::Full);
    let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::JExpectedExpr]);
}

#[test]
fn kotlin_missing_right_operand_reports_once() {
    let parse = parse_kotlin("val x = a + )\nval y = 1\n", ParseMode::Full);
    let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::KUnexpectedInExpression]);
}

#[test]
fn kotlin_recovery_keeps_the_declaration_after_the_line_break() {
    let parse = parse_kotlin("val a = 1 +\nval b = 2\n", ParseMode::Full);
    let root = parse.tree().syntax().clone();
    assert_eq!(count(&root, SyntaxKind::KT_PROPERTY_DECL), 2);
    assert_eq!(parse.errors().len(), 1);
}

#[test]
fn kotlin_annotation_that_swallows_package_keyword_keeps_the_tree_lossless() {
    let source = "@A ({fun fun )package ";
    let parse = parse_kotlin(source, ParseMode::Full);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

/// The most non-trivia tokens any one `ERROR` node of `root` holds directly or
/// below it.
fn largest_error(root: &SyntaxNode) -> usize {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::ERROR)
        .map(|n| {
            n.descendants_with_tokens()
                .filter(|e| e.as_token().is_some_and(|t| !t.kind().is_trivia()))
                .count()
        })
        .max()
        .unwrap_or(0)
}

fn stray() -> String {
    "+ ".repeat(60)
}

/// Each case: a source whose fault is followed by more than 50 stray tokens.
/// One skip wraps at most 50 of them and the resumed loop reports nothing more.
#[test]
fn java_skips_stop_at_the_budget_without_a_second_report() {
    let stray = stray();
    let cases = [
        (format!("class A {{ void f(int a {stray}) {{}} }}"), 2),
        (format!("record R(int a {stray}) {{}}"), 1),
        (format!("import a.b {stray};\nclass A {{}}"), 1),
        (
            format!("class A {{ void f() {{ for (int i = 0 : {stray}) {{}} }} }}"),
            1,
        ),
        (format!("class A {{ int x = 1 2 {stray}; }}"), 1),
    ];
    for (source, errors) in cases {
        let parse = parse_java(&source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        assert_eq!(root.text().to_string(), source);
        assert!(largest_error(&root) <= 50, "`{source}`");
        assert_eq!(
            parse.errors().len(),
            errors,
            "`{source}`: {:?}",
            parse.errors()
        );
    }
}

#[test]
fn kotlin_skips_stop_at_the_budget_without_a_second_report() {
    let stray = stray();
    let sources = [
        format!("class A<T {stray}> {{}}\n"),
        format!("val f: ({stray}) -> Unit = x\n"),
        format!("val x = a[{stray}]\n"),
        format!("val f = {{ a, {stray}-> 1 }}\n"),
        format!("fun f() {{ val (a, {stray}) = p\n}}\n"),
    ];
    for source in sources {
        let parse = parse_kotlin(&source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        assert_eq!(root.text().to_string(), source);
        assert!(largest_error(&root) <= 50, "`{source}`");
        assert_eq!(parse.errors().len(), 1, "`{source}`: {:?}", parse.errors());
    }
}

/// Skips over tokens that could each start an expression, in a statement, a
/// string's interpolation (nested strings included) and a `contract` clause.
#[test]
fn kotlin_statement_skips_stop_at_the_budget_without_a_second_report() {
    let numbers = "1 ".repeat(120);
    let strings = "\"s${n}\" ".repeat(30);
    let sources = [
        format!("fun f() {{ a() {numbers}\n}}\nval y = 1\n"),
        format!("val x = \"a${{n {numbers}}}b\"\nval y = 1\n"),
        format!("val x = \"a${{n {strings}}}b\"\nval y = 1\n"),
        format!("fun f() contract [a {numbers}] {{}}\nval y = 1\n"),
    ];
    for source in sources {
        for parse in [
            parse_kotlin(&source, ParseMode::Full),
            parse_kotlin_script(&source, ParseMode::Full),
        ] {
            let root = parse.tree().syntax().clone();
            assert_eq!(root.text().to_string(), source);
            assert!(largest_error(&root) <= 50, "`{source}`");
            assert_eq!(parse.errors().len(), 1, "`{source}`: {:?}", parse.errors());
            assert!(
                root.children()
                    .any(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL
                        && n.text().to_string().trim() == "val y = 1"),
                "`{source}`"
            );
        }
    }
}

#[test]
fn module_body_budget_stop_does_not_report_valid_directives() {
    let requires = "requires a.b.c;\n".repeat(20);
    let source = format!("module m {{ foo bar;\n{requires}}}\n");
    let parse = parse_java_module(&source);
    let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::JExpectedModuleDirective]);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn module_package_and_import_skips_wrap_their_tokens() {
    let source = "package 1 1 1;\nmodule m {}\n";
    let parse = parse_java_module(source);
    let root = parse.tree().syntax().clone();
    assert_eq!(count(&root, SyntaxKind::ERROR), 1);
    assert_eq!(root.text().to_string(), source);
}
