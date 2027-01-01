// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn super_as_value_detected() {
    let diags = check_kotlin("val s = super", "KSuperIsNotAnExpression");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KSuperIsNotAnExpression);
}

#[test]
fn super_member_access_ok() {
    let diags = check_kotlin(
        "class C : B() { fun f() { super.g() } }",
        "KSuperIsNotAnExpression",
    );
    assert!(diags.is_empty());
}

#[test]
fn super_safe_access_defers_to_unexpected_safe_call() {
    // `super?.x` is well-formed syntax; the semantic error is the more precise
    // K12003 UnexpectedSafeCall, so this parser check must not also fire.
    let diags = check_kotlin(
        "class C : B() { fun f() { super?.x } }",
        "KSuperIsNotAnExpression",
    );
    assert!(diags.is_empty());
}

#[test]
fn assignment_in_condition_detected() {
    let diags = check_kotlin(
        "fun f(x: Int) { if (x = 1) {} }",
        "KAssignmentInExpressionContext",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KAssignmentInExpressionContext
    );
}

#[test]
fn plain_assignment_statement_ok() {
    let diags = check_kotlin(
        "fun f(x: Int) { var y = 0; y = x }",
        "KAssignmentInExpressionContext",
    );
    assert!(diags.is_empty());
}

#[test]
fn annotated_assignment_in_a_block_is_a_statement() {
    let diags = check_kotlin(
        "fun f() { var x = 0; @Suppress(\"UNUSED_VALUE\")\n x = 1 }",
        "KAssignmentInExpressionContext",
    );
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn wrapped_lhs_detected() {
    let diags = check_kotlin(
        "fun f(x: Int) { var y = 0; (y) = x }",
        "KWrappedLhsInAssignment",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KWrappedLhsInAssignment);
}

#[test]
fn unwrapped_lhs_ok() {
    let diags = check_kotlin(
        "fun f(x: Int) { var y = 0; y = x }",
        "KWrappedLhsInAssignment",
    );
    assert!(diags.is_empty());
}

#[test]
fn literal_lhs_detected() {
    let diags = check_kotlin("fun f() { 1 = 2 }", "KVariableExpected");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KVariableExpected);
}

#[test]
fn call_lhs_detected() {
    let diags = check_kotlin("fun f() { g() = 2 }", "KVariableExpected");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KVariableExpected);
}

#[test]
fn compound_assign_to_call_or_this_allowed_for_operator_overload() {
    assert!(check_kotlin("fun f() { g() += 2 }", "KVariableExpected").is_empty());
    assert!(
        check_kotlin(
            "fun MutableList<Int>.f() { this += 1 }",
            "KVariableExpected"
        )
        .is_empty()
    );
}

#[test]
fn name_lhs_ok() {
    let diags = check_kotlin("fun f() { var y = 0; y = 1 }", "KVariableExpected");
    assert!(diags.is_empty());
}

#[test]
fn member_access_lhs_ok() {
    let diags = check_kotlin("fun f(a: A) { a.b = 1 }", "KVariableExpected");
    assert!(diags.is_empty());
}

#[test]
fn indexed_lhs_ok() {
    let diags = check_kotlin("fun f(a: A) { a[0] = 1 }", "KVariableExpected");
    assert!(diags.is_empty());
}

#[test]
fn named_argument_not_flagged() {
    // `x = 1` as a named call argument must not be read as an assignment LHS.
    let diags = check_kotlin("fun f() { g(x = 1) }", "KVariableExpected");
    assert!(diags.is_empty());
}

#[test]
fn if_without_else_as_value_detected() {
    let diags = check_kotlin(
        "fun f(cond: Boolean) { val x = if (cond) 1 }",
        "KInvalidIfAsExpression",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KInvalidIfAsExpression);
}

#[test]
fn if_with_else_as_value_ok() {
    let diags = check_kotlin(
        "fun f(cond: Boolean) { val x = if (cond) 1 else 2 }",
        "KInvalidIfAsExpression",
    );
    assert!(diags.is_empty());
}

#[test]
fn if_statement_without_else_ok() {
    let diags = check_kotlin(
        "fun f(cond: Boolean) { if (cond) doSomething() }",
        "KInvalidIfAsExpression",
    );
    assert!(diags.is_empty());
}
