// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin 2.1 lexer.
//!
//! Produces a lossless token stream from Kotlin source. Never panics.
//! Soft keywords (~40) are lexed as `IDENT` — the parser resolves them.
//!
//! String interpolation (`$name`, `${expr}`) is handled via a brace-depth stack.
//! Each nesting level tracks how many `{` have been opened so the lexer knows when
//! a `}` closes the interpolation vs. a nested block.

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};

use crate::LineIndex;

use super::cursor::Cursor;
use super::kotlin_helpers::{kotlin_keyword, lex_decimal_after_dot, lex_operator};
use super::shared::{is_ident_continue, is_ident_start, lex_block_comment, lex_line_comment};
use super::{LexOutput, Token};

/// Lexer mode: tracks whether we're in normal code or inside a string template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    SingleLineString { dollar_count: usize },
    MultiLineString { dollar_count: usize },
}

/// Lex a Kotlin source file into a complete `LexOutput`.
pub fn token_stream(input: &str) -> LexOutput {
    use vlie_common::counters::AnalysisPhase;
    vlie_common::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let output = lex(input);
        crate::counters::FILES_LEXED.incr();
        crate::counters::TOKENS_LEXED.add(output.tokens.len() as u64);
        vlie_common::counters::record_stage(CODES, output.tokens.len() as u64);
        output
    })
}

/// The diagnostics the Kotlin lexer reports. Each one's check inspects every
/// token, so the lexer raises its counter once per token (REQ-3916).
const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::KEmptyBacktickIdentifier,
    DiagnosticKind::KEmptyCharLiteral,
    DiagnosticKind::KExpectedDigit,
    DiagnosticKind::KExpectedHexDigit,
    DiagnosticKind::KIllegalBinaryDigit,
    DiagnosticKind::KIllegalChar,
    DiagnosticKind::KIllegalLineEndInCharLit,
    DiagnosticKind::KIllegalNonAsciiDigit,
    DiagnosticKind::KInvalidEscape,
    DiagnosticKind::KInvalidNumericLiteral,
    DiagnosticKind::KInvalidUnicodeEscape,
    DiagnosticKind::KLeadingZeroInDecimalLiteral,
    DiagnosticKind::KLexerInvalidHexDigits,
    DiagnosticKind::KLexerInvalidUnicodeOverflow,
    DiagnosticKind::KMalformedFpLit,
    DiagnosticKind::KMultipleSurrogates,
    DiagnosticKind::KNewlineInBacktickIdentifier,
    DiagnosticKind::KNumericUnderscoreSequence,
    DiagnosticKind::KUnexpectedChar,
    DiagnosticKind::KUnsupportedHexEscape,
    DiagnosticKind::KUnterminatedBacktickIdentifier,
    DiagnosticKind::KUnterminatedBlockComment,
    DiagnosticKind::KUnterminatedInterpolation,
    DiagnosticKind::KUnterminatedMultilineString,
    DiagnosticKind::KUnterminatedString,
    DiagnosticKind::KWrongLongSuffix,
];

struct LexerState {
    mode: Mode,
    brace_depth: u32,
    stack: Vec<(Mode, u32)>,
    diagnostics: Vec<Diagnostic>,
}

impl LexerState {
    fn next_token(&mut self, cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
        match self.mode {
            Mode::Normal => lex_normal(
                cursor,
                &mut self.mode,
                &mut self.brace_depth,
                &mut self.stack,
            ),
            Mode::SingleLineString { .. } | Mode::MultiLineString { .. } => {
                let offset = cursor.pos_within_token();
                string::lex_string_content(
                    cursor,
                    &mut self.mode,
                    &mut self.brace_depth,
                    &mut self.stack,
                    &mut self.diagnostics,
                    offset,
                )
            }
        }
    }

