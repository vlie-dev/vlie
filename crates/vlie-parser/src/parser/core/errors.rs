// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reporting syntax errors.
//!
//! A rule reports an error by its kind; what is reported at all is decided
//! here: once for a token, once for a fault where the language reports as
//! javac does, and up to the cap for a file.

use vlie_common::SyntaxKind;

use super::Parser;
use crate::parser::event::{ErrorSpan, Event};
use vlie_common::DiagnosticKind;

/// How many errors one parse reports before it reports no more. A parse with
/// this many may have any number of further faults.
pub const MAX_ERRORS_PER_FILE: usize = 100;

/// Where the last syntax error stands, for a language that reports one error
/// per fault the way javac's parser does (ADR-0404).
///
/// Every error has an anchor: the start of the token it's found at, or, for a
/// missing token, the end of the token before it. An error whose anchor isn't
/// past the frontier is reported by none, and every error, reported or not,
/// moves the frontier to its anchor. A fault the lexer reported counts as an
/// error at its position once the parser reaches its token.
#[derive(Debug, Clone)]
pub(super) struct ErrorFrontier {
    /// The furthest anchor so far, `None` before the first error.
    pub(super) at: Option<u32>,
    /// The anchor before the last token consumed as an error, and the end of
    /// that token, which `at` advanced to. javac's mark is still the first,
    /// and the end of the file after the token is past it.
    pub(super) consumed: Option<(u32, u32)>,
    /// The start of the furthest token the parser stood at when it found an
    /// error, or the one after a token it consumed as an error: a body
    /// standing at or before it is still inside the fault, and resynchronizes.
    pub(super) error_end: Option<u32>,
    /// The lexer's faults, in order of their offsets.
    lexer_faults: std::sync::Arc<[LexerFault]>,
}

/// A fault the lexer reported in a token, as the error frontier reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LexerFault {
    /// Where the fault is.
    pub(crate) offset: u32,
    /// Whether the fault leaves no usable token, as an unclosed literal does.
    /// javac reads such a token as an error and never as an operand, so a
    /// token found missing after it is found before it.
    pub(crate) token_lost: bool,
}

impl ErrorFrontier {
    /// Whether an error at `anchor` is past the frontier, found at the end of
    /// the file or not.
    fn passes(&mut self, anchor: u32, at_eof: bool) -> bool {
        let mark = match self.consumed.take() {
            Some((mark, end)) if at_eof && self.at == Some(end) => Some(mark),
            _ => self.at,
        };
        mark.is_none_or(|at| anchor > at)
    }

    /// Advance to the end of a token consumed as an error.
    fn advance_over(&mut self, end: u32) {
        let mark = self.at;
        self.advance(end);
        self.consumed = mark.map(|mark| (mark, end));
    }

    fn advance(&mut self, to: u32) {
        self.at = Some(self.at.map_or(to, |at| at.max(to)));
    }

    fn extend_error_end(&mut self, to: u32) {
        self.error_end = Some(self.error_end.map_or(to, |end| end.max(to)));
    }

    /// The lexer's faults inside `start..end`.
    fn lexer_faults_within(&self, start: u32, end: u32) -> &[LexerFault] {
        let first = self.lexer_faults.partition_point(|f| f.offset < start);
        let last = self
            .lexer_faults
            .partition_point(|f| f.offset < end.max(start + 1));
        &self.lexer_faults[first..last.max(first)]
    }
}

impl<'t> Parser<'t> {
    /// Report syntax errors as javac does, one per fault: an error found at
    /// or before the furthest error so far, or inside a token the lexer
    /// reported a fault in, is that error's consequence (ADR-0404).
    /// `lexer_faults` are the lexer's faults in the parser's tokens.
    pub(crate) fn report_one_error_per_fault(&mut self, mut lexer_faults: Vec<LexerFault>) {
        lexer_faults.sort_unstable_by_key(|f| f.offset);
        self.frontier = Some(ErrorFrontier {
            at: None,
            consumed: None,
            error_end: None,
            lexer_faults: lexer_faults.into(),
        });
    }

    /// Advance the error frontier to the faults the lexer reported in the
    /// token at `pos`.
    pub(super) fn cover_lexer_error(&mut self, pos: usize) {
        let Some(frontier) = &mut self.frontier else {
            return;
        };
        if let Some((start, end)) = self.source.range_at(pos)
            && let Some(last) = frontier.lexer_faults_within(start, end).last()
        {
            let offset = last.offset;
            frontier.advance(offset);
        }
    }

