// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin lexer.
//!
//! Produces a lossless token stream from Kotlin source. Never panics.
//! Soft keywords (~40) are lexed as `IDENT` — the parser resolves them.
//!
//! String interpolation (`$name`, `${expr}`) is handled via a brace-depth stack.
//! Each nesting level tracks how many `{` have been opened so the lexer knows when
//! a `}` closes the interpolation vs. a nested block.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use super::cursor::Cursor;
use super::kotlin_helpers::{
    is_kotlin_identifier_part, is_kotlin_identifier_start, kotlin_keyword, lex_block_comment,
    lex_line_comment, lex_operator,
};
use super::{LexOutput, Token, read_u32};

/// Lexer mode: tracks whether we're in normal code or inside a string template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    SingleLineString { dollar_count: usize },
    MultiLineString { dollar_count: usize },
}

/// Lex a Kotlin source file into a complete `LexOutput`.
pub fn token_stream(input: &str) -> LexOutput {
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let output = lex(input);
        record_lexed_run(output.tokens.len() as u64);
        output
    })
}

/// Lex a Kotlin source slice (an incremental window) into a
/// `LexOutput` without counting a full-file lex in `FILES_LEXED`.
pub(crate) fn lex_slice(input: &str) -> LexOutput {
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::phase_spans::phase_span(AnalysisPhase::Lexing, || {
        let output = lex(input);
        record_lexed_window(output.tokens.len() as u64);
        output
    })
}

/// Record one full Kotlin lexer run that produced `tokens` tokens.
pub(crate) fn record_lexed_run(tokens: u64) {
    crate::counters::FILES_LEXED.incr();
    record_lexed_window(tokens);
}

/// Record an incremental Kotlin lexer window that produced `tokens` tokens
/// without counting a full-file lex.
pub(crate) fn record_lexed_window(tokens: u64) {
    crate::counters::TOKENS_LEXED.add(tokens);
    vlie_runtime::counters::record_stage(CODES, tokens);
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

/// Complete Kotlin lexer restart state at a token boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KotlinLexerState {
    mode: Mode,
    brace_depth: u32,
    stack: Box<[(Mode, u32)]>,
    pending_dollar_count: usize,
    at_file_start: bool,
}

impl KotlinLexerState {
    /// Initial state at byte offset 0 of a Kotlin source file.
    pub(crate) fn initial() -> Self {
        Self {
            mode: Mode::Normal,
            brace_depth: 0,
            stack: Box::new([]),
            pending_dollar_count: 1,
            at_file_start: true,
        }
    }

    /// Encode this state into compact little-endian bytes for cross-crate
    /// storage.
    pub(crate) fn encode(&self, out: &mut Vec<u8>) -> Option<()> {
        encode_mode(self.mode, out)?;
        out.extend_from_slice(&self.brace_depth.to_le_bytes());
        out.extend_from_slice(&u32::try_from(self.pending_dollar_count).ok()?.to_le_bytes());
        out.push(u8::from(self.at_file_start));
        out.extend_from_slice(&u32::try_from(self.stack.len()).ok()?.to_le_bytes());
        for &(mode, depth) in &self.stack {
            encode_mode(mode, out)?;
            out.extend_from_slice(&depth.to_le_bytes());
        }
        Some(())
    }

    /// Decode a state written by [`Self::encode`], returning `None` on invalid
    /// or truncated input.
    pub(crate) fn decode(bytes: &mut &[u8]) -> Option<Self> {
        let mode = decode_mode(bytes)?;
        let brace_depth = read_u32(bytes)?;
        let pending_dollar_count = read_u32(bytes)? as usize;
        let (&at_file_start_byte, rest) = bytes.split_first()?;
        let at_file_start = match at_file_start_byte {
            0 => false,
            1 => true,
            _ => return None,
        };
        *bytes = rest;
        let stack_len = read_u32(bytes)? as usize;
        // Each stack entry takes at least 5 bytes (1-byte mode tag + 4-byte depth).
        if stack_len > bytes.len() / 5 {
            return None;
        }
        let mut stack = Vec::with_capacity(stack_len);
        for _ in 0..stack_len {
            let entry_mode = decode_mode(bytes)?;
            let entry_depth = read_u32(bytes)?;
            stack.push((entry_mode, entry_depth));
        }
        Some(Self {
            mode,
            brace_depth,
            stack: stack.into_boxed_slice(),
            pending_dollar_count,
            at_file_start,
        })
    }
}

