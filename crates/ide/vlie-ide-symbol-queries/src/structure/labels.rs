// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Label targets follow the nesting of labeled statements and expressions.

use rowan::{TextRange, TextSize};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use crate::document::SyntaxDocument;
use crate::navigation::identifier_at;

/// The declaration and every jump bound to the label at `offset` (REQ-9851).
pub fn linked_label_ranges(
    db: &dyn Db,
    document: &SyntaxDocument,
    offset: TextSize,
) -> Vec<TextRange> {
    let root = document.root(db);
    if offset > root.text_range().end() {
        return Vec::new();
    }
    let Some(token) = identifier_at(&root, offset) else {
        return Vec::new();
    };
    let Some(target) = label_target(&token) else {
        return Vec::new();
    };
    target
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT && crate::navigation::same_name(t, &token))
        .filter(|t| label_target(t).as_ref() == Some(&target))
        .map(|t| t.text_range())
        .collect()
}

fn label_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    use SyntaxKind::*;
    let wrapper = node
        .children()
        .find(|c| matches!(c.kind(), NAME | NAME_REF | KT_NAME | KT_NAME_REF));
    wrapper
        .as_ref()
        .unwrap_or(node)
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|token| token.kind() == IDENT)
}

/// Like the syntax validators, bind to the closest enclosing declaration.
/// No function is needed to start the search, so initializers and accessors
/// obey the same rule as methods, and so do a script's top-level statements.
fn label_target(token: &SyntaxToken) -> Option<SyntaxNode> {
    use SyntaxKind::*;
    let mut node = token.parent()?;
    if matches!(node.kind(), NAME | NAME_REF | KT_NAME | KT_NAME_REF) {
        node = node.parent()?;
    }
    if !matches!(
        node.kind(),
        LABELED_STMT | KT_LABELED_EXPR | BREAK_STMT | CONTINUE_STMT | KT_LABEL | KT_THIS_EXPR
    ) || label_name(&node).as_ref() != Some(token)
    {
        return None;
    }
    // `this@label` names the receiver of a labeled lambda and may reach it
    // across any function or class boundary in between; a `this@` without a
    // labeled lambda around it names a class or an extension receiver, which
    // carries no label declaration to link.
    let reaches_across = node.kind() == KT_THIS_EXPR;
    for ancestor in node.ancestors() {
        match ancestor.kind() {
            LABELED_STMT | KT_LABELED_EXPR
                if label_name(&ancestor)
                    .is_some_and(|t| crate::navigation::same_name(&t, token)) =>
            {
                return Some(ancestor);
            }
            _ if reaches_across => {}
            METHOD_DECL
            | CONSTRUCTOR_DECL
            | LAMBDA_EXPR
            | CLASS_BODY
            | ENUM_BODY
            | KT_CLASS_BODY
            | KT_FUN_DECL
            | KT_ANONYMOUS_FUN_EXPR
            | KT_GETTER
            | KT_SETTER
            | KT_SECONDARY_CONSTRUCTOR
            | KT_INIT_BLOCK => return None,
            _ => {}
        }
    }
    None
}