    /// Whether an error anchored at `anchor` is reported, moving the frontier
    /// to it either way.
    fn passes_frontier(&mut self, anchor: u32) -> bool {
        let moved_back = self
            .mark_moved_back_at
            .take()
            .is_some_and(|mark| mark.pos == self.pos);
        if self.source.is_at_recovery_end(self.pos) && !moved_back {
            return false;
        }
        self.cover_lexer_error(self.pos);
        let current = self.current_token_start();
        let at_eof = self.at_end();
        let Some(frontier) = &mut self.frontier else {
            return true;
        };
        let passes = frontier.passes(anchor, at_eof);
        frontier.advance(anchor);
        frontier.extend_error_end(current);
        passes
    }

    /// Move the error frontier back to `to`, an earlier position javac
    /// reports a second error of the fault at. javac's parser drops that
    /// error but keeps its position as the mark, so it reports the token it
    /// finds missing next, even one missing after the token it already
    /// reported. That token is missing at `missing_at`.
    pub(crate) fn move_error_mark_back(&mut self, to: u32, missing_at: u32) {
        if let Some(frontier) = &mut self.frontier {
            frontier.at = Some(to);
            frontier.consumed = None;
            self.last_error_offset = None;
            self.mark_moved_back_at = Some(super::MovedMark {
                pos: self.pos,
                missing_at,
            });
        }
    }

    /// Report the operand missing at the cursor as `kind`. At the end the
    /// parser is limited to, javac reads the annotations past it as the
    /// operand's, which moves its mark back to them.
    pub(crate) fn missing_operand_diagnostic(&mut self, kind: DiagnosticKind) {
        self.error_diagnostic(kind);
        if self.source.is_at_recovery_end(self.pos)
            && let Some((start, end)) = self.annotations_past_limit
        {
            self.move_error_mark_back(start, end);
        }
    }

    /// Whether the next missing token is reported although the parser stands
    /// at the end it is limited to.
    fn reports_past_limit(&self) -> bool {
        self.source.is_at_recovery_end(self.pos)
            && self
                .mark_moved_back_at
                .is_some_and(|mark| mark.pos == self.pos)
    }

    /// Whether the current token is still inside the last fault: the parser
    /// found an error at it, or just consumed the token before it as an
    /// error. A construct's loop resynchronizes from here, skipping tokens
    /// without reporting them, as javac's parser does.
    pub(crate) fn inside_fault(&self) -> bool {
        let current = self.current_token_start();
        self.frontier
            .as_ref()
            .and_then(|f| f.error_end)
            .is_some_and(|end| current <= end)
    }

    /// The end of the token before the current one, where a missing token is
    /// found, or the current token's start at the first token. A token the
    /// lexer lost to a fault isn't read, so a missing token is found at its
    /// start, except at the end of the file, which ends every construct. An
    /// unclosed comment after it runs to the end of the file, and javac reads
    /// it as a token of its own, so a missing token is found at its end.
    fn previous_token_end(&self) -> u32 {
        if let Some(end) = self.unclosed_comment_end() {
            return end;
        }
        let Some((start, end)) = self
            .pos
            .checked_sub(1)
            .and_then(|prev| self.source.range_at(prev))
        else {
            return self.current_token_start();
        };
        let lost = self.frontier.as_ref().is_some_and(|f| {
            f.lexer_faults_within(start, end)
                .iter()
                .any(|fault| fault.token_lost)
        });
        if lost && !self.at_end() { start } else { end }
    }

    /// Whether the `n`th meaningful token ahead (0 = current) is one the
    /// lexer lost to a fault, such as a stray character or an unclosed
    /// literal, which javac's parser reads as its error token.
    pub(crate) fn nth_is_lost(&self, n: usize) -> bool {
        self.source
            .range_at(self.pos + n)
            .zip(self.frontier.as_ref())
            .is_some_and(|((start, end), frontier)| {
                frontier
                    .lexer_faults_within(start, end)
                    .iter()
                    .any(|fault| fault.token_lost)
            })
    }

