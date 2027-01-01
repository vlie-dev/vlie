// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How Java writes an annotation: `@Name(element = value, ...)`, its
//! elements `ANNOTATION_ELEM` nodes and a nested annotation `@Inner(...)`.

use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::AnnotationSyntax;

pub(super) struct Java;

impl AnnotationSyntax for Java {
    fn annotation_name(&self, node: &SyntaxNode) -> Vec<SmolStr> {
        node.children()
            .find(|c| c.kind() == SyntaxKind::NAME_REF)
            .map(|name| {
                name.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| SmolStr::new(t.text()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn elements(&self, node: &SyntaxNode) -> Vec<SyntaxNode> {
        node.children()
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
            .collect()
    }

    fn may_be_nested(&self, node: &SyntaxNode) -> bool {
        node.kind() == SyntaxKind::ANNOTATION
    }
}