    fn finish(&mut self, offset: u32) {
        let kind = match self.mode {
            Mode::MultiLineString { .. } => DiagnosticKind::KUnterminatedMultilineString,
            _ if !self.stack.is_empty() => DiagnosticKind::KUnterminatedInterpolation,
            Mode::SingleLineString { .. } => DiagnosticKind::KUnterminatedString,
            Mode::Normal => return,
        };
        // At EOF the final byte gives the unclosed context a nonempty range.
        self.diagnostics.push(Diagnostic::new(
            kind,
            rowan::TextRange::new(offset.saturating_sub(1).into(), offset.into()),
        ));
    }
}

fn lex(input: &str) -> LexOutput {
    lex_with(input, LexerState::next_token, cfg!(debug_assertions))
}

fn lex_with(
    input: &str,
    mut dispatch: impl FnMut(&mut LexerState, &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>),
    assert_advance: bool,
) -> LexOutput {
    let mut tokens = Vec::new();
    let mut state = LexerState {
        mode: Mode::Normal,
        brace_depth: 0,
        stack: Vec::new(),
        diagnostics: Vec::new(),
    };
    let mut pending_dollar_count: usize = 1;
    let mut cursor = Cursor::new(input);

    // Shebang: `#!` at the very start of file
    if cursor.first() == '#' && cursor.second() == '!' {
        cursor.eat_while(|c| c != '\n' && c != '\r');
        tokens.push(Token::new(SyntaxKind::SHEBANG, cursor.pos_within_token()));
    }

    while !cursor.is_eof() {
        let offset = cursor.pos_within_token();
        let start_remaining = cursor.remaining().len();
        let (mut kind, mut diag) = dispatch(&mut state, &mut cursor);
        let mut len = (start_remaining - cursor.remaining().len()) as u32;

        if assert_advance {
            debug_assert!(len > 0, "lexer must always advance");
        }
        if len == 0 {
            cursor.advance();
            len = (start_remaining - cursor.remaining().len()) as u32;
            kind = SyntaxKind::ERROR;
            diag = diag.or(Some(DiagnosticKind::KUnexpectedChar));
        }

        if kind == SyntaxKind::INTERPOLATION_PREFIX {
            pending_dollar_count = len as usize;
        } else if kind == SyntaxKind::STRING_TEMPLATE_START {
            match state.mode {
                Mode::SingleLineString {
                    ref mut dollar_count,
                } => *dollar_count = pending_dollar_count,
                Mode::MultiLineString {
                    ref mut dollar_count,
                } => *dollar_count = pending_dollar_count,
                _ => {}
            }
            pending_dollar_count = 1;
        } else {
            pending_dollar_count = 1;
        }

        tokens.push(Token::new(kind, len));
        if let Some(d) = diag {
            state.diagnostics.push(Diagnostic::new(
                d,
                rowan::TextRange::at(rowan::TextSize::from(offset), rowan::TextSize::from(len)),
            ));
        }
    }

    state.finish(cursor.pos_within_token());
    let line_index = LineIndex::new(input);
    LexOutput {
        tokens,
        line_index,
        diagnostics: state.diagnostics,
    }
}

