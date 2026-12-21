// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::{DiagnosticKind, SyntaxKind};

use super::super::cursor::Cursor;
use super::super::shared::{is_ident_continue, is_ident_start};
use super::Mode;

enum Interpolation<'a> {
    Expression,
    Reference(&'a str),
}

fn interpolation(rest: &str) -> Option<Interpolation<'_>> {
    // Kotlin's FieldIdentifier accepts a quoted identifier as well as a plain one.
    if rest.starts_with('{') {
        return Some(Interpolation::Expression);
    }
    if let Some(quoted) = rest.strip_prefix('`') {
        let end = quoted.find(['`', '\r', '\n'])?;
        return (end > 0 && quoted.as_bytes()[end] == b'`')
            .then(|| Interpolation::Reference(&rest[..end + 2]));
    }
    if rest.starts_with(is_ident_start) {
        let end = rest
            .find(|ch| ch == '$' || !is_ident_continue(ch))
            .unwrap_or(rest.len());
        return Some(Interpolation::Reference(&rest[..end]));
    }
    None
}

pub(super) fn lex_string_content(
    cursor: &mut Cursor,
    mode: &mut Mode,
    brace_depth: &mut u32,
    stack: &mut Vec<(Mode, u32)>,
    diagnostics: &mut Vec<vlie_common::Diagnostic>,
    token_offset: u32,
) -> (SyntaxKind, Option<DiagnosticKind>) {
    let (multi_line, dollar_count) = match *mode {
        Mode::SingleLineString { dollar_count } => (false, dollar_count),
        Mode::MultiLineString { dollar_count } => (true, dollar_count),
        Mode::Normal => unreachable!("string content requires string mode"),
    };
    let c = cursor.first();

    // Closing delimiter — single-line
    if !multi_line && c == '"' {
        cursor.advance();
        *mode = Mode::Normal;
        return (SyntaxKind::STRING_TEMPLATE_END, None);
    }
    // Closing delimiter — multi-line (""")
    if multi_line && c == '"' && cursor.second() == '"' && cursor.third() == '"' {
        let fourth = cursor.remaining().chars().nth(3).unwrap_or('\0');
        if fourth != '"' {
            cursor.advance();
            cursor.advance();
            cursor.advance();
            *mode = Mode::Normal;
            return (SyntaxKind::STRING_TEMPLATE_END, None);
        }
    }

    // Unterminated single-line string at newline
    if !multi_line && (c == '\n' || c == '\r') {
        cursor.advance();
        if c == '\r' && cursor.first() == '\n' {
            cursor.advance();
        }
        *mode = Mode::Normal;
        return (
            SyntaxKind::STRING_TEMPLATE_END,
            Some(DiagnosticKind::KUnterminatedString),
        );
    }

    // String content — consume until delimiter, interpolation, newline, or EOF.
    // Track position relative to token start for sub-token diagnostic offsets.
    let initial_remaining = cursor.remaining().len();

    loop {
        if cursor.is_eof() {
            break;
        }
        let ch = cursor.first();

        // The Kotlin string grammar admits literal dollars. Only the trailing
        // dollars needed for a reference or expression open an interpolation.
        if ch == '$' {
            let rest = cursor.remaining();
            let after_dollars = rest.trim_start_matches('$');
            let count = rest.len() - after_dollars.len();
            if count >= dollar_count
                && let Some(entry) = interpolation(after_dollars)
            {
                for _ in dollar_count..count {
                    cursor.advance();
                }
                if cursor.remaining().len() != initial_remaining {
                    break;
                }
                for _ in 0..dollar_count {
                    cursor.advance();
                }
                return match entry {
                    Interpolation::Expression => {
                        cursor.advance(); // {
                        stack.push((*mode, *brace_depth));
                        *mode = Mode::Normal;
                        *brace_depth = 1;
                        (SyntaxKind::TEMPLATE_ENTRY_START, None)
                    }
                    Interpolation::Reference(name) => {
                        for _ in name.chars() {
                            cursor.advance();
                        }
                        (SyntaxKind::STRING_REF, None)
                    }
                };
            }
            for _ in 0..count {
                cursor.advance();
            }
            continue;
        }

        // Stop at closing delimiter
        if !multi_line && ch == '"' {
            break;
        }
        if multi_line && ch == '"' && cursor.second() == '"' && cursor.third() == '"' {
            let fourth = cursor.remaining().chars().nth(3).unwrap_or('\0');
            if fourth != '"' {
                break;
            }
        }

        // Stop at newline in single-line strings
        if !multi_line && (ch == '\n' || ch == '\r') {
            break;
        }

        // Escape sequences — validate in single-line strings only
        if !multi_line && ch == '\\' {
            let esc_start = (initial_remaining - cursor.remaining().len()) as u32;
            cursor.advance(); // consume backslash
            if !cursor.is_eof()
                && let Some(kind) = lex_kotlin_escape(cursor, EscapeContext::String)
            {
                let esc_end = (initial_remaining - cursor.remaining().len()) as u32;
                diagnostics.push(vlie_common::Diagnostic::new(
                    kind,
                    rowan::TextRange::at(
                        rowan::TextSize::from(token_offset + esc_start),
                        rowan::TextSize::from(esc_end - esc_start),
                    ),
                ));
            }
            continue;
        }

        cursor.advance();
    }

    (SyntaxKind::STRING_TEMPLATE_PART, None)
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum EscapeContext {
    String,
    Char,
}

fn lex_kotlin_escape(cursor: &mut Cursor, context: EscapeContext) -> Option<DiagnosticKind> {
    match cursor.first() {
        'n' | 'r' | 't' | '\\' | '\'' | '"' | '$' | 'b' | 'f' => {
            cursor.advance();
            None
        }
        'u' => {
            cursor.advance();
            // Kotlin's UniCharacterLiteral is exactly four ASCII hex digits
            // encoding one UTF-16 code unit, including surrogate values.
            let mut count = 0;
            while count < 4 {
                if !cursor.first().is_ascii_hexdigit() {
                    break;
                }
                cursor.advance();
                count += 1;
            }
            if count == 0 {
                Some(DiagnosticKind::KInvalidUnicodeEscape)
            } else if count < 4 {
                Some(DiagnosticKind::KLexerInvalidHexDigits)
            } else if context == EscapeContext::Char && cursor.first().is_ascii_hexdigit() {
                cursor.eat_while(|c| c.is_ascii_hexdigit());
                Some(DiagnosticKind::KLexerInvalidUnicodeOverflow)
            } else {
                None
            }
        }
        'x' => {
            cursor.advance();
            cursor.eat_while(|c| c.is_ascii_hexdigit());
            Some(DiagnosticKind::KUnsupportedHexEscape)
        }
        _ => {
            cursor.advance();
            Some(DiagnosticKind::KInvalidEscape)
        }
    }
}

/// Lex a character literal (`'...'`).
pub(super) fn lex_char_literal(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    cursor.advance(); // opening '

    if cursor.is_eof() {
        return (
            SyntaxKind::CHAR_LITERAL,
            Some(DiagnosticKind::KUnterminatedString),
        );
    }

    // Illegal line end: '\n' followed by closing ' → E0061
    if cursor.first() == '\n' || cursor.first() == '\r' {
        let rest = cursor.remaining().as_bytes();
        let nl_len = if rest[0] == b'\r' && rest.get(1) == Some(&b'\n') {
            2
        } else {
            1
        };
        if rest.get(nl_len) == Some(&b'\'') {
            for _ in 0..nl_len {
                cursor.advance();
            }
            cursor.advance(); // closing '
            return (
                SyntaxKind::CHAR_LITERAL,
                Some(DiagnosticKind::KIllegalLineEndInCharLit),
            );
        }
        return (
            SyntaxKind::CHAR_LITERAL,
            Some(DiagnosticKind::KUnterminatedString),
        );
    }

    // Empty char literal: ''
    if cursor.first() == '\'' {
        cursor.advance();
        return (
            SyntaxKind::CHAR_LITERAL,
            Some(DiagnosticKind::KEmptyCharLiteral),
        );
    }

    let escape_diag = if cursor.first() == '\\' {
        cursor.advance(); // backslash
        if cursor.is_eof() {
            return (
                SyntaxKind::CHAR_LITERAL,
                Some(DiagnosticKind::KUnterminatedString),
            );
        }
        lex_kotlin_escape(cursor, EscapeContext::Char)
    } else {
        let ch = cursor.advance(); // the character
        // E0062 — supplementary character needs 2 UTF-16 code units; invalid in a char literal
        if ch.len_utf16() > 1 {
            Some(DiagnosticKind::KMultipleSurrogates)
        } else {
            None
        }
    };

    if cursor.first() == '\'' {
        cursor.advance();
        (SyntaxKind::CHAR_LITERAL, escape_diag)
    } else {
        // More content after the character/escape — consume until closing ' or newline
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
        (
            SyntaxKind::CHAR_LITERAL,
            Some(DiagnosticKind::KUnterminatedString),
        )
    }
}

pub(super) fn lex_backtick_ident(cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
    let rest = cursor.remaining();
    // rest[0] == '`' (opening backtick)
    let after_backtick = &rest[1..];

    let newline_pos = after_backtick.find(['\n', '\r']);
    let close_pos = after_backtick.find('`');

    match close_pos {
        None => {
            // No closing backtick anywhere
            cursor.advance(); // consume opening `
            (
                SyntaxKind::ERROR,
                Some(DiagnosticKind::KUnterminatedBacktickIdentifier),
            )
        }
        Some(close) => {
            // Newline before the closing backtick → K00032
            if let Some(nl) = newline_pos
                && nl < close
            {
                cursor.advance(); // consume opening `
                return (
                    SyntaxKind::ERROR,
                    Some(DiagnosticKind::KNewlineInBacktickIdentifier),
                );
            }

            // Empty backtick identifier ``
            if close == 0 {
                cursor.advance(); // opening `
                cursor.advance(); // closing `
                return (
                    SyntaxKind::IDENT,
                    Some(DiagnosticKind::KEmptyBacktickIdentifier),
                );
            }

            // Normal backtick identifier
            cursor.advance(); // opening `
            while !cursor.is_eof() && cursor.first() != '`' {
                cursor.advance();
            }
            if !cursor.is_eof() {
                cursor.advance(); // closing `
            }
            (SyntaxKind::IDENT, None)
        }
    }
}
