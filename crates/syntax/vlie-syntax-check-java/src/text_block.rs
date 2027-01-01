// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J00031 — TrailingWhitespaceInTextBlock
//! J00032 — InconsistentTextBlockIndentation
//!
//! javac's `text-blocks` warnings, off by default. In a suppression
//! annotation, the javac lint category cannot silence them, but Vlie code
//! names can. Both read the block's content as javac's
//! `TextBlockSupport.checkWhitespace` does, before stripping: the
//! indentation that stripping removes is the least of every non-blank line's
//! and the last line's, or none when the content ends with a line terminator
//! (JLS 3.10.6).

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_lexing::lexer::java_cursor::translate_unicode_escapes;
use vlie_lexing::lexer::java_literal::{indent, is_blank, is_white, text_block_content};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{SyntaxNode, SyntaxToken};

/// A text block line that, past the stripped indentation, ends with
/// whitespace, which the stripping removes: whitespace after a line's
/// content, a blank line longer than the indentation, or a closing delimiter
/// line indented deeper than the content.
pub(super) struct TrailingWhitespaceInTextBlock;

/// A text block whose lines indent with different whitespace characters,
/// so stripping removes a different mix of tabs and spaces from each.
pub(super) struct InconsistentTextBlockIndentation;

/// The content of a text block, from after the opening delimiter's line
/// terminator to the closing delimiter, with each line terminator read as
/// `\n`, or `None` for a malformed block. The block's `\uXXXX` escapes are
/// translated first, as javac reads the source (JLS 3.3), so an escaped tab
/// or space indents or trails as one does, and an escaped carriage return
/// ends a line.
fn content(token: &SyntaxToken) -> Option<String> {
    let (chars, _) = translate_unicode_escapes(token.text());
    let text: String = chars.into_iter().collect();
    text_block_content(&text)
}

/// The lines of `content` as Java's `String.split("\\R")` gives them, which
/// drops the empty lines at the end. `\R` matches more than the lexer's line
/// terminators: a vertical tab, a form feed, `\u0085` and the line and
/// paragraph separators split a line too, so `\u000Cx` ends the line before
/// `x` though the lexer reads one line.
fn split_lines(content: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = content
        .split([
            '\n', '\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}',
        ])
        .collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// The indentation stripping removes from `lines`: none when the content
/// ends with a line terminator, otherwise the least of the last line's and
/// every non-blank line's.
fn outdent(content: &str, lines: &[&str]) -> usize {
    if content.ends_with('\n') {
        return 0;
    }
    let last = lines.last().map_or(0, |l| indent(l));
    lines
        .iter()
        .filter(|l| !is_blank(l))
        .map(|l| indent(l))
        .fold(last, usize::min)
}

fn text_blocks(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + '_ {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::TEXT_BLOCK)
}

/// Whether a line keeps text past the stripped indentation that ends with
/// whitespace. javac compares the indentation with the line's length in
/// UTF-16 units; the indentation is whitespace, one unit a character.
fn has_trailing_whitespace(content: &str) -> bool {
    let lines = split_lines(content);
    let outdent = outdent(content, &lines);
    lines.iter().any(|line| {
        outdent < line.encode_utf16().count() && line.chars().last().is_some_and(is_white)
    })
}

/// Whether a non-blank line doesn't start with the last line's first
/// `outdent` characters.
fn has_inconsistent_indentation(content: &str) -> bool {
    let lines = split_lines(content);
    let outdent = outdent(content, &lines);
    let start: String = lines
        .last()
        .map(|l| l.chars().take(outdent).collect())
        .unwrap_or_default();
    lines
        .iter()
        .any(|line| !is_blank(line) && !line.starts_with(&start))
}

macro_rules! text_block_check {
    ($check:ident, $kind:ident, $name:literal, $test:ident) => {
        impl SyntaxCheck for $check {
            fn codes(&self) -> &'static [DiagnosticKind] {
                &[DiagnosticKind::$kind]
            }

            fn name(&self) -> &'static str {
                $name
            }

            fn languages(&self) -> &'static [Language] {
                &[Language::Java]
            }

            fn visit(
                &self,
                node: &SyntaxNode,
                _parent_map: &ParentMap,
                _file: FileId,
                _language: Language,
                out: &mut Vec<Diagnostic>,
            ) {
                if node.kind() != SyntaxKind::LITERAL_EXPR {
                    return;
                }
                for token in text_blocks(node) {
                    vlie_runtime::counters::record_check(DiagnosticKind::$kind);
                    let flagged = content(&token).is_some_and(|content| $test(&content));
                    if flagged {
                        let start = token.text_range().start();
                        out.push(Diagnostic::new(
                            DiagnosticKind::$kind,
                            rowan::TextRange::at(start, rowan::TextSize::from(3)),
                        ));
                    }
                }
            }
        }
    };
}

text_block_check!(
    TrailingWhitespaceInTextBlock,
    TrailingWhitespaceInTextBlock,
    "JTrailingWhitespaceInTextBlock",
    has_trailing_whitespace
);
text_block_check!(
    InconsistentTextBlockIndentation,
    InconsistentTextBlockIndentation,
    "JInconsistentTextBlockIndentation",
    has_inconsistent_indentation
);

#[cfg(test)]
mod tests {
    use super::{has_inconsistent_indentation, has_trailing_whitespace};

    #[test]
    fn stripped_closing_line_and_content_trailers_count() {
        assert!(!has_trailing_whitespace("        x\n        y\n        "));
        assert!(has_trailing_whitespace("        x  \n        "));
        // A closing delimiter indented deeper than the content.
        assert!(has_trailing_whitespace("    x\n        "));
        // Whitespace before a closing delimiter on the content's line.
        assert!(has_trailing_whitespace("        x    "));
        // A blank line longer than the indentation.
        assert!(has_trailing_whitespace("    x\n      \n    x\n    "));
        assert!(!has_trailing_whitespace("    x\n    \n    x\n    "));
        // With the closing delimiter at the line start nothing is stripped,
        // so a blank line of any length trails.
        assert!(has_trailing_whitespace("    \n"));
        assert!(!has_trailing_whitespace("x\n\n"));
        // A form feed or a vertical tab splits a line, as `\R` does.
        assert!(has_trailing_whitespace("      \u{000C}sss\n      "));
        assert!(!has_trailing_whitespace("      \u{000B}\n      "));
        // An escape sequence isn't whitespace before stripping.
        assert!(!has_trailing_whitespace("    x\\t\n    "));
        assert!(!has_inconsistent_indentation(
            "        x\n          y\n        "
        ));
        assert!(has_inconsistent_indentation("        x\n\t\ty\n        "));
    }
}
