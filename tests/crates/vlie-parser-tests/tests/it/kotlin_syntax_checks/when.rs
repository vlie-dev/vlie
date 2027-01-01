// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn multiple_else_detected() {
    let diags = check_kotlin(
        "val x = when(y) { else -> 1; else -> 2 }",
        "KMultipleElseBranches",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KMultipleElseBranches);
}

#[test]
fn single_else_ok() {
    let diags = check_kotlin(
        "val x = when(y) { 1 -> 2; else -> 3 }",
        "KMultipleElseBranches",
    );
    assert!(diags.is_empty());
}

#[test]
fn else_not_last_detected() {
    let diags = check_kotlin(
        "val x = when(y) { else -> 1; 2 -> 3 }",
        "KElseBranchNotLast",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KElseBranchNotLast);
}

#[test]
fn a_guarded_else_is_no_else_branch() {
    let source = "val x = when(y) { else if a -> 1; else if b -> 2; 3 -> 3; else -> 4 }";
    assert!(check_kotlin(source, "KMultipleElseBranches").is_empty());
    assert!(check_kotlin(source, "KElseBranchNotLast").is_empty());
}

#[test]
fn comma_condition_without_subject_detected() {
    let diags = check_kotlin(
        "val r = when { 1, 2 -> \"low\"; else -> \"x\" }",
        "KWhenStructureError",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
}

#[test]
fn guard_without_subject_detected() {
    let diags = check_kotlin(
        "val s = when { is String if x > 0 -> 1; else -> 0 }",
        "KWhenStructureError",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
}

#[test]
fn comma_condition_with_guard_detected() {
    let diags = check_kotlin(
        "val t = when (v) { 1, 2 if flag -> \"a\"; else -> \"b\" }",
        "KWhenStructureError",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWhenStructureError);
}

#[test]
fn comma_condition_with_subject_ok() {
    let diags = check_kotlin(
        "val u = when (v) { 1, 2 -> \"low\"; else -> \"other\" }",
        "KWhenStructureError",
    );
    assert!(diags.is_empty());
}

#[test]
fn guard_with_subject_ok() {
    let diags = check_kotlin(
        "val w = when (v) { 1 if flag -> \"a\"; else -> \"b\" }",
        "KWhenStructureError",
    );
    assert!(diags.is_empty());
}

#[test]
fn else_is_last_ok() {
    let diags = check_kotlin(
        "val x = when(y) { 1 -> 2; else -> 3 }",
        "KElseBranchNotLast",
    );
    assert!(diags.is_empty());
}

#[test]
fn a_subject_reports_the_part_it_cannot_have() {
    for (subject, part) in [
        ("val (first, second) = pair", "(first, second)"),
        ("var value = expression", "var"),
        ("var (first, second) = pair", "var"),
        ("val value by lazy { 1 }", "by lazy { 1 }"),
        ("val value: Int", "val"),
        ("@Marked val value", "val"),
    ] {
        let source = format!("fun f() {{ when ({subject}) {{ else -> 1 }} }}");
        let diags = check_kotlin(&source, "KIllegalDeclarationInWhenSubject");
        let found: Vec<_> = diags
            .iter()
            .map(|d| (d.kind, source[d.range].trim()))
            .collect();
        assert_eq!(
            found,
            [(DiagnosticKind::KIllegalDeclarationInWhenSubject, part)],
            "{source}"
        );
    }
}

#[test]
fn named_subject_is_allowed() {
    let diags = check_kotlin(
        "fun f() { when (val value = expression) { else -> value } }",
        "KIllegalDeclarationInWhenSubject",
    );
    assert!(diags.is_empty());
}

#[test]
fn empty_when_initializer_detected() {
    let diags = check_kotlin("val x = when {}", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_statement_ok() {
    let diags = check_kotlin("fun f() { when {}; println(1) }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn empty_when_block_tail_ok() {
    // Matches the existing HIR call-graph behavior: every direct block child
    // is reached through the statement dispatcher, tail position included.
    let diags = check_kotlin("fun f() { when {} }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn empty_when_expression_body_detected() {
    let diags = check_kotlin("fun f() = when {}", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_if_condition_detected() {
    let diags = check_kotlin("fun f() { if (when {}) 1 else 2 }", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_if_branch_ok() {
    let diags = check_kotlin("fun f() { if (true) when {} }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}

#[test]
fn empty_when_for_iterable_detected() {
    let diags = check_kotlin("fun f() { for (x in when {}) {} }", "KEmptyWhenExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KEmptyWhenExpression);
}

#[test]
fn empty_when_for_body_ok() {
    let diags = check_kotlin(
        "fun f() { for (x in list) when {} }",
        "KEmptyWhenExpression",
    );
    assert!(diags.is_empty());
}

#[test]
fn empty_when_with_else_ok() {
    let diags = check_kotlin("val x = when { else -> 1 }", "KEmptyWhenExpression");
    assert!(diags.is_empty());
}