    /// Whether a comment the lexer found unclosed precedes the current token,
    /// which is then the end of the file.
    pub(crate) fn after_unclosed_comment(&self) -> bool {
        self.unclosed_comment_end().is_some()
    }

    /// The end of a comment the lexer found unclosed among the trivia before
    /// the current token.
    fn unclosed_comment_end(&self) -> Option<u32> {
        let frontier = self.frontier.as_ref()?;
        let first = self
            .pos
            .checked_sub(1)
            .map_or(0, |prev| self.source.raw_index(prev) + 1);
        (first..self.source.raw_index(self.pos)).find_map(|raw| {
            let kind = self.source.raw_kind(raw);
            if !matches!(kind, SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT) {
                return None;
            }
            let start = self.source.raw_offset(raw);
            let end = start + self.source.raw_text(raw).len() as u32;
            frontier
                .lexer_faults_within(start, end)
                .iter()
                .any(|fault| fault.token_lost)
                .then_some(end)
        })
    }

    /// Returns the current Kotlin diagnostic kind, with a catch-all for release builds.
    #[inline]
    pub(crate) fn context_kind(&self) -> DiagnosticKind {
        debug_assert!(
            self.context_error_code.is_some(),
            "context_error_code not set before kt_expect call"
        );
        self.context_kind_or(DiagnosticKind::KUnexpectedInDeclaration)
    }

    /// Returns the diagnostic kind for the current context, or the fallback if none is set.
    #[inline]
    pub(crate) fn context_kind_or(&self, fallback: DiagnosticKind) -> DiagnosticKind {
        self.context_error_code.unwrap_or(fallback)
    }

    /// Whether no further error is reported: the file's error cap is spent, or
    /// a recovery skip stopped at its budget and the fault goes on.
    #[inline]
    fn errors_closed(&self) -> bool {
        self.errors_stopped() || self.source.is_at_recovery_end(self.pos)
    }

    fn errors_stopped(&self) -> bool {
        self.silent_recovery || self.error_count as usize >= MAX_ERRORS_PER_FILE
    }

    /// Emit a typed parse error at the current token's position.
    pub fn error_diagnostic(&mut self, kind: DiagnosticKind) {
        let anchor = self.current_token_start();
        let span = self.next_token_span();
        self.push_error_event(kind, anchor, anchor, span, Box::from([]));
    }

    /// Emit a typed parse error at the current token, for a token javac's
    /// parser rejects where it stands (`syntaxError(token.pos, ..)`). javac
    /// reports it whenever its position lies past the last error, so it
    /// follows a token found missing at the end of the token before, which
    /// [`error_diagnostic`](Self::error_diagnostic) would take for the same
    /// fault.
    pub(crate) fn error_at_token(&mut self, kind: DiagnosticKind) {
        let anchor = self.current_token_start();
        if !self.passes_frontier(anchor) || self.errors_closed() {
            return;
        }
        let span = self.next_token_span();
        self.last_error_offset = Some(anchor);
        self.events.push(Event::Error {
            offset: anchor,
            kind,
            expected: Box::from([]),
            span,
            reported_at: None,
        });
        self.error_count += 1;
    }

    /// Emit a typed parse error over the current token, for a token found
    /// where javac's parser expected another: javac reports the token it
    /// expected missing at the end of the token before, so the error is
    /// found there, and records that position (ADR-0531).
    pub(crate) fn error_after_previous(&mut self, kind: DiagnosticKind) {
        let anchor = self.previous_token_end();
        self.error_found_at(kind, anchor);
    }

    /// Emit a typed parse error over the current token, found where javac
    /// reports it, at `at`, and recording that position (ADR-0531).
    pub(crate) fn error_found_at(&mut self, kind: DiagnosticKind, at: u32) {
        let start = self.current_token_start();
        let span = self.next_token_span();
        self.push_error_event(kind, at, start, span, Box::from([]));
    }

    /// Emit a typed parse error at the current token, found there, for a
    /// fault javac reports once it has entered the declaration, at `at`,
    /// such as a body a method's modifiers contradict, which javac reports
    /// at the method's name (ADR-0531).
    pub(crate) fn error_reported_at(&mut self, kind: DiagnosticKind, at: u32) {
        let start = self.current_token_start();
        let before = self.events.len();
        self.error_diagnostic(kind);
        if let Some(Event::Error { reported_at, .. }) = self.events.get_mut(before)
            && at != start
        {
            *reported_at = Some(at);
        }
    }

