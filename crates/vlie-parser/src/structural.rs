// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural CST checks shared by corpus verification and strict CLI checks.

use crate::{SyntaxNode, SyntaxToken};
use rowan::NodeOrToken;

/// Check child range contiguity, token ordering, and trivia hierarchy.
/// Returns every violation as a human-readable message.
pub fn validate_cst(root: &SyntaxNode) -> Vec<String> {
    let mut violations = Vec::new();
    check_contiguity(root, &mut violations);
    check_monotonicity(root, &mut violations);
    check_hierarchy(root, &mut violations);
    violations
}

fn check_contiguity(root: &SyntaxNode, violations: &mut Vec<String>) {
    for node in root.descendants().skip(1) {
        check_contiguity_inner(&node, violations);
    }
}

fn check_contiguity_inner(node: &SyntaxNode, violations: &mut Vec<String>) {
    let children: Vec<NodeOrToken<SyntaxNode, SyntaxToken>> = node.children_with_tokens().collect();
    if children.is_empty() {
        return;
    }

    let parent_range = node.text_range();
    let first_range = range_of(&children[0]);
    if first_range.start() != parent_range.start() {
        violations.push(format!(
            "CONTIG parent {:?} {} starts before first child {}",
            node.kind(),
            u32::from(parent_range.start()),
            u32::from(first_range.start())
        ));
    }

    for pair in children.windows(2) {
        let previous_end = range_of(&pair[0]).end();
        let current_start = range_of(&pair[1]).start();
        if previous_end != current_start {
            violations.push(format!(
                "CONTIG parent {:?}: child ends at {}, next starts at {}",
                node.kind(),
                u32::from(previous_end),
                u32::from(current_start)
            ));
        }
    }

    let last_range = range_of(children.last().expect("invariant: children is not empty"));
    if last_range.end() != parent_range.end() {
        violations.push(format!(
            "CONTIG parent {:?} {} ends after last child {}",
            node.kind(),
            u32::from(parent_range.end()),
            u32::from(last_range.end())
        ));
    }
}

fn range_of(child: &NodeOrToken<SyntaxNode, SyntaxToken>) -> rowan::TextRange {
    match child {
        NodeOrToken::Node(node) => node.text_range(),
        NodeOrToken::Token(token) => token.text_range(),
    }
}

fn check_monotonicity(root: &SyntaxNode, violations: &mut Vec<String>) {
    let tokens: Vec<SyntaxToken> = root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .collect();
    for pair in tokens.windows(2) {
        let previous_end = pair[0].text_range().end();
        let current_start = pair[1].text_range().start();
        if previous_end > current_start {
            violations.push(format!(
                "MONO token {:?} starts at {} before previous end {}",
                pair[1].kind(),
                u32::from(current_start),
                u32::from(previous_end)
            ));
        }
    }
}

fn check_hierarchy(root: &SyntaxNode, violations: &mut Vec<String>) {
    for child in root.descendants().skip(1) {
        let kind = child.kind();
        if kind.is_trivia()
            && let Some(parent) = child.parent()
        {
            violations.push(format!(
                "HIER trivia kind {:?} appears as composite node under {:?}",
                kind,
                parent.kind()
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::SyntaxKind;

    #[test]
    fn strict_check_cst_detects_composite_trivia() {
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(rowan::SyntaxKind(SyntaxKind::CLASS_DECL as u16));
        builder.start_node(rowan::SyntaxKind(SyntaxKind::WHITESPACE as u16));
        builder.token(rowan::SyntaxKind(SyntaxKind::WHITESPACE as u16), " ");
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let violations = validate_cst(&root);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].contains("HIER trivia kind WHITESPACE"));
    }
}
