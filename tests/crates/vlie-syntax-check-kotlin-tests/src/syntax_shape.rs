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

#[test]
fn super_is_not_an_expression_covers_all_binary_operators_parens_and_incomplete_dot() {
    use DiagnosticKind as D;

    // Allowed receiver positions: dot, safe access, index, range, unary, `in` RHS,
    // and all nine member-dispatched binary operators, even through parentheses or type qualifier.
    for expr in [
        "super.foo()",
        "super<Base>.foo()",
        "super?.foo()",
        "((super)).foo()",
        "((super<Base>)).prop",
        "super[0]",
        "super..10",
        "+super",
        "-super",
        "!super",
        "x in super",
        "super + x",
        "super - x",
        "super * x",
        "super / x",
        "super % x",
        "super < x",
        "super > x",
        "super <= x",
        "super >= x",
    ] {
        let source = format!("class C : Base() {{ fun f() = {expr} }}");
        super::assert_ranges(&source, D::KSuperIsNotAnExpression, &[]);
    }

    // Rejected positions: bare, qualified bare, parenthesized bare, incomplete `super.`,
    // non-receiver side of operators, and equality/boolean operators.
    for (expr, expected) in [
        ("super", &["super"][..]),
        ("super<Base>", &["super<Base>"]),
        ("((super))", &["super"]),
        ("super.", &["super"]),
        ("super?.", &["super"]),
        ("super == x", &["super"]),
        ("super != x", &["super"]),
        ("super === x", &["super"]),
        ("super !== x", &["super"]),
        ("super && x", &["super"]),
        ("super || x", &["super"]),
        ("x + super", &["super"]),
        ("x - super", &["super"]),
        ("x * super", &["super"]),
        ("x / super", &["super"]),
        ("x % super", &["super"]),
        ("x < super", &["super"]),
        ("x..super", &["super"]),
        ("x[super]", &["super"]),
        ("super in x", &["super"]),
        ("foo(super)", &["super"]),
    ] {
        let source = format!("class C : Base() {{ fun f() = {expr} }}");
        super::assert_ranges(&source, D::KSuperIsNotAnExpression, expected);
    }
}

#[test]
fn variable_expected_rejects_every_non_lvalue_expression_shape_on_simple_assignment() {
    use DiagnosticKind as D;

    // Cover every SyntaxKind listed in `is_definitely_not_lvalue`.
    let non_lvalues = [
        ("1", "1"),
        ("\"hi $x\"", "\"hi $x\""),
        ("g()", "g()"),
        ("a + b", "a + b"),
        ("-a", "-a"),
        ("a!!", "a!!"),
        ("a to b", "a to b"),
        ("if (c) { a } else { b }", "if (c) { a } else { b }"),
        ("when (c) { else -> a }", "when (c) { else -> a }"),
        (
            "try { a } catch (e: E) { b }",
            "try { a } catch (e: E) { b }",
        ),
        ("{ 1 }", "{ 1 }"),
        ("fun() {}", "fun() {}"),
        ("this", "this"),
        ("a is Int", "a is Int"),
        ("a as Int", "a as Int"),
        ("a in xs", "a in xs"),
        ("a ?: b", "a ?: b"),
        ("1..10", "1..10"),
        ("[1, 2]", "[1, 2]"),
    ];
    for (lhs, expected) in non_lvalues {
        let source = format!("fun f() {{ {lhs} = 0 }}");
        super::assert_ranges(&source, D::KVariableExpected, &[expected]);
    }

    // Augmented assignments can desugar to operator functions and are not flagged here.
    for op in ["+=", "-=", "*=", "/=", "%="] {
        let source = format!("fun f() {{ g() {op} 1; this {op} 1 }}");
        super::assert_ranges(&source, D::KVariableExpected, &[]);
    }

    // Parenthesized LHS (K01066) and bare super (K01064) have their own diagnostics.
    super::assert_ranges("fun f() { (x) = 1 }", D::KVariableExpected, &[]);
    super::assert_ranges(
        "class C : B() { fun f() { super = 1 } }",
        D::KVariableExpected,
        &[],
    );
}

