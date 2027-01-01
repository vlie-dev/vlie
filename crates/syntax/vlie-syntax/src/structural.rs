// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The structural CST check that corpus verification and `--strict` share.
//!
//! A tree derives the range of every node and token from the lengths below it,
//! so its ranges are contiguous and ordered by construction. What a parser can
//! get wrong is the kind it gives a node.

use crate::SyntaxNode;

/// Checks that no node below `root` has the kind of a trivia token.
/// Returns every violation as a human-readable message.
pub fn validate_cst(root: &SyntaxNode) -> Vec<String> {
    root.descendants()
        .filter(|node| node.kind().is_trivia())
        .filter_map(|node| {
            Some(format!(
                "HIER trivia kind {:?} appears as composite node under {:?}",
                node.kind(),
                node.parent()?.kind()
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_syntax_kind::SyntaxKind;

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
