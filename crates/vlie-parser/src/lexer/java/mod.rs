// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java 21 lexer.
//!
//! Produces a lossless token stream from Java source. Never panics.
//! Contextual keywords (`var`, `record`, `sealed`, `permits`, `yield`, `when`)
//! are lexed as `IDENT` — the parser resolves them.
//!
//! Unicode escapes (`\uXXXX`) are decoded lazily per JLS §3.3 with three
//! characters of lookahead in `JavaCursor`. The token byte lengths in the
//! green tree still reflect the original source bytes, preserving losslessness
//! for formatting/round-tripping.

use vlie_common::SyntaxKind;

use super::java_cursor::{JavaCursor, JavaLexerState};
use vlie_common::DiagnosticKind;

use super::{LexOutput, Token};
use crate::LineIndex;
use crate::parser::core::LexerFault;

mod number;
mod operator;
mod string;

/// Returns true if the character is ignorable in a Java identifier,
/// matching `Character.isIdentifierIgnorable(char)` from the JDK.
///
/// These characters may appear in identifiers but are treated as having no width.
/// Ranges: U+0000-U+0008, U+000E-U+001B, and format chars (Cf).
/// Note: U+007F-U+009F (DEL and C1 controls) are NOT ignorable — they are
/// classified as illegal characters via `is_illegal_char`.
pub(crate) fn is_java_identifier_ignorable(c: char) -> bool {
    // ASCII holds no format character, so its answer needs no table.
    if c.is_ascii() {
        return matches!(c, '\u{0000}'..='\u{0008}' | '\u{000E}'..='\u{001B}' | '\u{007F}');
    }
    matches!(c, '\u{0000}'..='\u{0008}' | '\u{000E}'..='\u{001B}' | '\u{007F}'..='\u{009F}')
        || unicode_general_category::get_general_category(c)
            == unicode_general_category::GeneralCategory::Format
}

/// `Character.isJavaIdentifierStart` (JLS 3.8): a letter, a letter number
/// such as the Roman numeral `Ⅰ`, a currency symbol or a connector.
pub(crate) fn is_java_identifier_start(c: char) -> bool {
    // In ASCII the letters, `$`, the one currency symbol, and `_`, the one
    // connector, start an identifier. Nearly every character the lexer sees
    // is ASCII, and the general category table costs a lookup each time.
    if c.is_ascii() {
        return c.is_ascii_alphabetic() || c == '$' || c == '_';
    }
    matches!(
        unicode_general_category::get_general_category(c),
        unicode_general_category::GeneralCategory::UppercaseLetter
            | unicode_general_category::GeneralCategory::LowercaseLetter
            | unicode_general_category::GeneralCategory::TitlecaseLetter
            | unicode_general_category::GeneralCategory::ModifierLetter
            | unicode_general_category::GeneralCategory::OtherLetter
            | unicode_general_category::GeneralCategory::LetterNumber
            | unicode_general_category::GeneralCategory::CurrencySymbol
            | unicode_general_category::GeneralCategory::ConnectorPunctuation
    )
}

/// Whether `c` can follow the first character of a Java identifier, as
/// `Character.isJavaIdentifierPart` answers (JLS 3.8).
pub fn is_java_identifier_part(c: char) -> bool {
    if c.is_ascii() {
        return is_java_identifier_start(c)
            || c.is_ascii_digit()
            || is_java_identifier_ignorable(c);
    }
    is_java_identifier_start(c)
        || matches!(
            unicode_general_category::get_general_category(c),
            unicode_general_category::GeneralCategory::DecimalNumber
                | unicode_general_category::GeneralCategory::NonspacingMark
                | unicode_general_category::GeneralCategory::SpacingMark
        )
        || is_java_identifier_ignorable(c)
}

/// Returns true if the character is illegal between tokens in Java source.
///
/// These are the control characters JLS 3.6 doesn't make white space: the
/// null character, U+0001-U+0008, U+000B, U+000E-U+001F and the delete
/// character U+007F. Form feed, U+000C, is white space. Inside an identifier
/// the ignorable ones among them are part of the identifier instead.
fn is_illegal_char(c: char) -> bool {
    matches!(c, '\0' | '\u{0001}'..='\u{0008}' | '\u{000B}' | '\u{000E}'..='\u{001F}' | '\u{007F}')
}

/// Lex a Java source file into a complete `LexOutput`.
pub fn token_stream(input: &str) -> LexOutput {
    use vlie_common::counters::AnalysisPhase;
    vlie_common::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let output = lex(input);
        record_lexed_run(output.tokens.len() as u64);
        output
    })
}