#[test]
fn variable_expected_covers_prefix_and_postfix_increment_and_decrement() {
    use DiagnosticKind as D;

    for (source, expected) in [
        ("fun f() { ++1 }", &["1"][..]),
        ("fun f() { --1 }", &["1"]),
        ("fun f() { 1++ }", &["1"]),
        ("fun f() { 1-- }", &["1"]),
        ("fun f() { ++g() }", &["g()"]),
        ("fun f() { g()-- }", &["g()"]),
        ("fun f() { ++this }", &["this"]),
        ("fun f() { \"s\"++ }", &["\"s\""]),
        // Unary/postfix operands around variables (like `!!`) and valid lvalues are untouched.
        ("fun f() { x++; ++x; x--; --x }", &[]),
        ("fun f() { a.b++; ++a[0] }", &[]),
        ("fun f() { x!!++ }", &[]),
        ("fun f() { ++!flag }", &[]),
        ("fun f() { +1; -1; !true }", &[]),
    ] {
        super::assert_ranges(source, D::KVariableExpected, expected);
    }
}

#[test]
fn assignment_in_expression_context_and_wrapped_lhs_cover_compound_and_nested_cases() {
    use DiagnosticKind as D;

    for (source, expected) in [
        ("fun f() { var x = 0; val y = (x = 1) }", &["x = 1"][..]),
        ("fun f() { var x = 0; val y = (x += 1) }", &["x += 1"]),
        ("fun f() { var x = 0; g(x -= 1) }", &["x -= 1"]),
        ("fun f(): Any { var x = 0; return x = 1 }", &["x = 1"]),
        ("fun f() { var x = 0; while (x = 1) {} }", &["x = 1"]),
        // Empty-body loops still require a value for their condition / iterable.
        ("fun f() { var x = 0; while (x = 1); }", &["x = 1"]),
        ("fun f() { var x = 0; do while (x = 1) }", &["x = 1"]),
        ("fun f() { var x = 0; for (i in x = 1); }", &["x = 1"]),
        ("fun f() { var x = 0; for ((a, b) in x = 1); }", &["x = 1"]),
        // Statement contexts remain allowed.
        ("fun f() { var x = 0; if (true) x = 1 else x = 2 }", &[]),
        ("fun f() { var x = 0; while (true) x = 1 }", &[]),
        ("fun f() { var x = 0; do x = 1 while (false) }", &[]),
        ("fun f() { var x = 0; for (i in xs) x = i }", &[]),
        ("fun f() { var x = 0; when (1) { else -> x = 2 } }", &[]),
        ("fun f() { var x = 0; lbl@ x = 1 }", &[]),
    ] {
        super::assert_ranges(source, D::KAssignmentInExpressionContext, expected);
    }

    for (source, expected) in [
        ("fun f() { var x = 0; ((x)) = 1 }", &["((x))"][..]),
        ("fun f(a: A) { (a.b) = 1 }", &["(a.b)"]),
        ("fun f() { var x = 0; (x) += 1 }", &["(x)"]),
        ("fun f() { var x = 0; x = (1) }", &[]),
    ] {
        super::assert_ranges(source, D::KWrappedLhsInAssignment, expected);
    }
}