    /// Where a missing token before the current one is found, as javac's
    /// parser finds it: the end of the token before.
    pub(crate) fn missing_token_position(&self) -> u32 {
        self.previous_token_end()
    }

    /// Emit a typed parse error over the text from `start` to the end of the
    /// token before the current one, a construct javac's parser reads whole
    /// before it finds the token it expected after it missing, so the error
    /// is found at the current token, and records that position (ADR-0531).
    pub(crate) fn error_before_current(&mut self, kind: DiagnosticKind, start: u32) {
        let anchor = self.current_token_start();
        let end = self.previous_token_text_end();
        if end <= start {
            self.error_diagnostic(kind);
            return;
        }
        self.push_error_event(kind, anchor, start, ErrorSpan::Over(end), Box::from([]));
    }

    /// The span of an error found at the current token: the token, or for a
    /// parser that reports as javac does, the point at the end of the file
    /// there, where javac reports an error its end-of-input token meets.
    fn next_token_span(&self) -> ErrorSpan {
        if self.frontier.is_some() && self.at_end() {
            ErrorSpan::Point
        } else {
            ErrorSpan::NextToken
        }
    }

    pub(crate) fn current_token_start(&self) -> u32 {
        self.source.raw_offset(self.source.raw_index(self.pos))
    }

    /// Emit a typed parse error at the current token's position, recording the
    /// token kinds that would have been valid there. Consumed only by `vlie
    /// check`'s AI-agent output mode (issue #318); every other parse-error call
    /// site uses [`error_diagnostic`](Self::error_diagnostic) and leaves this
    /// empty.
    pub fn error_diagnostic_expecting(&mut self, kind: DiagnosticKind, expected: &[SyntaxKind]) {
        let anchor = self.current_token_start();
        let span = self.next_token_span();
        self.push_error_event(kind, anchor, anchor, span, expected.into());
    }

    /// Emit a typed parse error at the current token that the error frontier
    /// neither suppresses nor moves, for a fault javac reports wherever it
    /// stands, such as a keyword written as a name.
    pub(crate) fn error_beside_frontier(&mut self, kind: DiagnosticKind) {
        if self.errors_closed() {
            return;
        }
        let offset = self.current_token_start();
        let span = self.next_token_span();
        self.events.push(Event::Error {
            offset,
            kind,
            expected: Box::from([]),
            span,
            reported_at: None,
        });
        self.error_count += 1;
    }

    /// Emit `kind` over an `extends` clause that stands where javac expected
    /// another token: from the keyword at the cursor to the end of the names
    /// after it, found at the keyword.
    pub(crate) fn error_at_extends_clause(&mut self, kind: DiagnosticKind) {
        let start = self.current_token_start();
        let mut last = 0;
        while matches!(
            self.nth(last + 1),
            SyntaxKind::IDENT | SyntaxKind::DOT | SyntaxKind::COMMA
        ) {
            last += 1;
        }
        let end = self.nth_token_end(last);
        self.error_over(kind, start, end);
        let current = self.current_token_start();
        if let Some(frontier) = &mut self.frontier {
            frontier.extend_error_end(current);
        }
    }

    /// Emit a typed parse error over `start..end`, text the parser already
    /// read, found at `start`.
    pub(crate) fn error_over(&mut self, kind: DiagnosticKind, start: u32, end: u32) {
        if !self.passes_frontier(start) || self.errors_closed() {
            return;
        }
        self.events.push(Event::Error {
            offset: start,
            kind,
            expected: Box::from([]),
            span: ErrorSpan::Over(end),
            reported_at: None,
        });
        self.error_count += 1;
    }

    /// Emit a typed parse error over `start..end`, text the parser already
    /// read, that javac reports at `reported`, past that text. Like
    /// [`error_beside_frontier`](Self::error_beside_frontier), the error
    /// frontier neither suppresses nor moves it.
    pub(crate) fn error_over_reported_past(
        &mut self,
        kind: DiagnosticKind,
        start: u32,
        end: u32,
        reported: u32,
    ) {
        if self.errors_closed() {
            return;
        }
        self.events.push(Event::Error {
            offset: start,
            kind,
            expected: Box::from([]),
            span: ErrorSpan::Over(end),
            reported_at: Some(reported),
        });
        self.error_count += 1;
    }

