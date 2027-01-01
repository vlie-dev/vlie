// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated checks of Kotlin operator nodes.

use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};
use vlie_syntax_kind::SyntaxKind;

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
