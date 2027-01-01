// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rust source emission: the table of every accessor of one typed AST, through
//! which the parser's tests compare the accessors with the grammar.

use super::emit::{Ast, NodeType, header};

impl Ast {
    /// Writes the table's module source. It still has to go through `rustfmt`.
    pub(super) fn table(&self, grammar_path: &str, module: &str) -> String {
        let mut out = header(grammar_path);
        out += &format!(
            "use vlie_parse_queries::AstNode;\nuse vlie_parse_queries::ast::{module}::*;\n\n"
        );
        out += "use super::{Node, all, one};\n\n";
        out += "/// The accessors of every node, by the node's name in the grammar.\n";
        out += "pub(super) const NODES: &[Node] = &[\n";
        for node in &self.nodes {
            out += &row(node);
        }
        out += "];\n";
        out
    }
}

/// One node: its name, its child accessors with the slot of each, and its token
/// accessors with the text of each.
fn row(node: &NodeType) -> String {
    let name = &node.name;
    let children: String = node
        .plan
        .children
        .iter()
        .map(|child| {
            let collect = if child.many { "all" } else { "one" };
            format!(
                "({:?}, {:?}, |n| {collect}({name}::cast(n.clone()).map(|n| n.{}()))),\n",
                child.method, child.slot, child.method
            )
        })
        .collect();
    let tokens: String = node
        .plan
        .tokens
        .iter()
        .map(|token| {
            format!(
                "({:?}, {:?}, |n| {name}::cast(n.clone())?.{}()),\n",
                token.method, token.text, token.method
            )
        })
        .collect();
    format!("Node {{ name: {name:?}, children: &[{children}], tokens: &[{tokens}] }},\n")
}