fn encode_mode(mode: Mode, out: &mut Vec<u8>) -> Option<()> {
    match mode {
        Mode::Normal => out.push(0),
        Mode::SingleLineString { dollar_count } => {
            out.push(1);
            out.extend_from_slice(&u32::try_from(dollar_count).ok()?.to_le_bytes());
        }
        Mode::MultiLineString { dollar_count } => {
            out.push(2);
            out.extend_from_slice(&u32::try_from(dollar_count).ok()?.to_le_bytes());
        }
    }
    Some(())
}

fn decode_mode(bytes: &mut &[u8]) -> Option<Mode> {
    let (&tag, rest) = bytes.split_first()?;
    *bytes = rest;
    match tag {
        0 => Some(Mode::Normal),
        1 => Some(Mode::SingleLineString {
            dollar_count: read_u32(bytes)? as usize,
        }),
        2 => Some(Mode::MultiLineString {
            dollar_count: read_u32(bytes)? as usize,
        }),
        _ => None,
    }
}

/// Lightweight mutable tracker that advances a saved [`KotlinLexerState`]
/// across cached tokens without re-lexing source text.
pub(crate) struct KotlinStateTracker {
    mode: Mode,
    brace_depth: u32,
    stack: Vec<(Mode, u32)>,
    pending_dollar_count: usize,
    at_file_start: bool,
}

impl KotlinStateTracker {
    pub(crate) fn from_state(state: &KotlinLexerState) -> Self {
        Self {
            mode: state.mode,
            brace_depth: state.brace_depth,
            stack: state.stack.to_vec(),
            pending_dollar_count: state.pending_dollar_count,
            at_file_start: state.at_file_start,
        }
    }

    pub(crate) fn advance(&mut self, token: Token) {
        self.at_file_start = false;
        match token.kind {
            SyntaxKind::INTERPOLATION_PREFIX => {
                self.pending_dollar_count = token.len as usize;
            }
            SyntaxKind::STRING_TEMPLATE_START => {
                let dollar_count = self.pending_dollar_count;
                self.mode = if token.len == 3 {
                    Mode::MultiLineString { dollar_count }
                } else {
                    Mode::SingleLineString { dollar_count }
                };
                self.pending_dollar_count = 1;
            }
            SyntaxKind::STRING_TEMPLATE_END => {
                self.mode = Mode::Normal;
                self.pending_dollar_count = 1;
            }
            SyntaxKind::TEMPLATE_ENTRY_START => {
                self.stack.push((self.mode, self.brace_depth));
                self.mode = Mode::Normal;
                self.brace_depth = 1;
                self.pending_dollar_count = 1;
            }
            SyntaxKind::L_BRACE => {
                if !self.stack.is_empty() {
                    self.brace_depth += 1;
                }
                self.pending_dollar_count = 1;
            }
            SyntaxKind::R_BRACE => {
                if !self.stack.is_empty() && self.brace_depth > 1 {
                    self.brace_depth -= 1;
                }
                self.pending_dollar_count = 1;
            }
            SyntaxKind::TEMPLATE_ENTRY_END => {
                if let Some((prev_mode, prev_depth)) = self.stack.pop() {
                    self.mode = prev_mode;
                    self.brace_depth = prev_depth;
                }
                self.pending_dollar_count = 1;
            }
            _ => {
                self.pending_dollar_count = 1;
            }
        }
    }
}

/// Incremental Kotlin lexer that restarts from any saved [`KotlinLexerState`].
pub(crate) struct KotlinIncrementalLexer<'a> {
    source_tail: &'a str,
    cursor: Cursor<'a>,
    base_offset: u32,
    state: LexerState,
    pending_dollar_count: usize,
    at_file_start: bool,
}

impl<'a> KotlinIncrementalLexer<'a> {
    /// Start lexing `source_tail`, which begins at `base_offset` in the full
    /// file, from `start_state`.
    pub(crate) fn new(
        source_tail: &'a str,
        base_offset: u32,
        start_state: &KotlinLexerState,
    ) -> Self {
        Self {
            source_tail,
            cursor: Cursor::new(source_tail),
            base_offset,
            state: LexerState {
                mode: start_state.mode,
                brace_depth: start_state.brace_depth,
                stack: start_state.stack.to_vec(),
                diagnostics: Vec::new(),
                bare_dollars: 0,
            },
            pending_dollar_count: start_state.pending_dollar_count,
            at_file_start: start_state.at_file_start,
        }
    }

    /// Start lexing a full file from offset 0.
    pub(crate) fn new_full(input: &'a str) -> Self {
        Self::new(input, 0, &KotlinLexerState::initial())
    }

    /// Absolute byte offset in the full file at the next token boundary.
    pub(crate) fn current_offset(&self) -> u32 {
        self.base_offset + self.cursor.pos_within_token()
    }

