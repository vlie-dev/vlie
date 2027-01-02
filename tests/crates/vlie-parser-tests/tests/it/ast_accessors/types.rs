// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Common accessor table representation.

use vlie_syntax::parser::{AstNode, SyntaxNode, SyntaxToken};

/// An accessor: its method, what it reads as the grammar names it, and a call
/// of it on a node.
type Accessor<T> = (&'static str, &'static str, fn(&SyntaxNode) -> T);

/// The accessors of a node type.
pub(super) struct Node {
    /// The node's name in the grammar.
    pub(super) name: &'static str,
    /// The accessors of children, each with the name of its slot.
    pub(super) children: &'static [Accessor<Vec<SyntaxNode>>],
    /// The accessors of tokens, each with its token.
    pub(super) tokens: &'static [Accessor<Option<SyntaxToken>>],
}

/// What an accessor of one child returned.
pub(super) fn one<N: AstNode>(child: Option<Option<N>>) -> Vec<SyntaxNode> {
    all(child)
}

/// What an accessor of a list returned.
pub(super) fn all<N: AstNode>(children: Option<impl IntoIterator<Item = N>>) -> Vec<SyntaxNode> {
    children
        .into_iter()
        .flatten()
        .map(|child| child.syntax().clone())
        .collect()
}
