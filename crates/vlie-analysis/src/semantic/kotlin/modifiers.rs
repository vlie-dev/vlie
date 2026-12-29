// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modifier keywords of a Kotlin declaration.

use rowan::TextRange;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

/// Whether the modifier list of `node` has the modifier `name`.
///
/// Only the list's own tokens are modifiers: an identifier inside one of its
/// annotations, such as an argument, is not.
pub(crate) fn has_modifier(node: &SyntaxNode, name: &str) -> bool {
    modifier_range(node, name).is_some()
}

/// The range of the modifier `name` of `node`, where kotlinc reports what is
/// wrong with it.
pub(crate) fn modifier_range(node: &SyntaxNode, name: &str) -> Option<TextRange> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|list| list.children_with_tokens())
        .filter_map(|c| c.into_token())
        .find(|t| t.text() == name)
        .map(|t| t.text_range())
}
