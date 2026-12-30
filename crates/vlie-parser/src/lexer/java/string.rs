// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::super::java_cursor::JavaCursor;
use vlie_common::{DiagnosticKind, SyntaxKind};

pub(super) fn lex_char_literal(
    cursor: &mut JavaCursor<'_>,
) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // opening '
    let mut diag = None;

    // A line terminator right after the opening quote is the literal's
    // character, and a closing quote on the next line still closes it, as
    // javac reads `'⏎'`: one fault, and no second literal from that quote.
    if cursor.first() == '\n' || cursor.first() == '\r' {
        cursor.advance();
        if cursor.first() == '\'' {
            cursor.advance();
        }
        return (
            SyntaxKind::CHAR_LITERAL,
            Some(DiagnosticKind::JIllegalLineEndInCharLit),
        );
    }

    if cursor.is_eof() {
        return (
            SyntaxKind::CHAR_LITERAL,
            Some(DiagnosticKind::JUnterminatedString),
        );
    }

    if cursor.first() == '\\' {
        cursor.advance(); // backslash
        let escape_diag = lex_escape(cursor);
        if let Some(kind) = escape_diag {
            diag = Some(kind);
        }
    } else if cursor.first() == '\'' {
        diag = Some(DiagnosticKind::JEmptyCharLiteral);
    } else {
        let ch = cursor.advance(); // the character
        // E0062 — MultipleSurrogates: char literal contains supplementary char (> 1 UTF-16 code unit)
        if ch.len_utf16() > 1 {
            diag = Some(DiagnosticKind::JMultipleSurrogates);
        }
    }

    // Expect closing quote
    if cursor.first() == '\'' {
        cursor.advance();
    } else if diag.is_none() {
        // javac ends the literal after its one character, so what follows,
        // the closing quote of `'ab'` included, reads as tokens of its own.
        diag = Some(DiagnosticKind::JUnterminatedString);
    } else {
        // A character already reported: the rest up to the closing quote or
        // the end of the line belongs to it.
        while !cursor.is_eof()
            && cursor.first() != '\''
            && cursor.first() != '\n'
            && cursor.first() != '\r'
        {
            cursor.advance();
        }
        if cursor.first() == '\'' {
            cursor.advance();
        }
    }

    (SyntaxKind::CHAR_LITERAL, diag)
}

pub(super) fn lex_string_or_text_block(
    cursor: &mut JavaCursor<'_>,
) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // first "

    // Check for text block: """
    if cursor.first() == '"' && cursor.second() == '"' {
        cursor.advance(); // second "
        cursor.advance(); // third "
        return lex_text_block(cursor);
    }

    // Regular string literal
    lex_string_body(cursor)
}

fn lex_string_body(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let mut diag = None;

    loop {
        if cursor.is_eof() || cursor.first() == '\n' || cursor.first() == '\r' {
            return (
                SyntaxKind::STRING_LITERAL,
                Some(DiagnosticKind::JUnterminatedString),
            );
        }
        match cursor.first() {
            '"' => {
                cursor.advance();
                return (SyntaxKind::STRING_LITERAL, diag);
            }
            '\\' => {
                cursor.advance();
                // J00030 — line continuation is illegal in standard string literals
                if cursor.first() == '\n' || cursor.first() == '\r' {
                    return (
                        SyntaxKind::STRING_LITERAL,
                        Some(DiagnosticKind::JIllegalLineContinuation),
                    );
                }
                let escape_diag = lex_escape(cursor);
                if escape_diag.is_some() && diag.is_none() {
                    diag = escape_diag;
                }
            }
            _ => {
                cursor.advance();
            }
        }
    }
}