#[test]
fn invalid_if_as_expression_traces_nested_branches_and_statement_contexts() {
    use DiagnosticKind as D;

    for (source, expected) in [
        ("fun f(c: Boolean) = if (c) 1", &["if (c) 1"][..]),
        (
            "fun f(a: Boolean, b: Boolean) = if (a) { if (b) 1 } else 2",
            &["if (b) 1"],
        ),
        (
            "fun f(a: Boolean, b: Boolean) = when (a) { true -> if (b) 1; else -> 2 }",
            &["if (b) 1"],
        ),
        (
            "fun f(c: Boolean) = try { if (c) 1 } catch (e: E) { 2 }",
            &["if (c) 1"],
        ),
        (
            "fun f(c: Boolean) = try { 1 } catch (e: E) { if (c) 2 }",
            &["if (c) 2"],
        ),
        (
            "fun f(c: Boolean) = if (if (c) true) 1 else 2",
            &["if (c) true"],
        ),
        // Non-value positions remain valid without `else`.
        ("fun f(c: Boolean) { if (c) 1 }", &[]),
        ("fun f(a: Boolean, b: Boolean) { if (a) if (b) 1 }", &[]),
        (
            "fun f(a: Boolean, b: Boolean) = if (a) { if (b) 1; 0 } else 2",
            &[],
        ),
        ("fun f(c: Boolean) = try { 1 } finally { if (c) 2 }", &[]),
        ("val l = { if (true) 1 }", &[]),
    ] {
        super::assert_ranges(source, D::KInvalidIfAsExpression, expected);
    }
}

#[test]
fn syntax_shape_checks_apply_in_kotlin_scripts() {
    use DiagnosticKind as D;

    super::assert_script_ranges("val s = super", D::KSuperIsNotAnExpression, &["super"]);
    // Top-level assignment in a script is a statement (parent is KT_SOURCE_FILE).
    super::assert_script_ranges("var x = 0; x = 1", D::KAssignmentInExpressionContext, &[]);
    super::assert_script_ranges(
        "var x = 0; val y = (x = 1)",
        D::KAssignmentInExpressionContext,
        &["x = 1"],
    );
    super::assert_script_ranges("var x = 0; (x) = 1", D::KWrappedLhsInAssignment, &["(x)"]);
    super::assert_script_ranges("1 = 2", D::KVariableExpected, &["1"]);
    super::assert_script_ranges("if (true) 1", D::KInvalidIfAsExpression, &[]);
    super::assert_script_ranges(
        "val y = if (true) 1",
        D::KInvalidIfAsExpression,
        &["if (true) 1"],
    );
}

#[test]
fn super_variable_expected_and_if_expression_cover_additional_expression_slots() {
    use DiagnosticKind as D;

    // `super` in non-receiver expression positions: when subject, if condition, return, throw,
    // casts, type checks, elvis, string templates.
    for expr in [
        "when (super) { else -> 1 }",
        "if (super) 1 else 2",
        "return super",
        "throw super",
        "super as Any",
        "super is Any",
        "super ?: 1",
        "\"${super}\"",
    ] {
        let source = format!("class C : Base() {{ fun f(): Any {{ {expr}; return 0 }} }}");
        super::assert_ranges(&source, D::KSuperIsNotAnExpression, &["super"]);
    }

    // `VariableExpected`: chained calls fail on simple `=`, while safe-access `a?.b = 1`
    // is deferred to semantic checks (not in `is_definitely_not_lvalue`).
    super::assert_ranges(
        "fun f(a: A) { a.b() = 1 }",
        D::KVariableExpected,
        &["a.b()"],
    );
    super::assert_ranges("fun f(a: A?) { a?.b = 1 }", D::KVariableExpected, &[]);

    // `InvalidIfAsExpression` in call arguments, indexing, binary/elvis operands, return,
    // getter expression body, and empty-body loop headers.
    for (source, expected) in [
        ("fun f(c: Boolean) { g(if (c) 1) }", &["if (c) 1"][..]),
        (
            "fun f(c: Boolean, a: IntArray) { a[if (c) 0] }",
            &["if (c) 0"],
        ),
        ("fun f(c: Boolean) = 1 + if (c) 2", &["if (c) 2"]),
        ("fun f(c: Boolean, x: Int?) = x ?: if (c) 2", &["if (c) 2"]),
        ("fun f(c: Boolean): Any { return if (c) 1 }", &["if (c) 1"]),
        ("val x get() = if (true) 1", &["if (true) 1"]),
        (
            "fun f(c: Boolean) { while (if (c) true); }",
            &["if (c) true"],
        ),
        (
            "fun f(c: Boolean) { do while (if (c) true) }",
            &["if (c) true"],
        ),
    ] {
        super::assert_ranges(source, D::KInvalidIfAsExpression, expected);
    }
}
