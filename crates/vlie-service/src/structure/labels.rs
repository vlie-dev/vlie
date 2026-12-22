// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Label targets follow the nesting of labeled statements and expressions.

use rowan::{TextRange, TextSize};
use vlie_common::SyntaxKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::Db;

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
        .filter(|t| t.kind() == SyntaxKind::IDENT && t.text() == token.text())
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
/// No function is needed to start the search, so initializers, accessors and
/// script statements obey the same rule as methods.
fn label_target(token: &SyntaxToken) -> Option<SyntaxNode> {
    use SyntaxKind::*;
    let mut node = token.parent()?;
    if matches!(node.kind(), NAME | NAME_REF | KT_NAME | KT_NAME_REF) {
        node = node.parent()?;
    }
    if !matches!(
        node.kind(),
        LABELED_STMT | KT_LABELED_EXPR | BREAK_STMT | CONTINUE_STMT | KT_LABEL
    ) || label_name(&node).as_ref() != Some(token)
    {
        return None;
    }
    for ancestor in node.ancestors() {
        match ancestor.kind() {
            LABELED_STMT | KT_LABELED_EXPR
                if label_name(&ancestor).is_some_and(|t| t.text() == token.text()) =>
            {
                return Some(ancestor);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn at(text: &str, needle: &str) -> TextSize {
        TextSize::from(text.find(needle).unwrap() as u32)
    }

    /// REQ-9851: a value named like the label is not a use of the label, and
    /// sequential same-named Java labels stay apart.
    #[test]
    fn labels_ignore_same_named_values_and_separate_siblings() {
        let text = "fun f(x: Int) { x@ run { return@x x } }";
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_kotlin(text).0);
        let found = linked_label_ranges(db.db(), &file, at(text, "x@"));
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|r| !text[*r].is_empty()));
        assert_eq!(found[1].start(), at(text, "x x"));
        let text = "class A { void f() { a: for (;;) { break a; } a: for (;;) { continue a; } } }";
        let (db, file) = {
            let mut db = TestDb::new();
            let file = SyntaxDocument::File(db.add_java(text).0);
            (db, file)
        };
        let found = linked_label_ranges(db.db(), &file, at(text, "a:"));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[1].start(), at(text, "a; }"));
    }
}
