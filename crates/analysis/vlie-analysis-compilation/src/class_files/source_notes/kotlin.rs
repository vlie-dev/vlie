// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How Kotlin writes an annotation: `@Name(element = value, ...)`, its
//! elements `KT_VALUE_ARG` nodes of a `KT_VALUE_ARG_LIST`, and a nested
//! annotation written as a call, `Inner(...)`, with no `@`.

use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::AnnotationSyntax;

pub(super) struct Kotlin;

/// The value arguments of the entry or call `node`.
fn value_args(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .collect()
}

impl AnnotationSyntax for Kotlin {
    fn annotation_name(&self, node: &SyntaxNode) -> Vec<SmolStr> {
        // `@p.Outer.Name` is one `KT_NAME_REF` for each of its names, beside
        // the arguments.
        let mut out = Vec::new();
        let mut walk = node.preorder_with_tokens();
        while let Some(event) = walk.next() {
            match event {
                rowan::WalkEvent::Enter(rowan::NodeOrToken::Node(child))
                    if matches!(
                        child.kind(),
                        SyntaxKind::KT_TYPE_ARG_LIST | SyntaxKind::KT_VALUE_ARG_LIST
                    ) =>
                {
                    walk.skip_subtree();
                }
                rowan::WalkEvent::Enter(rowan::NodeOrToken::Token(token))
                    if token.kind() == SyntaxKind::IDENT =>
                {
                    out.push(SmolStr::new(vlie_parse_queries::identifier_name(
                        token.text(),
                    )));
                }
                _ => {}
            }
        }
        out
    }

    fn elements(&self, node: &SyntaxNode) -> Vec<SyntaxNode> {
        value_args(node)
    }

    fn may_be_nested(&self, node: &SyntaxNode) -> bool {
        node.kind() == SyntaxKind::KT_CALL_EXPR
    }
}
