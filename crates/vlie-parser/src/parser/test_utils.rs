// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CST formatting for layer golds.

use std::fmt::Write;

use rowan::NodeOrToken;

use crate::parser::SyntaxNode;

/// Format a syntax tree as an indented S-expression string.
///
/// Each node is displayed as its `SyntaxKind` name, indented by depth.
/// Tokens show their text in quotes. Trivia tokens are included (lossless).
///
/// Example output:
/// ```text
/// SOURCE_FILE
///   IDENT "class"
///   WHITESPACE " "
///   IDENT "Foo"
/// ```
pub fn debug_tree(node: &SyntaxNode) -> String {
    let mut buf = String::new();
    debug_tree_recursive(node, &mut buf, 0);
    buf
}

fn debug_tree_recursive(node: &SyntaxNode, buf: &mut String, indent: usize) {
    let padding = "  ".repeat(indent);
    let _ = writeln!(buf, "{}{:?}", padding, node.kind());
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) => {
                debug_tree_recursive(&n, buf, indent + 1);
            }
            NodeOrToken::Token(t) => {
                let text = t.text();
                let _ = writeln!(buf, "{}  {:?} {:?}", padding, t.kind(), text);
            }
        }
    }
}
