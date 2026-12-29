// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Operator precedence and associativity of the Java and Kotlin expression
//! parsers.
//!
//! A wrong grouping need not produce a diagnostic (`1 + 2 * 3` is valid either
//! way), so diagnostic comparison alone cannot catch it. These tests pin the
//! observable grouping instead: every operator
//! expression renders as one parenthesized group, so `1 + 2 * 3` must render
//! as `(1 + (2 * 3))`.

use vlie_common::SyntaxKind;
use vlie_parser::{AstNode, ParseMode, SyntaxNode, parse_java, parse_kotlin};

const JAVA_OPERATOR_KINDS: &[SyntaxKind] = &[
    SyntaxKind::BINARY_EXPR,
    SyntaxKind::UNARY_EXPR,
    SyntaxKind::POSTFIX_EXPR,
    SyntaxKind::TERNARY_EXPR,
    SyntaxKind::ASSIGN_EXPR,
    SyntaxKind::INSTANCEOF_EXPR,
];

const KOTLIN_OPERATOR_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_BINARY_EXPR,
    SyntaxKind::KT_UNARY_EXPR,
    SyntaxKind::KT_POSTFIX_EXPR,
    SyntaxKind::KT_ASSIGNMENT_STMT,
    SyntaxKind::KT_AS_EXPR,
    SyntaxKind::KT_IS_EXPR,
    SyntaxKind::KT_IN_EXPR,
    SyntaxKind::KT_ELVIS_EXPR,
    SyntaxKind::KT_INFIX_EXPR,
    SyntaxKind::KT_RANGE_EXPR,
];

/// Renders `node` with each operator expression wrapped in parentheses and
/// every other node transparent, so only the grouping is visible.
fn render(node: &SyntaxNode, operators: &[SyntaxKind]) -> String {
    let mut parts = Vec::new();
    for element in node.children_with_tokens() {
        match element {
            rowan::NodeOrToken::Node(child) => parts.push(render(&child, operators)),
            rowan::NodeOrToken::Token(token) => {
                if !token.kind().is_trivia() {
                    parts.push(token.text().to_owned());
                }
            }
        }
    }
    let body = parts.join(" ");
    if operators.contains(&node.kind()) {
        format!("({body})")
    } else {
        body
    }
}

/// The grouping of the first operator expression in `root`, or the lone
/// operand when the source holds no operator.
fn grouping(root: &SyntaxNode, operators: &[SyntaxKind], operand: SyntaxKind) -> String {
    let first = root
        .descendants()
        .find(|node| operators.contains(&node.kind()) || node.kind() == operand)
        .expect("source holds an expression");
    render(&first, operators)
}

fn java(expr: &str) -> String {
    let source = format!("class A {{ Object x = {expr}; }}");
    let parse = parse_java(&source, ParseMode::Full);
    assert!(parse.errors().is_empty(), "`{expr}`: {:?}", parse.errors());
    grouping(
        parse.tree().syntax(),
        JAVA_OPERATOR_KINDS,
        SyntaxKind::NAME_EXPR,
    )
}

fn kotlin(expr: &str) -> String {
    let source = format!("val x = {expr}\n");
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert!(parse.errors().is_empty(), "`{expr}`: {:?}", parse.errors());
    grouping(
        parse.tree().syntax(),
        KOTLIN_OPERATOR_KINDS,
        SyntaxKind::KT_NAME_EXPR,
    )
}

/// Like [`kotlin`], for a statement such as an assignment.
fn kotlin_stmt(stmt: &str) -> String {
    let source = format!("fun f() {{ {stmt} }}\n");
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert!(parse.errors().is_empty(), "`{stmt}`: {:?}", parse.errors());
    grouping(
        parse.tree().syntax(),
        KOTLIN_OPERATOR_KINDS,
        SyntaxKind::KT_NAME_EXPR,
    )
}

#[test]
fn java_multiplicative_binds_tighter_than_additive() {
    assert_eq!(java("1 + 2 * 3"), "(1 + (2 * 3))");
    assert_eq!(java("1 * 2 + 3"), "((1 * 2) + 3)");
}