    /// Snapshot of the complete lexer state at the next token boundary.
    pub(crate) fn state(&self) -> KotlinLexerState {
        KotlinLexerState {
            mode: self.state.mode,
            brace_depth: self.state.brace_depth,
            stack: self.state.stack.as_slice().into(),
            pending_dollar_count: self.pending_dollar_count,
            at_file_start: self.at_file_start,
        }
    }

    /// How many string templates are open at the next token.
    pub(crate) fn template_depth(&self) -> usize {
        self.state.stack.len()
    }

    /// Compare the current lexer state with a [`KotlinStateTracker`] without
    /// allocating.
    pub(crate) fn matches_tracker(&self, tracker: &KotlinStateTracker) -> bool {
        self.state.mode == tracker.mode
            && self.state.brace_depth == tracker.brace_depth
            && self.pending_dollar_count == tracker.pending_dollar_count
            && self.at_file_start == tracker.at_file_start
            && self.state.stack == tracker.stack
    }

    /// Returns `true` when the cursor has reached the end of the source tail.
    pub(crate) fn is_eof(&self) -> bool {
        self.cursor.is_eof()
    }

    /// Lex the next token, returning `(token, absolute_byte_offset)`.
    pub(crate) fn next_token(&mut self) -> Option<(Token, u32)> {
        self.next_token_with(LexerState::next_token_at, cfg!(debug_assertions))
    }

    fn next_token_with(
        &mut self,
        mut dispatch: impl FnMut(
            &mut LexerState,
            &mut Cursor,
            u32,
        ) -> (SyntaxKind, Option<DiagnosticKind>),
        assert_advance: bool,
    ) -> Option<(Token, u32)> {
        if self.cursor.is_eof() {
            return None;
        }
        let offset = self.current_offset();
        if self.at_file_start {
            self.at_file_start = false;
            if self.cursor.first() == '#' && self.cursor.second() == '!' {
                let start_remaining = self.cursor.remaining().len();
                self.cursor.eat_while(|c| c != '\n' && c != '\r');
                let len = (start_remaining - self.cursor.remaining().len()) as u32;
                self.pending_dollar_count = 1;
                return Some((Token::new(SyntaxKind::SHEBANG, len), offset));
            }
        }

        let start_remaining = self.cursor.remaining().len();
        let (mut kind, mut diag) = dispatch(&mut self.state, &mut self.cursor, offset);
        let mut len = (start_remaining - self.cursor.remaining().len()) as u32;

        if assert_advance {
            debug_assert!(len > 0, "lexer must always advance");
        }
        if len == 0 {
            self.cursor.advance();
            len = (start_remaining - self.cursor.remaining().len()) as u32;
            kind = SyntaxKind::ERROR;
            diag = diag.or(Some(DiagnosticKind::KUnexpectedChar));
        }

        if kind == SyntaxKind::INTERPOLATION_PREFIX {
            self.pending_dollar_count = len as usize;
        } else if kind == SyntaxKind::STRING_TEMPLATE_START {
            match self.state.mode {
                Mode::SingleLineString {
                    ref mut dollar_count,
                }
                | Mode::MultiLineString {
                    ref mut dollar_count,
                } => *dollar_count = self.pending_dollar_count,
                Mode::Normal => {}
            }
            self.pending_dollar_count = 1;
        } else {
            self.pending_dollar_count = 1;
        }

        if let Some(d) = diag {
            self.state.diagnostics.push(Diagnostic::new(
                d,
                rowan::TextRange::at(rowan::TextSize::from(offset), rowan::TextSize::from(len)),
            ));
        }

        Some((Token::new(kind, len), offset))
    }

    /// Return diagnostics collected before resyncing ahead of EOF.
    pub(crate) fn into_diagnostics_before_eof(self) -> Vec<Diagnostic> {
        self.state.diagnostics
    }

    /// Emit any EOF unclosed-context diagnostic and return all diagnostics.
    pub(crate) fn finish(mut self) -> Vec<Diagnostic> {
        // The last character gives an unclosed context a nonempty range.
        let end = self.current_offset();
        let last = self.source_tail.chars().next_back();
        let start = end - last.map_or(0, |c| c.len_utf8() as u32);
        self.state
            .finish(rowan::TextRange::new(start.into(), end.into()));
        self.state.diagnostics
    }
}

struct LexerState {
    mode: Mode,
    brace_depth: u32,
    stack: Vec<(Mode, u32)>,
    diagnostics: Vec<Diagnostic>,
    /// How many `$` directly ahead belong to a run already read to its end
    /// and found to open no string, so none of them needs to look again.
    bare_dollars: usize,
}

