// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory recovery trees shared by both AST companions.

use rowan::GreenNodeBuilder;
use vlie_syntax::parser::{SyntaxNode, VlieLang};
use vlie_syntax_kind::SyntaxKind;

use super::Node;

pub(super) fn check(nodes: &[Node]) {
    let kinds: Vec<_> = (0..=u16::MAX).filter_map(SyntaxKind::from_raw).collect();
    let concrete: Vec<_> = nodes
        .iter()
        .map(|node| {
            kinds
                .iter()
                .copied()
                .find(|kind| kind.name().replace('_', "").eq_ignore_ascii_case(node.name))
                .unwrap_or_else(|| panic!("missing kind for {}", node.name))
        })
        .collect();
    for (node, kind) in nodes.iter().zip(concrete.iter().copied()) {
        for wrapped in [false, true] {
            let mut builder = GreenNodeBuilder::new();
            builder.start_node(VlieLang::kind_to_raw(kind));
            if wrapped {
                builder.start_node(VlieLang::kind_to_raw(SyntaxKind::ERROR));
                for child in &concrete {
                    builder.start_node(VlieLang::kind_to_raw(*child));
                    builder.finish_node();
                }
                // All token kinds precede the first composite node kind.
                for token in kinds
                    .iter()
                    .copied()
                    .take_while(|kind| *kind < SyntaxKind::SOURCE_FILE)
                {
                    builder.token(VlieLang::kind_to_raw(token), token.name());
                }
                // Contextual keyword accessors match identifier text.
                for (_, text, _) in node.tokens {
                    builder.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), text);
                }
                builder.finish_node();
            }
            builder.finish_node();
            let root = SyntaxNode::new_root(builder.finish());
            for (method, slot, read) in node.children {
                assert!(read(&root).is_empty(), "{}.{} ({slot})", node.name, method);
            }
            for (method, token, read) in node.tokens {
                assert!(read(&root).is_none(), "{}.{} ({token})", node.name, method);
            }
        }
    }
}