/// Lex a Java source slice (an incremental window or body reparse) into a
/// `LexOutput` without counting a full-file lex in `FILES_LEXED`.
pub(crate) fn lex_slice(input: &str) -> LexOutput {
    use vlie_common::counters::AnalysisPhase;
    vlie_common::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let output = lex(input);
        record_lexed_window(output.tokens.len() as u64);
        output
    })
}

/// Record one full Java lexer run that produced `tokens` tokens.
pub(crate) fn record_lexed_run(tokens: u64) {
    crate::counters::FILES_LEXED.incr();
    record_lexed_window(tokens);
}

/// Record an incremental Java lexer window that produced `tokens` tokens
/// without counting a full-file lex.
pub(crate) fn record_lexed_window(tokens: u64) {
    crate::counters::TOKENS_LEXED.add(tokens);
    vlie_common::counters::record_stage(CODES, tokens);
}

/// The diagnostics the Java lexer reports. Each one's check inspects every
/// token, so the lexer raises its counter once per token (REQ-3916).
const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::JEmptyCharLiteral,
    DiagnosticKind::JExpectedDigit,
    DiagnosticKind::JExpectedHexDigit,
    DiagnosticKind::JHexFloatWithoutExponent,
    DiagnosticKind::JIllegalBinaryDigit,
    DiagnosticKind::JIllegalChar,
    DiagnosticKind::JIllegalDot,
    DiagnosticKind::JIllegalLineContinuation,
    DiagnosticKind::JIllegalLineEndInCharLit,
    DiagnosticKind::JIllegalNonAsciiDigit,
    DiagnosticKind::JIllegalOctalDigit,
    DiagnosticKind::JIllegalTextBlockOpen,
    DiagnosticKind::JInvalidEscape,
    DiagnosticKind::JInvalidNumericLiteral,
    DiagnosticKind::JInvalidUnicodeEscape,
    DiagnosticKind::JLexerInvalidHexDigits,
    DiagnosticKind::JMalformedFpLit,
    DiagnosticKind::JMultipleSurrogates,
    DiagnosticKind::JNumericUnderscoreSequence,
    DiagnosticKind::JUnexpectedChar,
    DiagnosticKind::JUnsupportedHexEscape,
    DiagnosticKind::JUnterminatedBlockComment,
    DiagnosticKind::JUnterminatedString,
    DiagnosticKind::JUnterminatedTextBlock,
];

/// The faults the lexer reported, as the parser's error frontier reads them.
/// A fault in a numeric literal or a Unicode escape leaves the
/// literal a usable operand, as javac keeps it; any other fault, such as an
/// unclosed literal, a bad escape or a stray character, loses the token.
pub(crate) fn lexer_faults(diagnostics: &[vlie_common::Diagnostic]) -> Vec<LexerFault> {
    diagnostics
        .iter()
        .map(|d| LexerFault {
            offset: u32::from(d.range.start()),
            token_lost: !matches!(
                d.kind,
                DiagnosticKind::JIllegalNonAsciiDigit
                    | DiagnosticKind::JInvalidNumericLiteral
                    | DiagnosticKind::JExpectedHexDigit
                    | DiagnosticKind::JExpectedDigit
                    | DiagnosticKind::JNumericUnderscoreSequence
                    | DiagnosticKind::JIllegalBinaryDigit
                    | DiagnosticKind::JIllegalOctalDigit
                    | DiagnosticKind::JMalformedFpLit
                    | DiagnosticKind::JHexFloatWithoutExponent
                    | DiagnosticKind::JInvalidUnicodeEscape
                    | DiagnosticKind::JLexerInvalidHexDigits
            ),
        })
        .collect()
}

/// Incremental Java lexer that restarts from any clean [`JavaLexerState`].
pub(crate) struct JavaIncrementalLexer<'a> {
    source_tail: &'a str,
    base_offset: u32,
    cursor: JavaCursor<'a>,
    diagnostics: Vec<vlie_common::Diagnostic>,
}

impl<'a> JavaIncrementalLexer<'a> {
    /// Start lexing `source_tail`, which begins at `base_offset` in the full
    /// file, from `start_state`.
    pub(crate) fn new(source_tail: &'a str, base_offset: u32, start_state: JavaLexerState) -> Self {
        Self {
            source_tail,
            base_offset,
            cursor: JavaCursor::new_incremental(source_tail, base_offset, start_state),
            diagnostics: Vec::new(),
        }
    }

