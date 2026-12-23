// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How Kotlin writes an annotation: `@Name(element = value, ...)`, its
//! elements `KT_VALUE_ARG` nodes of a `KT_VALUE_ARG_LIST`, and a nested
//! annotation written as a call, `Inner(...)`, with no `@`.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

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
        node.children()
            .find(|c| c.kind() != SyntaxKind::KT_VALUE_ARG_LIST)
            .map(|name| {
                name.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn elements(&self, node: &SyntaxNode) -> Vec<SyntaxNode> {
        value_args(node)
    }

    fn may_be_nested(&self, node: &SyntaxNode) -> bool {
        node.kind() == SyntaxKind::KT_CALL_EXPR
    }
}