fn lex_normal(
    cursor: &mut Cursor,
    mode: &mut Mode,
    brace_depth: &mut u32,
    stack: &mut Vec<(Mode, u32)>,
) -> (SyntaxKind, Option<DiagnosticKind>) {
    let c = cursor.first();

    // Whitespace (horizontal) — includes VT (U+000B) and FF (U+000C) per Kotlin §2.1
    if c == ' ' || c == '\t' || c == '\u{000B}' || c == '\u{000C}' {
        cursor.advance();
        cursor.eat_while(|ch| ch == ' ' || ch == '\t' || ch == '\u{000B}' || ch == '\u{000C}');
        return (SyntaxKind::WHITESPACE, None);
    }

    // Newlines — Kotlin §2.1 line terminators: LF, CR, CRLF, NEL (U+0085), LS (U+2028), PS (U+2029)
    if c == '\n' || c == '\u{0085}' || c == '\u{2028}' || c == '\u{2029}' {
        cursor.advance();
        return (SyntaxKind::NEWLINE, None);
    }
    if c == '\r' {
        cursor.advance();
        if cursor.first() == '\n' {
            cursor.advance();
        }
        return (SyntaxKind::NEWLINE, None);
    }

    // Comments
    if c == '/' {
        match cursor.second() {
            '/' => {
                cursor.advance();
                cursor.advance();
                lex_line_comment(cursor);
                return (SyntaxKind::LINE_COMMENT, None);
            }
            '*' => {
                cursor.advance();
                cursor.advance();
                let is_doc = cursor.first() == '*' && cursor.second() != '/';
                // Kotlin supports nested block comments
                let closed = lex_block_comment(cursor, true);
                let kind = if is_doc {
                    SyntaxKind::DOC_COMMENT
                } else {
                    SyntaxKind::BLOCK_COMMENT
                };
                return if closed {
                    (kind, None)
                } else {
                    (kind, Some(DiagnosticKind::KUnterminatedBlockComment))
                };
            }
            _ => {}
        }
    }

    // Strings
    if c == '"' {
        if cursor.second() == '"' && cursor.third() == '"' {
            cursor.advance();
            cursor.advance();
            cursor.advance();
            *mode = Mode::MultiLineString { dollar_count: 1 };
            return (SyntaxKind::STRING_TEMPLATE_START, None);
        } else {
            cursor.advance();
            *mode = Mode::SingleLineString { dollar_count: 1 };
            return (SyntaxKind::STRING_TEMPLATE_START, None);
        }
    }

    // Character literals
    if c == '\'' {
        return string::lex_char_literal(cursor);
    }

    // Numbers
    if c.is_ascii_digit() {
        return number::lex_number_kotlin(cursor);
    }
    if c == '.' && cursor.second().is_ascii_digit() {
        cursor.advance(); // '.'
        lex_decimal_after_dot(cursor);
        return (SyntaxKind::DOUBLE_LITERAL, None);
    }

    // Backtick identifiers
    if c == '`' {
        return string::lex_backtick_ident(cursor);
    }

    // Identifiers and keywords
    if c != '$' && is_ident_start(c) {
        let remaining = cursor.remaining();
        cursor.advance();
        cursor.eat_while(|ch| ch != '$' && is_ident_continue(ch));
        let text = &remaining[..remaining.len() - cursor.remaining().len()];
        if let Some(kw) = kotlin_keyword(text) {
            // `as?` is a single token
            if kw == SyntaxKind::KT_AS_KW && cursor.first() == '?' {
                cursor.advance();
                return (SyntaxKind::KT_AS_SAFE_KW, None);
            }
            return (kw, None);
        }
        return (SyntaxKind::IDENT, None);
    }

    // Braces — track depth for interpolation
    if c == '{' {
        cursor.advance();
        if !stack.is_empty() {
            *brace_depth += 1;
        }
        return (SyntaxKind::L_BRACE, None);
    }
    if c == '}' {
        cursor.advance();
        if !stack.is_empty() {
            if *brace_depth <= 1 {
                if let Some((prev_mode, prev_depth)) = stack.pop() {
                    *mode = prev_mode;
                    *brace_depth = prev_depth;
                }
                return (SyntaxKind::TEMPLATE_ENTRY_END, None);
            } else {
                *brace_depth -= 1;
            }
        }
        return (SyntaxKind::R_BRACE, None);
    }

    // Operators
    if let Some(kind) = lex_operator(cursor) {
        return (kind, None);
    }

    // Multi-dollar interpolation prefix: $+ followed by "
    if c == '$' {
        let rest = cursor.remaining();
        let dollar_count = rest.chars().take_while(|&ch| ch == '$').count();
        if dollar_count >= 1 {
            let after_dollars = &rest[dollar_count..];
            if after_dollars.starts_with('"') {
                for _ in 0..dollar_count {
                    cursor.advance();
                }
                return (SyntaxKind::INTERPOLATION_PREFIX, None);
            }
        }
    }

    // Unknown character — classify by character type
    cursor.advance();
    let diag = if c == '\x00'
        || (c.is_control()
            && c != '\t'
            && c != '\n'
            && c != '\r'
            && c != '\u{000B}'
            && c != '\u{000C}')
    {
        // NUL bytes and non-whitespace control chars: E0011 IllegalChar
        DiagnosticKind::KIllegalChar
    } else if !c.is_ascii() && c.is_numeric() {
        // Non-ASCII Unicode digits (e.g. Arabic-Indic ٤): E0012 IllegalNonAsciiDigit
        DiagnosticKind::KIllegalNonAsciiDigit
    } else {
        DiagnosticKind::KUnexpectedChar
    };
    (SyntaxKind::ERROR, Some(diag))
}

