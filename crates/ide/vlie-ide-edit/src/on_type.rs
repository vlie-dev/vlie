// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Indentation as the user types, for `textDocument/onTypeFormatting`,
//! backed by `vlie-formatter` (`REQ-9860`, `REQ-9972`).
//!
//! Derives the affected line's indentation from [`vlie_formatter::line_indentation`]
//! using the editor's formatting options, falling back to open-bracket depth when
//! the cursor lies inside an unclosed `ERROR` recovery region. Lines starting
//! inside string literals, text blocks, raw strings, or comments are left
//! untouched.

use rowan::{TextRange, TextSize};
use vlie_formatter::{FormatOptions, IndentStyle};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use crate::document::SyntaxDocument;

/// The edit that indents the line a keystroke affected: the line `offset`
/// is on after a newline, a `;`, or a `}` typed first on its line.
/// Uses the same tab width and line width as full formatting. Returns `None`
/// when the line already has its indentation, or when `}` follows other text
/// on its line, whose indentation the brace doesn't decide, or when the line
/// starts inside a token, such as a text block, a raw string or a doc comment,
/// whose leading whitespace is its own text.
pub fn indent_edit(
    db: &dyn Db,
    document: &SyntaxDocument,
    offset: TextSize,
    typed: &str,
    options: &FormatOptions,
) -> Option<(TextRange, String)> {
    if matches!(document, SyntaxDocument::Library(_)) {
        return None;
    }
    let root = document.root(db);
    let text = document.text(db);
    let offset = usize::from(offset).min(text.len());
    let line_start = text.get(..offset)?.rfind('\n').map_or(0, |at| at + 1);
    let line = &text[line_start..];
    let line_end = line.find('\n').unwrap_or(line.len());
    let line = &line[..line_end];
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent_len..];
    if typed == "}" && !rest.starts_with('}') {
        return None;
    }
    let start = TextSize::try_from(line_start).ok()?;
    if let Some(token) =
        vlie_parse_queries::positioning::token_at_offset(&root, start).right_biased()
        && token.text_range().start() < start
        && !matches!(token.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE)
    {
        if typed != "\n" || token.kind() != SyntaxKind::DOC_COMMENT || rest.starts_with('*') {
            return None;
        }
        let previous = text
            .get(..line_start.checked_sub(1)?)?
            .rsplit('\n')
            .next()?;
        let body = previous.trim_start_matches([' ', '\t']);
        let padding = &previous[..previous.len() - body.len()];
        let extra = if body.starts_with("/**") { " " } else { "" };
        let indent = TextRange::at(start, TextSize::try_from(indent_len).ok()?);
        return Some((indent, format!("{padding}{extra}* ")));
    }

    let wanted =
        vlie_formatter::line_indentation(&root, &text, start, document.language(db), options)
            .unwrap_or_else(|| {
                let depth = open_brackets_before(&root, start);
                let closes = rest.starts_with(['}', ')', ']']);
                let level = depth.saturating_sub(usize::from(closes));
                match options.indent_style {
                    IndentStyle::Tabs => "\t".repeat(level),
                    IndentStyle::Spaces => {
                        " ".repeat(level * usize::from(options.indent_width.max(1)))
                    }
                }
            });

    let current = &line[..indent_len];
    if current == wanted {
        return None;
    }
    let indent_size = TextSize::try_from(indent_len).ok()?;
    Some((TextRange::new(start, start + indent_size), wanted))
}

/// How many brackets open before `at` are still open there.
fn open_brackets_before(root: &SyntaxNode, at: TextSize) -> usize {
    let mut depth = 0usize;
    for token in root
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
    {
        if token.text_range().end() > at {
            break;
        }
        match token.kind() {
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_BRACE | SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    depth
}