    /// Start lexing a full file from offset 0.
    pub(crate) fn new_full(input: &'a str) -> Self {
        Self {
            source_tail: input,
            base_offset: 0,
            cursor: JavaCursor::new(input),
            diagnostics: Vec::new(),
        }
    }

    /// Absolute byte offset in the full file at the next token boundary.
    pub(crate) fn current_offset(&self) -> u32 {
        self.cursor.current_byte_offset()
    }

    /// Complete Java lexer restart state at the next token boundary.
    pub(crate) fn state(&self) -> JavaLexerState {
        self.cursor.current_state()
    }

    /// Returns `true` when the cursor has reached the end of the source tail.
    pub(crate) fn is_eof(&self) -> bool {
        !self.cursor.has_remaining()
    }

    /// Lex the next token, returning `(token, absolute_byte_offset)`.
    pub(crate) fn next_token(&mut self) -> Option<(Token, u32)> {
        self.next_token_with(lex_java_token, cfg!(debug_assertions))
    }

    fn next_token_with(
        &mut self,
        mut dispatch: impl FnMut(&mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>),
        assert_advance: bool,
    ) -> Option<(Token, u32)> {
        if !self.cursor.has_remaining() {
            return None;
        }
        let offset = self.cursor.current_byte_offset();
        self.cursor.start_token();
        let (mut token_kind, mut diag) = dispatch(&mut self.cursor);
        let mut len = self.cursor.pos_within_token();

        if assert_advance {
            debug_assert!(len > 0, "lexer must always advance");
        }
        if len == 0 {
            self.cursor.advance();
            len = self.cursor.pos_within_token();
            token_kind = SyntaxKind::ERROR;
            diag = diag.or(Some(DiagnosticKind::JUnexpectedChar));
        }

        // Keyword classification: if we got IDENT, check decoded text for keywords.
        if token_kind == SyntaxKind::IDENT {
            let text = self.cursor.token_decoded_text();
            if let Some(kw) = operator::java_keyword(&text) {
                token_kind = kw;
            }
        }

        let token = Token::new(token_kind, len);
        // A token lying wholly inside a malformed `\u` escape, such as its
        // stray backslash in code, reports nothing of its own: the escape is
        // the fault, and javac reports only it. A literal that merely contains
        // the escape still reports its own faults, as javac does: an unclosed
        // literal, or text after a text block's opening delimiter.
        let in_malformed_escape = self
            .cursor
            .malformed_escapes()
            .iter()
            .rev()
            .any(|&(start, end, _)| start <= offset && offset + len <= end);
        if let Some(kind) = diag.filter(|_| !in_malformed_escape) {
            debug_assert!(
                len > 0,
                "diagnostic at offset {offset} has zero length: {kind:?}"
            );
            let range =
                rowan::TextRange::at(rowan::TextSize::from(offset), rowan::TextSize::from(len));
            let diagnostic = vlie_common::Diagnostic::new(kind, range);
            // javac reports text after a text block's opening delimiter and
            // an unexpected second fractional part at the end of the token.
            // Record that position so the diagnostic collector can merge
            // reports of the same error there.
            self.diagnostics.push(
                if matches!(
                    kind,
                    DiagnosticKind::JIllegalTextBlockOpen | DiagnosticKind::JMalformedFpLit
                ) {
                    diagnostic.with_reported_at(range.end())
                } else {
                    diagnostic
                },
            );
        }

        Some((token, offset))
    }

    /// Finalize diagnostics for tokens lexed strictly before `stop_offset`.
    ///
    /// JLS 3.3: a malformed `\u` escape is an error wherever it appears, which
    /// `JavaCursor::decode_one` recorded; the literal lexers report none of
    /// their own. It is reported at the first character that breaks it, as
    /// javac does, the one after the hex digits the escape did have.
    pub(crate) fn into_diagnostics_before(
        mut self,
        stop_offset: u32,
    ) -> Vec<vlie_common::Diagnostic> {
        let total_len = self.base_offset + self.source_tail.len() as u32;
        for &(start, end, kind) in self.cursor.malformed_escapes() {
            if start >= stop_offset {
                continue;
            }
            let at = end.min(total_len.saturating_sub(1));
            let rel = (at - self.base_offset) as usize;
            let next = self.source_tail[rel..]
                .chars()
                .next()
                .map_or(1, |c| c.len_utf8() as u32);
            self.diagnostics.push(vlie_common::Diagnostic::new(
                kind,
                rowan::TextRange::at(rowan::TextSize::from(at), rowan::TextSize::from(next)),
            ));
        }
        self.diagnostics.sort_by_key(|d| d.range.start());
        self.diagnostics
    }