impl LexerState {
    fn next_token(&mut self, cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
        let offset = cursor.pos_within_token();
        self.next_token_at(cursor, offset)
    }

    fn next_token_at(
        &mut self,
        cursor: &mut Cursor,
        offset: u32,
    ) -> (SyntaxKind, Option<DiagnosticKind>) {
        match self.mode {
            Mode::Normal => self.lex_code(cursor),
            Mode::SingleLineString { .. } | Mode::MultiLineString { .. } => {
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

    /// Report the context that the end of the file leaves open, at `last`.
    fn finish(&mut self, last: rowan::TextRange) {
        let kind = match self.mode {
            Mode::MultiLineString { .. } => DiagnosticKind::KUnterminatedMultilineString,
            _ if !self.stack.is_empty() => DiagnosticKind::KUnterminatedInterpolation,
            Mode::SingleLineString { .. } => DiagnosticKind::KUnterminatedString,
            Mode::Normal => return,
        };
        self.diagnostics.push(Diagnostic::new(kind, last));
    }

    /// Lex one token of code, outside any string's text.
    fn lex_code(&mut self, cursor: &mut Cursor) -> (SyntaxKind, Option<DiagnosticKind>) {
        let c = cursor.first();

        // The compiler's white space is space, tab, form feed and line feed, to
        // which it converts each CR and CRLF. A vertical tab, U+0085, U+2028 and
        // U+2029 are bad characters to it.
        if is_horizontal_whitespace(c) {
            cursor.eat_while(is_horizontal_whitespace);
            return (SyntaxKind::WHITESPACE, None);
        }

        if c == '\n' {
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
                    let closed = lex_block_comment(cursor);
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
            self.mode = if cursor.second() == '"' && cursor.third() == '"' {
                cursor.advance();
                cursor.advance();
                Mode::MultiLineString { dollar_count: 1 }
            } else {
                Mode::SingleLineString { dollar_count: 1 }
            };
            cursor.advance();
            return (SyntaxKind::STRING_TEMPLATE_START, None);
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
            return number::lex_number_after_dot(cursor);
        }

        // Backtick identifiers
        if c == '`' {
            return string::lex_backtick_ident(cursor);
        }

        // Identifiers and keywords
        if is_kotlin_identifier_start(c) {
            let remaining = cursor.remaining();
            cursor.advance();
            cursor.eat_while(is_kotlin_identifier_part);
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
            if !self.stack.is_empty() {
                self.brace_depth += 1;
            }
            return (SyntaxKind::L_BRACE, None);
        }
        if c == '}' {
            cursor.advance();
            if !self.stack.is_empty() {
                if self.brace_depth <= 1 {
                    if let Some((prev_mode, prev_depth)) = self.stack.pop() {
                        self.mode = prev_mode;
                        self.brace_depth = prev_depth;
                    }
                    return (SyntaxKind::TEMPLATE_ENTRY_END, None);
                } else {
                    self.brace_depth -= 1;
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
            if self.bare_dollars > 0 {
                self.bare_dollars -= 1;
            } else {
                let rest = cursor.remaining();
                let after_dollars = rest.trim_start_matches('$');
                if after_dollars.starts_with('"') {
                    cursor.eat_while(|ch| ch == '$');
                    return (SyntaxKind::INTERPOLATION_PREFIX, None);
                }
                self.bare_dollars = rest.len() - after_dollars.len() - 1;
            }
        }

        // Unknown character — classify by character type
        cursor.advance();
        let diag = if c.is_control() {
            DiagnosticKind::KIllegalChar
        } else if is_kotlin_identifier_part(c) {
            // The one identifier character that starts no token: a digit outside
            // ASCII, such as the Arabic-Indic `٤`.
            DiagnosticKind::KIllegalNonAsciiDigit
        } else {
            DiagnosticKind::KUnexpectedChar
        };
        (SyntaxKind::ERROR, Some(diag))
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
    let mut lexer = KotlinIncrementalLexer::new_full(input);

    while let Some((token, _)) =
        lexer.next_token_with(|state, cursor, _| dispatch(state, cursor), assert_advance)
    {
        tokens.push(token);
    }

    let diagnostics = lexer.finish();
    LexOutput {
        tokens,
        diagnostics,
    }
}

/// Whether `c` is Kotlin white space within a line.
pub(crate) fn is_horizontal_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{000C}')
}

mod number;
mod string;

#[cfg(test)]
mod tests {
    use rowan::TextRange;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_syntax_kind::SyntaxKind;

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
