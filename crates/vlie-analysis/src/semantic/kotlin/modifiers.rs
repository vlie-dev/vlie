// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modifier keywords of a Kotlin declaration.

use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

/// Whether the modifier list of `node` has the modifier `name`.
///
/// Only the list's own tokens are modifiers: an identifier inside one of its
/// annotations, such as an argument, is not.
pub(in crate::semantic) fn has_modifier(node: &SyntaxNode, name: &str) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|list| list.children_with_tokens())
        .filter_map(|c| c.into_token())
        .any(|t| t.text() == name)
}

/// Whether `node` is an `expect` declaration: it or an enclosing classifier
/// carries the modifier. The inherited status follows member declarations,
/// never expressions or executable bodies in recovered source.
pub(super) fn is_expect(node: &SyntaxNode) -> bool {
    node.ancestors()
        .take_while(|ancestor| {
            matches!(
                ancestor.kind(),
                SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::KT_OBJECT_DECL
                    | SyntaxKind::KT_PROPERTY_DECL
                    | SyntaxKind::KT_CLASS_BODY
                    | SyntaxKind::KT_ENUM_ENTRY
            )
        })
        .any(|declaration| has_modifier(&declaration, "expect"))
}