fn lex_text_block(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let mut diag = None;

    // JLS 3.10.6: only white space may follow the opening delimiter on its
    // line. Text after it is no text block, so the token ends at that text,
    // which lexes as code again, as javac lexes it.
    cursor.eat_while(|c| c == ' ' || c == '\t' || c == '\u{c}');
    if !cursor.is_eof() && cursor.first() != '\n' && cursor.first() != '\r' {
        return (
            SyntaxKind::TEXT_BLOCK,
            Some(DiagnosticKind::JIllegalTextBlockOpen),
        );
    }
    skip_line_terminator(cursor);

    // Where an unclosed text block's content resumes as code: after its
    // first line, as javac resumes, so one missing delimiter doesn't swallow
    // the rest of the file.
    let mut resume_at = None;
    loop {
        if cursor.is_eof() {
            if let Some(position) = resume_at {
                cursor.reset(position);
            }
            return (
                SyntaxKind::TEXT_BLOCK,
                Some(DiagnosticKind::JUnterminatedTextBlock),
            );
        }
        match cursor.first() {
            '\n' | '\r' => {
                skip_line_terminator(cursor);
                resume_at.get_or_insert(cursor.position());
            }
            '"' if cursor.second() == '"' && cursor.third() == '"' => {
                // TODO(#text-block): The closing delimiter always closes per JLS
                // §3.10.6. An unescaped `"""` inside the content is impossible
                // because the first `"""` encountered after the opening always
                // ends the text block. The old `closing_block` heuristic treated
                // `"""` on a non-empty line as content rather than closing, which
                // broke text blocks used as method arguments and in assignments.
                cursor.advance();
                cursor.advance();
                cursor.advance();
                return (SyntaxKind::TEXT_BLOCK, diag);
            }
            '\\' => {
                cursor.advance();
                if !cursor.is_eof() {
                    let escape_diag = lex_escape(cursor);
                    diag = diag.or(escape_diag);
                }
            }
            ' ' | '\t' => {
                cursor.advance();
                // whitespace doesn't count as content
            }
            _ => {
                cursor.advance();
            }
        }
    }
}

/// Consume one line terminator: `\n`, `\r` or `\r\n`.
fn skip_line_terminator(cursor: &mut JavaCursor<'_>) {
    if cursor.first() == '\r' {
        cursor.advance();
        if cursor.first() == '\n' {
            cursor.advance();
        }
    } else if cursor.first() == '\n' {
        cursor.advance();
    }
}

/// Lex a Java escape sequence (after the backslash is consumed).
/// Returns `None` if the escape is valid, `Some(kind)` with the specific error.
fn lex_escape(cursor: &mut JavaCursor<'_>) -> Option<DiagnosticKind> {
    if cursor.is_eof() {
        return Some(DiagnosticKind::JInvalidEscape);
    }
    match cursor.first() {
        'b' | 't' | 'n' | 'f' | 'r' | '"' | '\'' | '\\' | 's' => {
            cursor.advance();
            None
        }
        '0'..='7' => {
            // JLS 3.10.7: an octal escape is one or two octal digits, or
            // three when the first is `0` to `3`. The escape ends at the first
            // character that can't extend it, so `"\08"` is `\0` then `8`.
            let first = cursor.first();
            cursor.advance();
            if matches!(cursor.first(), '0'..='7') {
                cursor.advance();
                if first <= '3' && matches!(cursor.first(), '0'..='7') {
                    cursor.advance();
                }
            }
            None
        }
        'x' | 'X' => {
            cursor.advance(); // x
            Some(DiagnosticKind::JUnsupportedHexEscape)
        }
        'u' => {
            // A `\u` still in the stream is one the decoder left as written:
            // a lone surrogate, one UTF-16 code unit javac accepts in a
            // `char` or `String` (JLS 3.10.4), or a malformed escape the
            // decoder already reported, so it is consumed and reported
            // nowhere here (ADR-0392 step 3).
            while cursor.first() == 'u' {
                cursor.advance();
            }
            for _ in 0..4 {
                if !cursor.first().is_ascii_hexdigit() {
                    break;
                }
                cursor.advance();
            }
            None
        }
        '\n' | '\r' => None,
        _ => {
            cursor.advance();
            Some(DiagnosticKind::JInvalidEscape)
        }
    }
}