    /// Emit a typed parse error over `start..end`, text the parser already
    /// read, found and reported where javac reports it, at `at` (ADR-0531).
    pub(crate) fn error_over_found_at(
        &mut self,
        kind: DiagnosticKind,
        start: u32,
        end: u32,
        at: u32,
    ) {
        if !self.passes_frontier(at) || self.errors_closed() {
            return;
        }
        self.events.push(Event::Error {
            offset: start,
            kind,
            expected: Box::from([]),
            span: ErrorSpan::Over(end),
            reported_at: (at != start).then_some(at),
        });
        self.error_count += 1;
    }

    /// The start of the token before the current one, or the current
    /// token's start at the first token.
    pub(crate) fn previous_token_start(&self) -> u32 {
        self.pos
            .checked_sub(1)
            .and_then(|prev| self.source.range_at(prev))
            .map_or_else(|| self.current_token_start(), |(start, _)| start)
    }

    /// The start of the `n`th meaningful token ahead (0 = current), or the
    /// end of the text past the last.
    pub(crate) fn nth_token_start(&self, n: usize) -> u32 {
        self.source.raw_offset(self.source.raw_index(self.pos + n))
    }

    /// The end of the `n`th meaningful token ahead (0 = current), or the end
    /// of the text past the last.
    pub(crate) fn nth_token_end(&self, n: usize) -> u32 {
        self.source
            .range_at(self.pos + n)
            .map_or_else(|| self.nth_token_start(n), |(_, end)| end)
    }

    /// The end of the current token, or its start at the end of the file.
    pub(crate) fn current_token_end(&self) -> u32 {
        self.nth_token_end(0)
    }

    /// The end of the token before the current one.
    pub(crate) fn previous_token_text_end(&self) -> u32 {
        self.pos
            .checked_sub(1)
            .and_then(|prev| self.source.range_at(prev))
            .map_or_else(|| self.current_token_start(), |(_, end)| end)
    }

    /// Report a missing token at the end of the preceding token, before trivia.
    pub(crate) fn missing_token_diagnostic(&mut self, kind: DiagnosticKind) {
        let anchor = self
            .mark_moved_back_at
            .filter(|mark| mark.pos == self.pos)
            .map_or_else(|| self.previous_token_end(), |mark| mark.missing_at);
        self.push_error_event(kind, anchor, anchor, ErrorSpan::Point, Box::from([]));
    }

    /// Emit an error found at `anchor` whose range covers `span` from
    /// `start`, unless the error frontier holds it back or an error was
    /// already found at the current token, which one fault there reports
    /// once. An anchor apart from `start` is where javac reports it.
    fn push_error_event(
        &mut self,
        kind: DiagnosticKind,
        anchor: u32,
        start: u32,
        span: ErrorSpan,
        expected: Box<[SyntaxKind]>,
    ) {
        let past_limit = self.reports_past_limit();
        if !self.passes_frontier(anchor) {
            return;
        }
        if past_limit && !self.errors_stopped() || !self.errors_closed() {
            let current = self.current_token_start();
            if self.last_error_offset == Some(current) {
                return;
            }
            self.last_error_offset = Some(current);
            self.events.push(Event::Error {
                offset: start,
                kind,
                expected,
                span,
                reported_at: (anchor != start).then_some(anchor),
            });
            self.error_count += 1;
        }
    }

    /// Consume current token wrapped in an ERROR node with a typed diagnostic kind.
    pub fn error_and_bump_diagnostic(&mut self, kind: DiagnosticKind) {
        let anchor = self.current_token_start();
        self.error_and_bump_found_at(kind, anchor);
    }

    /// Consume the current token wrapped in an ERROR node, reporting `kind`
    /// over it, for a token found where javac's parser expected another,
    /// which javac reports at the end of the token before, as
    /// [`error_after_previous`](Self::error_after_previous) does.
    pub(crate) fn error_and_bump_after_previous(&mut self, kind: DiagnosticKind) {
        let anchor = self.previous_token_end();
        self.error_and_bump_found_at(kind, anchor);
    }