#[test]
fn java_binary_operators_are_left_associative() {
    assert_eq!(java("1 - 2 - 3"), "((1 - 2) - 3)");
    assert_eq!(java("a / b * c"), "((a / b) * c)");
    assert_eq!(java("a == b == c"), "((a == b) == c)");
}

#[test]
fn java_shift_is_below_additive_and_above_relational() {
    assert_eq!(java("a << 1 + 2"), "(a << (1 + 2))");
    assert_eq!(java("a < b << c"), "(a < (b << c))");
}

#[test]
fn java_equality_is_below_relational() {
    assert_eq!(java("a == b < c"), "(a == (b < c))");
    assert_eq!(java("a < b == c"), "((a < b) == c)");
}

#[test]
fn java_bitwise_operators_nest_and_then_xor_then_or() {
    assert_eq!(java("a | b ^ c & d"), "(a | (b ^ (c & d)))");
    assert_eq!(java("a & b == c"), "(a & (b == c))");
}

#[test]
fn java_logical_and_binds_tighter_than_logical_or() {
    assert_eq!(java("a || b && c"), "(a || (b && c))");
    assert_eq!(java("a && b || c"), "((a && b) || c)");
    assert_eq!(java("a || b | c"), "(a || (b | c))");
    assert_eq!(java("a && b | c"), "(a && (b | c))");
    assert_eq!(java("a | b && c"), "((a | b) && c)");
}

#[test]
fn java_unary_binds_tighter_than_binary() {
    assert_eq!(java("-a * b"), "((- a) * b)");
    assert_eq!(java("!a && b"), "((! a) && b)");
}

#[test]
fn java_postfix_binds_tighter_than_prefix() {
    assert_eq!(java("-a++"), "(- (a ++))");
    assert_eq!(java("a++ * b"), "((a ++) * b)");
}

#[test]
fn java_ternary_is_right_associative_and_below_logical_or() {
    assert_eq!(java("a ? b : c ? d : e"), "(a ? b : (c ? d : e))");
    assert_eq!(java("a || b ? c : d"), "((a || b) ? c : d)");
}

#[test]
fn java_assignment_is_right_associative_and_lowest() {
    assert_eq!(java("a = b = c"), "(a = (b = c))");
    assert_eq!(java("a = b ? c : d"), "(a = (b ? c : d))");
    assert_eq!(java("a += b + c"), "(a += (b + c))");
}

#[test]
fn java_instanceof_is_relational() {
    assert_eq!(java("a + b instanceof C"), "((a + b) instanceof C)");
    assert_eq!(java("a instanceof C == b"), "((a instanceof C) == b)");
}

#[test]
fn kotlin_multiplicative_binds_tighter_than_additive() {
    assert_eq!(kotlin("1 + 2 * 3"), "(1 + (2 * 3))");
    assert_eq!(kotlin("1 * 2 + 3"), "((1 * 2) + 3)");
}

#[test]
fn kotlin_binary_operators_are_left_associative() {
    assert_eq!(kotlin("1 - 2 - 3"), "((1 - 2) - 3)");
    assert_eq!(kotlin("a / b * c"), "((a / b) * c)");
}

#[test]
fn kotlin_range_is_below_additive() {
    assert_eq!(kotlin("a..b + c"), "(a .. (b + c))");
    assert_eq!(kotlin("a + b..c"), "((a + b) .. c)");
}

#[test]
fn kotlin_infix_call_is_below_range_and_above_elvis() {
    assert_eq!(kotlin("a shl b..c"), "(a shl (b .. c))");
    assert_eq!(kotlin("a ?: b shl c"), "(a ?: (b shl c))");
}

#[test]
fn kotlin_elvis_is_below_infix_and_above_named_checks() {
    assert_eq!(kotlin("a in b ?: c"), "(a in (b ?: c))");
}

#[test]
fn kotlin_comparison_is_below_named_checks() {
    assert_eq!(kotlin("a < b in c"), "(a < (b in c))");
}