mod number;
mod string;

#[cfg(test)]
mod tests {
    use rowan::TextRange;
    use vlie_common::{DiagnosticKind, SyntaxKind};

    use super::{Mode, Token, lex_with};

    #[test]
    fn stalled_string_opener_keeps_its_diagnostic_and_clears_the_prefix() {
        let mut stalled = false;
        let output = lex_with(
            "$$\"\"$x\"",
            |state, cursor| {
                if cursor.pos_within_token() == 2 {
                    assert!(!stalled, "stalled at the same opening quote twice");
                    stalled = true;
                    (
                        SyntaxKind::STRING_TEMPLATE_START,
                        Some(DiagnosticKind::KUnterminatedString),
                    )
                } else {
                    state.next_token(cursor)
                }
            },
            false,
        );
        assert_eq!(
            output.tokens,
            [
                Token::new(SyntaxKind::INTERPOLATION_PREFIX, 2),
                Token::new(SyntaxKind::ERROR, 1),
                Token::new(SyntaxKind::STRING_TEMPLATE_START, 1),
                Token::new(SyntaxKind::STRING_REF, 2),
                Token::new(SyntaxKind::STRING_TEMPLATE_END, 1),
            ]
        );
        assert_eq!(output.diagnostics.len(), 1);
        assert_eq!(
            output.diagnostics[0].kind,
            DiagnosticKind::KUnterminatedString
        );
        assert_eq!(
            output.diagnostics[0].range,
            TextRange::new(2u32.into(), 3u32.into())
        );
    }

    #[test]
    fn stalled_dispatch_recovers_in_code_and_string_templates() {
        let input = "a\"🦀$x\"";
        let mut previous = None;
        let output = lex_with(
            input,
            |state, cursor| {
                let offset = cursor.pos_within_token();
                assert_ne!(previous, Some(offset), "stalled at byte {offset}");
                previous = Some(offset);
                match (state.mode, cursor.first()) {
                    (Mode::Normal, 'a') | (Mode::SingleLineString { .. }, '🦀') => {
                        (SyntaxKind::IDENT, None)
                    }
                    _ => state.next_token(cursor),
                }
            },
            false,
        );
        assert_eq!(
            output.tokens,
            [
                Token::new(SyntaxKind::ERROR, 1),
                Token::new(SyntaxKind::STRING_TEMPLATE_START, 1),
                Token::new(SyntaxKind::ERROR, 4),
                Token::new(SyntaxKind::STRING_REF, 2),
                Token::new(SyntaxKind::STRING_TEMPLATE_END, 1),
            ]
        );
        assert_eq!(
            output.tokens.iter().map(|t| t.len).sum::<u32>(),
            input.len() as u32
        );
        assert_eq!(output.diagnostics.len(), 2);
        for (diag, range) in output.diagnostics.iter().zip([0u32..1, 2..6]) {
            assert_eq!(diag.kind, DiagnosticKind::KUnexpectedChar);
            assert_eq!(diag.kind.code(), "K00001");
            assert_eq!(
                diag.range,
                TextRange::new(range.start.into(), range.end.into())
            );
        }
    }
}
