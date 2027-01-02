// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What stands before a file's first declaration, and which declaration of
//! the header a comment belongs to.

use rowan::{NodeOrToken, TextRange, TextSize};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

/// The tokens of a file down to the first code after its last import, which
/// tell the comments on the line of an import from the code there.
pub(super) struct Header {
    tokens: Vec<SyntaxToken>,
    /// Where each import starts, in source order.
    imports: Vec<TextSize>,
}

impl Header {
    /// The header of the file `root`, whose imports are at `imports` and whose
    /// package declaration ends at `package_end`. `open` tells whether a
    /// comment that ends the file misses its own end.
    pub(super) fn new(
        root: &SyntaxNode,
        imports: &[TextRange],
        package_end: TextSize,
        open: &dyn Fn() -> bool,
    ) -> Self {
        let end = imports.last().map_or(package_end, |last| last.end());
        let mut tokens = Vec::new();
        // `first_token` and `next_token` stop at an empty node.
        for token in root
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
        {
            // Nothing can stand after a comment without an end.
            let last = token.text_range().end() == root.text_range().end();
            if last && is_comment(&token) && open() {
                break;
            }
            let past = token.text_range().start() >= end && !token.kind().is_trivia();
            tokens.push(token);
            if past {
                break;
            }
        }
        Header {
            tokens,
            imports: imports.iter().map(|import| import.start()).collect(),
        }
    }

    /// Where the declaration that ends at `end` leaves its line: past the
    /// comments that start on the line, which belong to the declaration
    /// however many lines they cover. The documentation of the code below
    /// belongs to that code.
    pub(super) fn after_comments(&self, end: TextSize) -> TextSize {
        let from = self
            .tokens
            .partition_point(|token| token.text_range().start() < end);
        let mut after = end;
        for (n, token) in self.tokens.iter().enumerate().skip(from) {
            if token.kind() == SyntaxKind::DOC_COMMENT && self.documents_code(n) {
                break;
            }
            if is_comment(token) {
                after = token.text_range().end();
            } else if !is_space(token) {
                break;
            }
        }
        after
    }

    /// Where the comments start that stand before the import at `start` on
    /// its line, or `start` when there are none. Those after other code on
    /// the line belong to that code.
    fn before_comments(&self, start: TextSize) -> TextSize {
        let to = self
            .tokens
            .partition_point(|token| token.text_range().start() < start);
        let mut before = start;
        for token in self.tokens[..to].iter().rev() {
            if is_comment(token) {
                before = token.text_range().start();
            } else if !token.kind().is_trivia() {
                return start;
            } else if !is_space(token) {
                break;
            }
        }
        before
    }

    /// `statement` with the comments before and after it on its line.
    pub(super) fn commented(&self, statement: TextRange) -> TextRange {
        TextRange::new(
            self.before_comments(statement.start()),
            self.after_comments(statement.end()),
        )
    }

    /// Whether the code after the doc comment at `index` is a declaration and
    /// no import.
    fn documents_code(&self, index: usize) -> bool {
        self.tokens[index..]
            .iter()
            .find(|token| !token.kind().is_trivia())
            .is_some_and(|token| {
                self.imports
                    .binary_search(&token.text_range().start())
                    .is_err()
            })
    }
}

/// Whether `token` is a comment of any kind.
pub(super) fn is_comment(token: &SyntaxToken) -> bool {
    matches!(
        token.kind(),
        SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
    )
}

/// Whether `token` is whitespace that stays on its line.
fn is_space(token: &SyntaxToken) -> bool {
    matches!(token.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE)
        && !token.text().contains(['\n', '\r'])
}

/// Where the file's header ends, which a package declaration or an import
/// added to a file with neither goes after: past a shebang, a Kotlin
/// file's `@file:` annotations and the comments a blank line sets off from
/// what follows them; `None` when the file starts with its first
/// declaration. A comment with no blank line after it, or a doc comment,
/// belongs to the declaration below it, so the header ends before it.
pub fn header_end(root: &SyntaxNode, text: &str) -> Option<TextSize> {
    let mut end: Option<TextSize> = None;
    // Every token in order; `first_token` stops at an empty leading node.
    let tokens = root
        .descendants_with_tokens()
        .filter_map(|element| element.into_token());
    for current in tokens {
        if end.is_some_and(|end| current.text_range().start() < end) {
            continue;
        }
        match current.kind() {
            SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE => {}
            SyntaxKind::SHEBANG => end = Some(current.text_range().end()),
            SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT => {
                let after = usize::from(current.text_range().end());
                let rest = text.get(after..).unwrap_or_default();
                let trimmed = rest.trim_start();
                let gap = &rest[..rest.len() - trimmed.len()];
                if gap.matches('\n').count() >= 2 || trimmed.is_empty() {
                    end = Some(current.text_range().end());
                } else if trimmed.starts_with("//")
                    || (trimmed.starts_with("/*") && !trimmed.starts_with("/**"))
                {
                    // Another non-doc comment immediately follows in the same block.
                } else {
                    break;
                }
            }
            SyntaxKind::AT => {
                let Some(annotation) = file_annotation(&current) else {
                    break;
                };
                end = Some(annotation.text_range().end());
            }
            _ => break,
        }
    }
    end
}

/// The Kotlin `@file:` annotation whose `@` is `at`.
fn file_annotation(at: &SyntaxToken) -> Option<SyntaxNode> {
    let mut next = at.next_token();
    let mut significant = std::iter::from_fn(|| {
        while let Some(token) = next.take() {
            next = token.next_token();
            if !token.kind().is_trivia() {
                return Some(token);
            }
        }
        None
    });
    let target = significant.next()?;
    let colon = significant.next()?;
    if target.text() != "file" || colon.kind() != SyntaxKind::COLON {
        return None;
    }
    at.parent_ancestors()
        .find(|n| n.kind() == SyntaxKind::KT_ANNOTATION)
}