    /// Consume the current token wrapped in an ERROR node, reporting `kind`
    /// over it, found where javac reports it, at `anchor` (ADR-0531).
    pub(crate) fn error_and_bump_found_at(&mut self, kind: DiagnosticKind, anchor: u32) {
        let m = self.start();
        if self.passes_frontier(anchor) && !self.errors_closed() {
            let raw_idx = self.source.raw_index(self.pos);
            let offset = self.source.raw_offset(raw_idx);
            if self.last_error_offset != Some(offset) {
                self.last_error_offset = Some(offset);
                let span = self.next_token_span();
                self.events.push(Event::Error {
                    offset,
                    kind,
                    expected: Box::from([]),
                    span,
                    reported_at: (anchor != offset).then_some(anchor),
                });
                self.error_count += 1;
            }
        }
        if !self.at_end() {
            // The token is the fault's own text, so a token found missing
            // after it is the same fault.
            if let Some(frontier) = &mut self.frontier
                && let Some((_, end)) = self.source.range_at(self.pos)
            {
                frontier.advance_over(end);
            }
            self.bump();
            let next = self.current_token_start();
            if let Some(frontier) = &mut self.frontier {
                frontier.extend_error_end(next);
            }
        }
        m.complete(self, SyntaxKind::ERROR);
    }

    /// Emit a diagnostic using the current context kind if set, or the fallback kind.
    #[inline]
    pub fn error_context_diagnostic(&mut self, fallback: DiagnosticKind) {
        let kind = self.context_kind_or(fallback);
        self.error_diagnostic(kind);
    }

    /// Emit a diagnostic + bump using the current context kind if set, or the fallback kind.
    #[inline]
    pub fn error_and_bump_context_diagnostic(&mut self, fallback: DiagnosticKind) {
        let kind = self.context_kind_or(fallback);
        self.error_and_bump_diagnostic(kind);
    }

    /// Consume current token if it matches `kind`. Otherwise emit a typed error.
    ///
    /// When at EOF, always emits `PrematureEOF` (J01053) regardless of `diag`, since the
    /// file ended while more tokens were expected.
    pub fn expect_diagnostic(&mut self, kind: SyntaxKind, diag: DiagnosticKind) -> bool {
        if self.eat(kind) {
            true
        } else if self.at_end() && !self.reports_past_limit() {
            if !self.premature_eof_emitted && !self.source.is_at_recovery_end(self.pos) {
                self.missing_token_diagnostic(DiagnosticKind::JPrematureEOF);
                self.premature_eof_emitted = true;
            }
            false
        } else {
            self.missing_token_diagnostic(diag);
            false
        }
    }

    /// Consume an expected Kotlin token or report its insertion point before trivia.
    ///
    /// Debug builds assert that a diagnostic context is set when the token is missing.
    pub fn kt_expect(&mut self, kind: SyntaxKind) -> bool {
        if self.eat(kind) {
            true
        } else {
            let diag = self.context_kind();
            self.missing_token_diagnostic(diag);
            false
        }
    }

    /// Kotlin expect that reports `diag` when `kind` is missing, leaving the
    /// enclosing context's diagnostic in place afterwards.
    pub fn kt_expect_in(&mut self, kind: SyntaxKind, diag: DiagnosticKind) -> bool {
        let saved = self.context_error_code.replace(diag);
        let found = self.kt_expect(kind);
        self.context_error_code = saved;
        found
    }

    /// Report a missing token at the current token's start for productions with that anchor.
    pub(crate) fn missing_token_at_current(&mut self, kind: DiagnosticKind) {
        let point = self.current_token_start();
        self.push_error_event(kind, point, point, ErrorSpan::Point, Box::from([]));
    }

    /// Kotlin block-close expect.
    ///
    /// `had_content`: true if any statements/members were parsed inside the block.
    /// At EOF, reports one insertion point using the context kind, with
    /// `KExpectedRBrace` as a fallback for an empty block.
    pub fn kt_expect_block_close(&mut self, had_content: bool) -> bool {
        if self.eat(SyntaxKind::R_BRACE) {
            true
        } else if self.at_end() {
            if !self.premature_eof_emitted {
                let diag = if had_content {
                    self.context_kind()
                } else {
                    self.context_kind_or(DiagnosticKind::KExpectedRBrace)
                };
                self.missing_token_diagnostic(diag);
                self.premature_eof_emitted = true;
            }
            false
        } else {
            let diag = self.context_kind();
            self.missing_token_diagnostic(diag);
            false
        }
    }
}