#[test]
fn kotlin_equality_is_below_comparison() {
    assert_eq!(kotlin("a == b < c"), "(a == (b < c))");
    assert_eq!(kotlin("a < b == c"), "((a < b) == c)");
}

#[test]
fn kotlin_conjunction_binds_tighter_than_disjunction() {
    assert_eq!(kotlin("a || b && c"), "(a || (b && c))");
    assert_eq!(kotlin("a && b == c"), "(a && (b == c))");
    assert_eq!(kotlin("a == b && c"), "((a == b) && c)");
    assert_eq!(kotlin("a && b || c"), "((a && b) || c)");
}

#[test]
fn kotlin_unary_binds_tighter_than_binary() {
    assert_eq!(kotlin("-a * b"), "((- a) * b)");
    assert_eq!(kotlin("!a && b"), "((! a) && b)");
    assert_eq!(kotlin("-a as Int"), "((- a) as Int)");
}

#[test]
fn kotlin_postfix_binds_tighter_than_prefix() {
    assert_eq!(kotlin("-a++"), "(- (a ++))");
    assert_eq!(kotlin("a++ * b"), "((a ++) * b)");
}

#[test]
fn kotlin_is_checks_sit_between_elvis_and_equality() {
    assert_eq!(kotlin("a ?: b is C"), "((a ?: b) is C)");
    assert_eq!(kotlin("a is C == b"), "((a is C) == b)");
    assert_eq!(kotlin("a !is C && b"), "((a ! is C) && b)");
}

#[test]
fn kotlin_elvis_infix_and_range_chains_group_to_the_left() {
    assert_eq!(kotlin("a ?: b ?: c"), "((a ?: b) ?: c)");
    assert_eq!(kotlin("a shl b shr c"), "((a shl b) shr c)");
    assert_eq!(kotlin("a..b..c"), "((a .. b) .. c)");
}

#[test]
fn kotlin_assignment_is_below_every_binary_operator() {
    assert_eq!(kotlin_stmt("a = b || c"), "(a = (b || c))");
    assert_eq!(kotlin_stmt("a += b ?: c"), "(a += (b ?: c))");
}

#[test]
fn kotlin_as_binds_tighter_than_multiplicative() {
    assert_eq!(kotlin("a * b as Int"), "(a * (b as Int))");
}

/// Each operator builds its own node, and goes on to the next one after it.
#[test]
fn kotlin_each_operator_builds_its_node() {
    for (operator, right, kind) in [
        ("+", "b", SyntaxKind::KT_BINARY_EXPR),
        ("..<", "b", SyntaxKind::KT_RANGE_EXPR),
        ("shl", "b", SyntaxKind::KT_INFIX_EXPR),
        ("?:", "b", SyntaxKind::KT_ELVIS_EXPR),
        ("in", "b", SyntaxKind::KT_IN_EXPR),
        ("!in", "b", SyntaxKind::KT_IN_EXPR),
        ("is", "B", SyntaxKind::KT_IS_EXPR),
        ("!is", "B", SyntaxKind::KT_IS_EXPR),
        ("as", "B", SyntaxKind::KT_AS_EXPR),
        ("as?", "B", SyntaxKind::KT_AS_EXPR),
    ] {
        let source = format!("val x = a {operator} {right} || c\n");
        let parse = parse_kotlin(&source, ParseMode::Full);
        assert!(parse.errors().is_empty(), "{source}{:?}", parse.errors());
        let root = parse.tree().syntax().clone();
        let nodes: Vec<_> = root
            .descendants()
            .filter(|node| KOTLIN_OPERATOR_KINDS.contains(&node.kind()))
            .map(|node| (node.kind(), node.text().to_string().trim().to_owned()))
            .collect();
        let inner = format!("a {operator} {right}");
        assert_eq!(
            nodes,
            [
                (SyntaxKind::KT_BINARY_EXPR, format!("{inner} || c")),
                (kind, inner)
            ]
        );
    }
}