    /// Finalize all diagnostics through EOF.
    pub(crate) fn finish(self) -> Vec<vlie_common::Diagnostic> {
        let total_len = self.base_offset + self.source_tail.len() as u32;
        self.into_diagnostics_before(total_len)
    }
}

fn lex(input: &str) -> LexOutput {
    lex_with(input, lex_java_token, cfg!(debug_assertions))
}

fn lex_with(
    input: &str,
    mut dispatch: impl FnMut(&mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>),
    assert_advance: bool,
) -> LexOutput {
    let mut tokens = Vec::new();
    let mut lexer = JavaIncrementalLexer::new_full(input);

    while let Some((token, _)) = lexer.next_token_with(&mut dispatch, assert_advance) {
        tokens.push(token);
    }

    let diagnostics = lexer.finish();
    let line_index = LineIndex::new(input);

    LexOutput {
        tokens,
        line_index,
        diagnostics,
    }
}

/// Lex a single Java token. Returns (kind, optional diagnostic).
fn lex_java_token(cursor: &mut JavaCursor<'_>) -> (SyntaxKind, Option<DiagnosticKind>) {
    let first = cursor.first();

    // BOM
    if first == '\u{FEFF}' {
        cursor.advance();
        return (SyntaxKind::BOM, None);
    }

    // JLS 3.5: a Ctrl-Z that ends the input is ignored, for compatibility
    // with systems that mark the end of a file with one.
    if first == '\u{001A}' {
        cursor.advance();
        if cursor.is_eof() {
            return (SyntaxKind::WHITESPACE, None);
        }
        return (SyntaxKind::ERROR, Some(DiagnosticKind::JIllegalChar));
    }

    // Illegal characters (never valid in Java source)
    if is_illegal_char(first) {
        cursor.advance();
        return (SyntaxKind::ERROR, Some(DiagnosticKind::JIllegalChar));
    }

    // Whitespace (horizontal)
    if first == ' ' || first == '\t' || first == '\u{000C}' {
        cursor.advance();
        cursor.eat_while(|c| c == ' ' || c == '\t' || c == '\u{000C}');
        return (SyntaxKind::WHITESPACE, None);
    }

    // Newlines
    if first == '\n' {
        cursor.advance();
        return (SyntaxKind::NEWLINE, None);
    }
    if first == '\r' {
        cursor.advance();
        if cursor.first() == '\n' {
            cursor.advance();
        }
        return (SyntaxKind::NEWLINE, None);
    }

    // Comments and division
    if first == '/' {
        match cursor.second() {
            '/' => {
                cursor.advance(); // /
                cursor.advance(); // /
                // Line comment: consume until EOL (but not including the newline)
                cursor.eat_while(|c| c != '\n' && c != '\r');
                return (SyntaxKind::LINE_COMMENT, None);
            }
            '*' => {
                cursor.advance(); // /
                cursor.advance(); // *
                // `/**` starts a documentation comment, `/**/` included, as
                // javac's `JavaTokenizer` reads it (`JAVADOC_BLOCK`, empty).
                let is_doc = cursor.first() == '*';
                let closed = lex_block_comment(cursor);
                let kind = if is_doc {
                    SyntaxKind::DOC_COMMENT
                } else {
                    SyntaxKind::BLOCK_COMMENT
                };
                let diag = if closed {
                    None
                } else {
                    Some(DiagnosticKind::JUnterminatedBlockComment)
                };
                return (kind, diag);
            }
            '=' => {
                cursor.advance();
                cursor.advance();
                return (SyntaxKind::SLASH_EQ, None);
            }
            _ => {
                cursor.advance();
                return (SyntaxKind::SLASH, None);
            }
        }
    }

    // Identifiers and keywords
    if is_java_identifier_start(first) {
        cursor.advance();
        // An identifier-ignorable character is part of the identifier it sits
        // in (JLS 3.8), even one that is illegal on its own between tokens.
        cursor.eat_while(is_java_identifier_part);
        return (SyntaxKind::IDENT, None);
    }

    // Numeric literals
    if first.is_ascii_digit() {
        let (kind, diag) = number::lex_number(cursor);
        return (kind, diag);
    }

    // Dot — could be start of float (.5) or just DOT or DOT_DOT_DOT (...)
    if first == '.' {
        if cursor.second().is_ascii_digit() {
            // Float starting with dot: .5, .5f, .5e10
            cursor.advance(); // .
            cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
            let exp_diag = number::lex_float_exponent(cursor);
            let kind = number::lex_float_suffix(cursor);
            return (kind, exp_diag);
        }
        if cursor.second() == '.' && cursor.third() == '.' {
            cursor.advance();
            cursor.advance();
            cursor.advance();
            return (SyntaxKind::ELLIPSIS, None);
        }
        // Two dots are neither a separator nor `...` (JLS 3.11), and javac
        // reads them as one bad token.
        if cursor.second() == '.' {
            cursor.advance();
            cursor.advance();
            return (SyntaxKind::ERROR, Some(DiagnosticKind::JIllegalDot));
        }
        cursor.advance();
        return (SyntaxKind::DOT, None);
    }

    // Character literal
    if first == '\'' {
        return string::lex_char_literal(cursor);
    }

    // String literal or text block
    if first == '"' {
        return string::lex_string_or_text_block(cursor);
    }

    // Operators and punctuation
    if let Some(result) = operator::lex_operator(cursor) {
        return result;
    }

    // Unknown character → ERROR
    cursor.advance();
    (SyntaxKind::ERROR, Some(DiagnosticKind::JUnexpectedChar))
}

