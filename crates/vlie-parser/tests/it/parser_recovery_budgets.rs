// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The budgets that bound parser recovery (`SPC-0440`): the per-file error
//! cap, the missing-operand stop in the Pratt loop, and recovery that keeps
//! the declarations around a fault.

use vlie_common::SyntaxKind;
use vlie_parser::{AstNode, DiagnosticKind, ParseMode, SyntaxNode, parse_java, parse_kotlin};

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
fn kotlin_stray_tokens_past_fuel_stay_in_the_tree() {
    // Thousands of tokens that start no declaration: every one lands in the
    // tree whether or not the parser runs out of fuel along the way.
    let source = ") ".repeat(5000);
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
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
