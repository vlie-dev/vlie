// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Selection ranges: the chain of syntax ranges that grows a selection
//! (REQ-9846).

use rowan::{NodeOrToken, TextRange, TextSize};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use crate::document::SyntaxDocument;

/// Whether `kind` is a comment of either language.
fn is_comment(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
    )
}

/// A selection node's range without its leading and trailing trivia. It is
/// read from both ends, because a chain asks for every node around an
/// offset, and the outer ones hold the whole file.
fn trimmed(node: &SyntaxNode) -> TextRange {
    let first = node
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia());
    match (first, last_significant(node)) {
        (Some(first), Some(last)) => first.text_range().cover(last.text_range()),
        _ => node.text_range(),
    }
}

/// The last token under `node` that isn't trivia. Rowan's own step to the
/// previous token stops at a node without text, which recovery leaves.
fn last_significant(node: &SyntaxNode) -> Option<SyntaxToken> {
    let mut next = node.last_child_or_token();
    while let Some(element) = next {
        let inner = match &element {
            NodeOrToken::Token(token) if !token.kind().is_trivia() => return Some(token.clone()),
            NodeOrToken::Token(_) => None,
            NodeOrToken::Node(child) => child.last_child_or_token(),
        };
        next = inner.or_else(|| {
            let mut at = element;
            loop {
                if let Some(previous) = at.prev_sibling_or_token() {
                    return Some(previous);
                }
                at = NodeOrToken::Node(at.parent().filter(|parent| parent != node)?);
            }
        });
    }
    None
}

/// For each offset, the ranges that expand the selection from it, innermost
/// first, each strictly larger than the one inside it (REQ-9846).
pub fn selection_ranges(
    db: &dyn Db,
    document: &SyntaxDocument,
    offsets: &[TextSize],
) -> Vec<Vec<TextRange>> {
    let root = document.root(db);
    offsets
        .iter()
        .map(|&offset| {
            let mut ranges: Vec<TextRange> = Vec::new();
            let push = |range: TextRange, ranges: &mut Vec<TextRange>| {
                if ranges
                    .last()
                    .is_none_or(|last| range != *last && range.contains_range(*last))
                {
                    ranges.push(range);
                }
            };
            let offset = offset.min(root.text_range().end());
            let token = vlie_parse_queries::positioning::token_at_offset(&root, offset).right_biased();
            let mut node = match &token {
                Some(token) => {
                    if !token.kind().is_trivia() || is_comment(token.kind()) {
                        push(token.text_range(), &mut ranges);
                    }
                    token.parent()
                }
                None => Some(root.clone()),
            };
            while let Some(current) = node {
                if current == root {
                    push(root.text_range(), &mut ranges);
                    break;
                }
                // A node's range leaves out its leading comment, so one
                // around a position in that comment covers it too, and every
                // range contains the position (REQ-9846).
                // At whitespace or past the last token, the innermost node
                // is trimmed away from the position, so it covers it too.
                let range = match ranges.last() {
                    Some(&inner) => trimmed(&current).cover(inner),
                    None => trimmed(&current).cover_offset(offset),
                };
                push(range, &mut ranges);
                node = current.parent();
            }
            ranges
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_core::Language;
    use vlie_salsa::TestDb;

    fn java(text: &str) -> (TestDb, SyntaxDocument) {
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        (db, SyntaxDocument::File(file))
    }

    fn offset(text: &str, needle: &str) -> TextSize {
        TextSize::from(text.find(needle).unwrap() as u32)
    }

    /// REQ-9846: each range strictly contains the one before it.
    #[test]
    fn selection_ranges_grow_strictly() {
        let text = "  class A { void f() { int x = 1 + 2; } }\n";
        let (db, file) = java(text);
        let chains = selection_ranges(db.db(), &file, &[offset(text, "1 +")]);
        let chain = &chains[0];
        assert_eq!(&text[chain[0]], "1");
        for pair in chain.windows(2) {
            assert!(pair[1].contains_range(pair[0]) && pair[1] != pair[0]);
        }
        assert_eq!(&text[*chain.last().unwrap()], text);
    }

    /// BUG-0923: a position in a comment gets ranges that each contain it,
    /// the comment first (REQ-9846).
    #[test]
    fn a_selection_in_a_comment_contains_the_position() {
        let text = "class A {\n  /** Runs it. */\n  void run() {}\n  // note\n  int x;\n}";
        let (db, file) = java(text);
        for needle in ["Runs", "note"] {
            let at = offset(text, needle);
            let chain = &selection_ranges(db.db(), &file, &[at])[0];
            assert!(text[chain[0]].contains(needle), "{needle}: {chain:?}");
            for pair in chain.windows(2) {
                assert!(pair[1].contains_range(pair[0]) && pair[1] != pair[0]);
            }
            assert!(chain.iter().all(|r| r.contains(at)), "{needle}: {chain:?}");
        }
    }

    /// REQ-9846: the outermost range keeps the file's own trivia.
    #[test]
    fn the_outermost_selection_keeps_file_trivia() {
        let text = "\n// head\nclass A {}\n\n";
        let (db, file) = java(text);
        let chain = &selection_ranges(db.db(), &file, &[offset(text, "A {")])[0];
        assert_eq!(&text[*chain.last().unwrap()], text);
    }

    /// A range ends at its node's last token that isn't trivia, past the
    /// comments, blank lines and empty recovery nodes at its end.
    #[test]
    fn a_selection_leaves_out_what_trails_it() {
        let text = "class A {\n  void f() { g( }\n\n  // tail\n  /* more */\n}\n// after\n";
        let (db, file) = java(text);
        let root = file.root(db.db());
        for node in root.descendants() {
            let mut tokens = node
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .filter(|token| !token.kind().is_trivia());
            let expected = tokens.next().map_or(node.text_range(), |first| {
                let last = tokens.last().unwrap_or_else(|| first.clone());
                first.text_range().cover(last.text_range())
            });
            assert_eq!(trimmed(&node), expected, "{node:?}");
        }
    }

    /// REQ-9846: Kotlin ranges grow strictly from the token to the file.
    #[test]
    fn kotlin_selections_grow_strictly() {
        let text = "// head\nclass A {\n  fun f() { val x = listOf(1, 2).map { it + 1 } }\n}\n";
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_at("A.kt", text, Language::Kotlin).0);
        let chain = &selection_ranges(db.db(), &file, &[offset(text, "+ 1")])[0];
        assert_eq!(&text[chain[0]], "+");
        assert!(chain.len() > 4, "{chain:?}");
        for pair in chain.windows(2) {
            assert!(pair[1].contains_range(pair[0]) && pair[1] != pair[0]);
        }
        assert!(chain.iter().any(|r| text[*r].starts_with("it + 1")));
        assert_eq!(&text[*chain.last().unwrap()], text);
    }
}
