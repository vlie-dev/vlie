// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::parser::{SyntaxNode, SyntaxToken};

pub(crate) fn find_first_diff(source: &str, reconstructed: &str) -> Option<usize> {
    let source_bytes = source.as_bytes();
    let reconstructed_bytes = reconstructed.as_bytes();
    for index in 0..source_bytes.len().min(reconstructed_bytes.len()) {
        if source_bytes[index] != reconstructed_bytes[index] {
            return Some(index);
        }
    }
    if source_bytes.len() != reconstructed_bytes.len() {
        return Some(source_bytes.len().min(reconstructed_bytes.len()));
    }
    None
}

pub(crate) fn panic_to_string(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|value| value.to_string())
        })
        .unwrap_or_else(|| "unknown panic".to_string())
}

pub(crate) fn check_contiguity(root: &SyntaxNode, violations: &mut Vec<String>) {
    for child in root.children() {
        check_contiguity_inner(&child, violations);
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

    for child in node.children() {
        check_contiguity_inner(&child, violations);
    }
}

fn range_of(child: &NodeOrToken<SyntaxNode, SyntaxToken>) -> rowan::TextRange {
    match child {
        NodeOrToken::Node(node) => node.text_range(),
        NodeOrToken::Token(token) => token.text_range(),
    }
}

pub(crate) fn check_monotonicity(root: &SyntaxNode, violations: &mut Vec<String>) {
    let tokens = collect_tokens(root);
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

fn collect_tokens(node: &SyntaxNode) -> Vec<SyntaxToken> {
    let mut tokens = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(node) => tokens.extend(collect_tokens(&node)),
            NodeOrToken::Token(token) => tokens.push(token),
        }
    }
    tokens
}

pub(crate) fn check_hierarchy(root: &SyntaxNode, violations: &mut Vec<String>) {
    check_hierarchy_inner(root, violations);
}

fn check_hierarchy_inner(node: &SyntaxNode, violations: &mut Vec<String>) {
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(child_node) => {
                let kind = child_node.kind();
                if kind.is_trivia() {
                    violations.push(format!(
                        "HIER trivia kind {:?} appears as composite node under {:?}",
                        kind,
                        node.kind()
                    ));
                }
                check_hierarchy_inner(&child_node, violations);
            }
            NodeOrToken::Token(token) => {
                if token.kind() == SyntaxKind::ERROR {
                    continue;
                }
            }
        }
    }
}
