// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the token holding the cursor makes of it (SPC-0300): code with a typed
//! prefix, text no name completes in, or a tag of a Java doc comment.

use rowan::{TextRange, TextSize};
use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::token_cache::TokenSnapshot;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use super::ranking::{by_rank, name_score};
use super::{CompletionItem, CompletionKind, Completions, simple_item};

/// What the token holding the cursor makes of it.
pub(super) enum CursorToken {
    /// Code, whose context the tokens before the cursor give.
    Code,
    /// Text the user writes, a string or a comment, where no name completes
    /// (REQ-9314).
    Text,
    /// A block or inline Javadoc tag, excluding the opening punctuation.
    Tag {
        typed: String,
        replace: TextRange,
        tags: &'static [&'static str],
    },
}

/// The block tags of the JDK 25 documentation comment specification, the
/// tags a doc comment's line can start with.
pub(super) const BLOCK_TAGS: &[&str] = &[
    "author",
    "deprecated",
    "exception",
    "hidden",
    "param",
    "provides",
    "return",
    "see",
    "serial",
    "serialData",
    "serialField",
    "since",
    "spec",
    "throws",
    "uses",
    "version",
];

pub(super) const INLINE_TAGS: &[&str] = &[
    "code",
    "docRoot",
    "index",
    "inheritDoc",
    "link",
    "linkplain",
    "literal",
    "return",
    "snippet",
    "summary",
    "systemProperty",
    "value",
];

/// Reads the token that holds `offset`: one that starts before the cursor
/// and ends after it, or ends at it while still open, such as a line comment
/// or a string missing its closing quote. A cursor at a token's start is
/// before it, so the token ending there is the one asked about.
pub(super) fn cursor_token(
    root: &SyntaxNode,
    offset: TextSize,
    lexed: &TokenSnapshot,
) -> CursorToken {
    let kotlin = lexed.language().is_kotlin();
    for token in vlie_parse_queries::positioning::token_at_offset(root, offset) {
        let range = token.text_range();
        if range.start() >= offset || (range.end() == offset && !open_at_end(&token, lexed)) {
            continue;
        }
        return match token.kind() {
            SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::STRING_TEMPLATE_PART
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::TEMPLATE_ENTRY_END
            | SyntaxKind::LINE_COMMENT
            | SyntaxKind::BLOCK_COMMENT => CursorToken::Text,
            // KDoc tags aren't offered, so a Kotlin doc comment is text.
            SyntaxKind::DOC_COMMENT if kotlin => CursorToken::Text,
            SyntaxKind::DOC_COMMENT => doc_tag(&token, offset).unwrap_or(CursorToken::Text),
            _ => CursorToken::Code,
        };
    }
    CursorToken::Code
}

/// Whether a cursor at the end of `token` is still inside it: a line comment
/// runs to the line's end, a Kotlin string's opening quote, text part or
/// `${}` is followed by more of the string, and a block comment or a literal
/// that `lexed` reports as missing its closing delimiter holds the text typed
/// after it.
fn open_at_end(token: &SyntaxToken, lexed: &TokenSnapshot) -> bool {
    use DiagnosticKind as Fault;
    let start = token.text_range().start();
    let mut faults = lexed
        .diagnostics()
        .iter()
        .filter(|fault| fault.range.start() == start)
        .map(|fault| fault.kind);
    match token.kind() {
        SyntaxKind::LINE_COMMENT
        | SyntaxKind::STRING_TEMPLATE_START
        | SyntaxKind::STRING_TEMPLATE_PART
        | SyntaxKind::TEMPLATE_ENTRY_END => true,
        SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => faults.any(|fault| {
            matches!(
                fault,
                Fault::JUnterminatedBlockComment | Fault::KUnterminatedBlockComment
            )
        }),
        SyntaxKind::STRING_LITERAL => faults.any(|fault| {
            matches!(
                fault,
                Fault::JUnterminatedString | Fault::JIllegalLineContinuation
            )
        }),
        SyntaxKind::TEXT_BLOCK => faults.any(|fault| {
            matches!(
                fault,
                Fault::JUnterminatedTextBlock | Fault::JIllegalTextBlockOpen
            )
        }),
        // Any fault can hide that the quote is missing: the lexer reports
        // the first one of a character literal.
        SyntaxKind::CHAR_LITERAL => faults.next().is_some() && !ends_with_quote(token.text()),
        _ => false,
    }
}

/// Whether the character literal `text` ends with its closing quote.
fn ends_with_quote(text: &str) -> bool {
    text.strip_suffix('\'').is_some_and(|body| {
        let escapes = body.chars().rev().take_while(|c| *c == '\\').count();
        !body.is_empty() && escapes % 2 == 0
    })
}

pub(super) fn doc_tag(comment: &SyntaxToken, offset: TextSize) -> Option<CursorToken> {
    let before = comment
        .text()
        .get(..usize::from(offset - comment.text_range().start()))?;
    let (start, typed) = before.rsplit_once('@')?;
    if !typed.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let tags = if start.ends_with('{') {
        INLINE_TAGS
    } else {
        let line = match start.rfind(['\n', '\r']) {
            Some(end) => &start[end + 1..],
            None => start.strip_prefix("/**")?,
        };
        if !line.trim_start().trim_start_matches('*').trim().is_empty() {
            return None;
        }
        BLOCK_TAGS
    };
    let replace = TextRange::new(offset - TextSize::of(typed), offset);
    Some(CursorToken::Tag {
        typed: typed.to_owned(),
        replace,
        tags,
    })
}

pub(super) fn doc_tags(typed: &str, replace: TextRange, tags: &[&str]) -> Completions {
    let lowered = typed.to_lowercase();
    let mut items: Vec<CompletionItem> = tags
        .iter()
        .filter_map(|tag| {
            let score = name_score(tag, typed, &lowered)?;
            Some(CompletionItem {
                score,
                ..simple_item((*tag).to_owned(), CompletionKind::Keyword)
            })
        })
        .collect();
    items.sort_by(by_rank);
    Completions {
        items,
        replace,
        incomplete: false,
    }
}

/// Whether `token` is a word token whose prefix before the cursor can be a
/// typed name or member prefix: an identifier, an alphabetic/underscore
/// keyword, or a boolean/null literal (`true`, `false`, `null`).
pub(super) fn is_word_token(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::IDENT
        || ((token.kind().is_keyword()
            || matches!(
                token.kind(),
                SyntaxKind::BOOL_LITERAL | SyntaxKind::NULL_LITERAL
            ))
            && token.text().chars().all(|c| c.is_alphabetic() || c == '_'))
}

/// The word characters before the cursor and their range.
pub(super) fn typed_prefix(root: &SyntaxNode, offset: TextSize) -> (String, TextRange) {
    match vlie_parse_queries::positioning::token_at_offset(root, offset).left_biased() {
        Some(token) if is_word_token(&token) && token.text_range().start() < offset => {
            let start = token.text_range().start();
            let length = usize::from(offset - start);
            (
                token.text()[..length].trim_start_matches('`').to_owned(),
                TextRange::new(start, offset),
            )
        }
        _ => (String::new(), TextRange::empty(offset)),
    }
}
