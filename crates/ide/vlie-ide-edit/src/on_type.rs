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
    if let Some(token) = vlie_parse_queries::positioning::token_at_offset(&root, start).right_biased()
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn edit(java: bool, text: &str, cursor: &str, typed: &str) -> Option<(TextRange, String)> {
        let mut db = TestDb::new();
        let file = if java {
            db.add_java(text).0
        } else {
            db.add_kotlin(text).0
        };
        let offset = TextSize::from((text.find(cursor).unwrap() + cursor.len()) as u32);
        indent_edit(
            db.db(),
            &SyntaxDocument::File(file),
            offset,
            typed,
            &FormatOptions::default(),
        )
    }

    /// REQ-9972: a newline after an opening brace indents the new line one
    /// level deeper, in Java and in Kotlin.
    #[test]
    fn a_newline_after_a_brace_indents_one_level() {
        let java = "class A {\n    void run() {\n\n    }\n}\n";
        assert_eq!(
            edit(true, java, "void run() {\n", "\n"),
            Some((
                TextRange::new(TextSize::from(27), TextSize::from(27)),
                "        ".to_owned()
            ))
        );
        let kotlin = "class A {\n    fun run() {\n\n    }\n}\n";
        assert_eq!(
            edit(false, kotlin, "fun run() {\n", "\n").map(|(_, indent)| indent),
            Some("        ".to_owned())
        );
    }

    /// REQ-9972: a `}` typed first on its line dedents it to its `{`'s
    /// level, and one typed after other text changes nothing.
    #[test]
    fn a_closing_brace_dedents_its_line() {
        let java = "class A {\n    void run() {\n        }\n}\n";
        assert_eq!(
            edit(true, java, "        }", "}"),
            Some((
                TextRange::new(TextSize::from(27), TextSize::from(35)),
                "    ".to_owned()
            ))
        );
        let after_text = "class A { void run() { int x = 1; } }\n";
        assert_eq!(edit(true, after_text, "1; }", "}"), None);
    }

    /// A bracket inside a string or a comment opens nothing.
    #[test]
    fn brackets_in_strings_and_comments_count_for_nothing() {
        let java = "class A {\n    String s = \"{{\"; // (\n\n}\n";
        assert_eq!(
            edit(true, java, "// (\n", "\n").map(|(_, indent)| indent),
            Some("    ".to_owned())
        );
    }

    /// A line inside a text block, a raw string or a doc comment keeps its
    /// whitespace, which is the literal's or the comment's own text.
    #[test]
    fn a_line_inside_a_string_or_a_comment_gets_no_edit() {
        let block = "class A {\n    String s = \"\"\"\n\n        text\"\"\";\n}\n";
        assert_eq!(edit(true, block, "\"\"\"\n", "\n"), None);
        let doc = "class A {\n    /**\n     * \n     */\n    void run() {}\n}\n";
        assert_eq!(edit(true, doc, "/**\n", "\n"), None);
        let raw = "fun f() {\n    val s = \"\"\"\n\n    x\"\"\"\n}\n";
        assert_eq!(edit(false, raw, "\"\"\"\n", "\n"), None);
    }

    #[test]
    fn newlines_continue_javadoc_and_kdoc_without_duplicating_stars() {
        for java in [true, false] {
            let text = "\t/** hello\n\n\t */";
            let (range, replacement) = edit(java, text, "hello\n", "\n").unwrap();
            assert!(range.is_empty());
            assert_eq!(replacement, "\t * ");
            let text = "/**\n   * hello\n  world\n */";
            let (range, replacement) = edit(java, text, "hello\n", "\n").unwrap();
            assert_eq!(&text[range], "  ");
            assert_eq!(replacement, "   * ");
            assert_eq!(edit(java, "/**\n */", "/**\n", "\n"), None);
            assert_eq!(edit(java, "/*\n\n */", "/*\n", "\n"), None);
        }
    }

    /// A line that already has its indentation gets no edit.
    #[test]
    fn a_line_already_indented_gets_no_edit() {
        let java = "class A {\n    \n}\n";
        assert_eq!(edit(true, java, "class A {\n", "\n"), None);
    }

    /// REQ-9860: typing `;` re-indents only the statement's line to match the
    /// formatter without touching neighboring lines.
    #[test]
    fn typing_semicolon_indents_the_statement_line() {
        let java = "class A {\n    void run() {\nint x = 1;\n    }\n}\n";
        let result = edit(true, java, "int x = 1;", ";");
        assert_eq!(
            result,
            Some((
                TextRange::new(TextSize::from(27), TextSize::from(27)),
                "        ".to_owned(),
            ))
        );
    }
}