/// Lex a block comment body (after `/*` is consumed). Returns `true` if properly closed.
fn lex_block_comment(cursor: &mut JavaCursor<'_>) -> bool {
    loop {
        if cursor.is_eof() {
            return false;
        }
        if cursor.first() == '*' && cursor.second() == '/' {
            cursor.advance();
            cursor.advance();
            return true;
        }
        cursor.advance();
    }
}

#[cfg(test)]
mod tests {
    use rowan::TextRange;
    use vlie_common::{DiagnosticKind, SyntaxKind};

    use super::{Token, lex_java_token, lex_with};

    #[test]
    fn stalled_dispatch_consumes_one_decoded_character_in_original_bytes() {
        let input = r"a🦀\u0062;";
        let mut expected = ['a', '🦀', 'b', ';'].into_iter();
        let output = lex_with(
            input,
            |cursor| {
                assert_eq!(Some(cursor.first()), expected.next());
                if cursor.first() == ';' {
                    lex_java_token(cursor)
                } else {
                    (SyntaxKind::IDENT, None)
                }
            },
            false,
        );
        assert_eq!(
            output.tokens,
            [
                Token::new(SyntaxKind::ERROR, 1),
                Token::new(SyntaxKind::ERROR, 4),
                Token::new(SyntaxKind::ERROR, 6),
                Token::new(SyntaxKind::SEMICOLON, 1),
            ]
        );
        assert_eq!(
            output.tokens.iter().map(|t| t.len).sum::<u32>(),
            input.len() as u32
        );
        assert_eq!(output.diagnostics.len(), 3);
        for (diag, range) in output.diagnostics.iter().zip([0u32..1, 1..5, 5..11]) {
            assert_eq!(diag.kind, DiagnosticKind::JUnexpectedChar);
            assert_eq!(diag.kind.code(), "J00001");
            assert_eq!(
                diag.range,
                TextRange::new(range.start.into(), range.end.into())
            );
        }
    }
}

#[cfg(test)]
mod identifier_tests {
    use unicode_general_category::{GeneralCategory as G, get_general_category};

    use super::{is_java_identifier_ignorable, is_java_identifier_part, is_java_identifier_start};

    /// The ASCII fast paths give the answer the general category table gives
    /// for each of the 128 ASCII characters.
    #[test]
    fn the_ascii_fast_path_agrees_with_the_category_table() {
        for c in (0u8..128).map(char::from) {
            let category = get_general_category(c);
            let start = matches!(
                category,
                G::UppercaseLetter
                    | G::LowercaseLetter
                    | G::TitlecaseLetter
                    | G::ModifierLetter
                    | G::OtherLetter
                    | G::LetterNumber
                    | G::CurrencySymbol
                    | G::ConnectorPunctuation
            );
            let ignorable = matches!(c, '\u{0000}'..='\u{0008}' | '\u{000E}'..='\u{001B}' | '\u{007F}'..='\u{009F}')
                || category == G::Format;
            let part = start
                || matches!(
                    category,
                    G::DecimalNumber | G::NonspacingMark | G::SpacingMark
                )
                || ignorable;
            assert_eq!(is_java_identifier_start(c), start, "start {c:?}");
            assert_eq!(
                is_java_identifier_ignorable(c),
                ignorable,
                "ignorable {c:?}"
            );
            assert_eq!(is_java_identifier_part(c), part, "part {c:?}");
        }
    }
}
