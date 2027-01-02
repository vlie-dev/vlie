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

#[test]
fn super_operator_receiver_and_argument_positions_are_distinct() {
    use DiagnosticKind as D;
    for (expression, expected) in [
        ("super[0]", &[][..]),
        ("x[super]", &["super"][..]),
        ("super..x", &[][..]),
        ("x..super", &["super"][..]),
        ("-super", &[][..]),
        ("x in super", &[][..]),
        ("super in x", &["super"][..]),
        ("super + x", &[][..]),
        ("x + super", &["super"][..]),
    ] {
        let source = format!("class C : B() {{ fun f() = {expression} }}");
        super::assert_ranges(&source, D::KSuperIsNotAnExpression, expected);
    }
}

#[test]
fn incremented_non_lvalue_and_other_unary_operators() {
    for (source, expected) in [
        ("fun f() { ++1 }", &["1"][..]),
        ("fun f() { 1-- }", &["1"][..]),
        ("fun f() { +1 }", &[][..]),
        ("fun f() { x++ }", &[][..]),
    ] {
        super::assert_ranges(source, DiagnosticKind::KVariableExpected, expected);
    }
}

#[test]
fn partial_assignment_nodes_defer_missing_context_and_operands() {
    use vlie_ast_kotlin::parse_kotlin;
    use vlie_core::{FileId, Language};
    use vlie_syntax::analysis::ParentMap;
    use vlie_syntax::parser::{AstNode, ParseMode};
    use vlie_syntax_kind::SyntaxKind;

    let source = "fun f() = (x) = 1";
    let tree = parse_kotlin(source, ParseMode::Full);
    let assignment = tree
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_ASSIGNMENT_STMT)
        .expect("assignment expression recovery");
    let detached = assignment.clone_subtree();
    // The parser always provides a left-hand expression, including recovery.
    // Exercise the public check with a partial CST containing only `=`.
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(rowan::SyntaxKind(SyntaxKind::KT_ASSIGNMENT_STMT as u16));
    builder.token(rowan::SyntaxKind(SyntaxKind::EQ as u16), "=");
    builder.finish_node();
    let partial = vlie_syntax::parser::SyntaxNode::new_root(builder.finish());
    let checks = vlie_syntax_check_kotlin::all_checks();
    for (name, node) in [
        ("KAssignmentInExpressionContext", detached),
        ("KWrappedLhsInAssignment", partial.clone()),
        ("KVariableExpected", partial),
    ] {
        let check = checks.iter().find(|check| check.name() == name).unwrap();
        let mut diagnostics = Vec::new();
        check.visit(
            &node,
            &ParentMap::build(&node),
            FileId::new(0),
            Language::Kotlin,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{name}: {source}: {diagnostics:?}");
    }
}
