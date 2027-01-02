// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slot classification for Kotlin loop headers and bodies.
//!
//! A loop's condition (`while (cond)`, `do ... while (cond)`) and iterable
//! (`for (x in iter)`) require values, while its body is a statement. Loop
//! header slots are delimited by their opening token (`(` for `while` and
//! `do`-`while`; `(` followed by `in` for `for`) and their closing `)`. When
//! `)` is absent, only the first direct child after the opener occupies the
//! header slot; recovered placeholders such as `ERROR` or an assignment node
//! still consume that slot so a following loop body is never misclassified as
//! a header expression.

use rowan::{NodeOrToken, TextSize};
use vlie_syntax::parser::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

/// Returns `true` when `child` occupies the value-requiring header slot of a
/// Kotlin loop (`while` condition, `do`-`while` condition, or `for` iterable),
/// and `false` for loop bodies, loop variables, error placeholders, detached
/// nodes, or non-loop parents.
#[must_use]
pub fn is_loop_header_expr(parent: &SyntaxNode, child: &SyntaxNode) -> bool {
    if child.parent().as_ref() != Some(parent) || child.kind() == SyntaxKind::ERROR {
        return false;
    }
    match parent.kind() {
        SyntaxKind::KT_WHILE_STMT => {
            let Some(lparen) = direct_token(parent, SyntaxKind::L_PAREN) else {
                return false;
            };
            is_in_delimited_slot(parent, child, &lparen)
        }
        SyntaxKind::KT_DO_WHILE_STMT => {
            let Some(while_kw) = direct_token(parent, SyntaxKind::KT_WHILE_KW) else {
                return false;
            };
            let Some(lparen) =
                token_after(parent, SyntaxKind::L_PAREN, while_kw.text_range().end())
            else {
                return false;
            };
            is_in_delimited_slot(parent, child, &lparen)
        }
        SyntaxKind::KT_FOR_STMT => {
            if matches!(
                child.kind(),
                SyntaxKind::KT_PARAM | SyntaxKind::KT_DESTRUCTURING_DECL
            ) {
                return false;
            }
            let Some(lparen) = direct_token(parent, SyntaxKind::L_PAREN) else {
                return false;
            };
            let Some(in_kw) = token_after(parent, SyntaxKind::KT_IN_KW, lparen.text_range().end())
            else {
                return false;
            };
            is_in_delimited_slot(parent, child, &in_kw)
        }
        _ => false,
    }
}

/// First direct child token of `parent` with `kind`.
fn direct_token(parent: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    parent
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == kind)
}

/// First direct child token of `parent` with `kind` starting at or after `offset`.
fn token_after(parent: &SyntaxNode, kind: SyntaxKind, offset: TextSize) -> Option<SyntaxToken> {
    parent
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == kind && token.text_range().start() >= offset)
}

/// Whether `child` stands in the header slot opened by `opener`: between
/// `opener` and the matching `R_PAREN` when present, or the first direct child
/// node after `opener` when `R_PAREN` is missing.
fn is_in_delimited_slot(parent: &SyntaxNode, child: &SyntaxNode, opener: &SyntaxToken) -> bool {
    let start = opener.text_range().end();
    if let Some(rparen) = token_after(parent, SyntaxKind::R_PAREN, start) {
        return child.text_range().start() >= start
            && child.text_range().end() <= rparen.text_range().start();
    }
    parent
        .children()
        .find(|c| c.text_range().start() >= start)
        .as_ref()
        == Some(child)
}
