// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The core Parser struct — token navigation, event emission, error handling.

use std::cell::Cell;

use crate::parser::diagnostic::DiagnosticKind;
use vlie_common::SyntaxKind;

use super::ParseMode;
use super::event::{ErrorSpan, Event};
use super::marker::Marker;
use super::token_source::TokenSource;

mod speculation;

pub(crate) use speculation::PropertyPart;
use speculation::Speculations;

/// Maximum errors before suppression.
const MAX_ERRORS_PER_FILE: u32 = 100;

/// Maximum tokens one recovery step skips.
pub(crate) const MAX_RECOVERY_TOKENS: u32 = 50;

/// Default fuel budget — prevents infinite loops.
const DEFAULT_FUEL: u32 = 256;

/// How a recovery skip ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SkipEnd {
    /// The skip reached the token it looks for, or the end of the file.
    RecoveryPoint,
    /// The skip passed `MAX_RECOVERY_TOKENS` tokens short of it. The tokens
    /// left belong to the same fault.
    Budget,
}

/// The core parser struct. Navigates tokens and emits events.
pub(crate) struct Parser<'t> {
    pub(super) source: TokenSource<'t>,
    /// Current position in meaningful token stream.
    pos: usize,
    /// Event stream.
    pub(super) events: Vec<Event>,
    /// Fuel counter.
    fuel: Cell<u32>,
    /// Kotlin: newline significance depth. 0 = newlines significant.
    newline_depth: u32,
    /// Number of errors emitted so far.
    error_count: u32,
    /// True after a recovery skip stopped at its token budget inside a fault:
    /// the tokens left are that fault's, so no error is reported for them until
    /// the parser passes a `;`, `{` or `}`.
    silent_recovery: bool,
    /// True once a PrematureEOF diagnostic has been emitted; suppresses duplicates.
    premature_eof_emitted: bool,
    /// Pending split token remainder.
    pending_split: Option<SyntaxKind>,
    /// When true, the parser is at a `when` guard's own level, where `x ->`,
    /// `(x) ->` and `(x, y) ->` aren't lambdas, so the guard ends at the
    /// switch arrow.
    no_inferred_lambda: bool,
    /// When true, trailing `{ }` is NOT consumed as a lambda call suffix.
    /// Used in delegation expressions (`by expr`) where `{` starts the class body,
    /// outside any brackets of the expression.
    pub(crate) no_trailing_lambda: bool,
    /// Depth of class/object/interface body nesting. > 0 means inside a class body.
    pub(crate) class_body_depth: u32,
    /// Whether the innermost declaration context is a local statement body.
    pub(crate) in_local_body: bool,
    /// Parse mode: Full or Diet.
    pub(crate) mode: ParseMode,
    /// Nesting depth of bodies kept in full inside a diet parse (see `with_full_bodies`).
    full_body_depth: u32,
    /// Context-specific diagnostic kind for recovery.
    /// Set by inner parsers (e.g. type parse sets KtUnexpectedInType). Recovery helpers
    /// call `context_kind()` to retrieve the corresponding kind for the current context.
    pub(crate) context_error_code: Option<DiagnosticKind>,
    /// Set by modifier-parsing to signal whether the current method/function declaration
    /// requires a body. `true` for concrete (non-abstract, non-native, non-external)
    /// declarations; `false` for abstract/native/external/interface-implicit-abstract.
    /// Consumed by `parse_method_after_name` / `parse_function_declaration` to decide
    /// whether a missing body should emit an ERROR node + diagnostic.
    pub(crate) method_body_required: bool,
    /// When > 0, all method/function members are implicitly no-body (e.g. inside a Java
    /// `interface` or `@interface`). `parse_modifiers` will not set `method_body_required`
    /// to `true` while this is nonzero.
    pub(crate) implicit_no_body_depth: u32,
    /// Byte offset of the most recently emitted non-bump error, used to suppress
    /// duplicate diagnostics at the same position when multiple `kt_expect` calls
    /// fail on the same token during recovery.
    last_error_offset: Option<u32>,
    /// The error frontier, when the language reports syntax errors as javac
    /// does: the furthest position an error was found at. A later error at
    /// or before it is a consequence of that error, so it isn't reported.
    frontier: Option<ErrorFrontier>,
    /// Where [`Parser::move_error_mark_back`] was last called, where the next
    /// missing token is still reported.
    mark_moved_back_at: Option<MovedMark>,
    /// The start and the end of the annotations past the end the parser is
    /// limited to, which belong to the member after it.
    annotations_past_limit: Option<(u32, u32)>,
    /// What the speculative parses have answered so far.
    speculations: Speculations,
}

/// A place the error mark was moved back at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct MovedMark {
    /// The token position the parser stood at.
    pos: usize,
    /// The offset a token missing there is reported at.
    missing_at: u32,
}

/// Where the last syntax error stands, for a language that reports one error
/// per fault the way javac's parser does (ADR-0404).
///
/// Every error has an anchor: the start of the token it's found at, or, for a
/// missing token, the end of the token before it. An error whose anchor isn't
/// past the frontier is reported by none, and every error, reported or not,
/// moves the frontier to its anchor. A fault the lexer reported counts as an
/// error at its position once the parser reaches its token.
#[derive(Debug, Clone)]
struct ErrorFrontier {
    /// The furthest anchor so far, `None` before the first error.
    at: Option<u32>,
    /// The anchor before the last token consumed as an error, and the end of
    /// that token, which `at` advanced to. javac's mark is still the first,
    /// and the end of the file after the token is past it.
    consumed: Option<(u32, u32)>,
    /// The start of the furthest token the parser stood at when it found an
    /// error, or the one after a token it consumed as an error: a body
    /// standing at or before it is still inside the fault, and resynchronizes.
    error_end: Option<u32>,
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

/// Opaque checkpoint for speculative parsing.
///
/// It holds the error bookkeeping as well as the position and event count,
/// because a rollback discards the speculative pass's error events: if the
/// bookkeeping survived, the committed pass would see its own first error as a
/// duplicate of one that no longer exists and drop it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Checkpoint {
    pos: usize,
    event_len: usize,
    pending_split: Option<SyntaxKind>,
    error_count: u32,
    silent_recovery: bool,
    last_error_offset: Option<u32>,
    premature_eof_emitted: bool,
    frontier_at: Option<u32>,
    consumed: Option<(u32, u32)>,
    mark_moved_back_at: Option<MovedMark>,
    error_end: Option<u32>,
}

impl<'t> Parser<'t> {
    /// Create a new parser from token source in the given parse mode.
    pub fn new(source: TokenSource<'t>, mode: ParseMode) -> Self {
        let cap = source.len() * 3;
        Parser {
            source,
            pos: 0,
            events: Vec::with_capacity(cap),
            fuel: Cell::new(DEFAULT_FUEL),
            newline_depth: 0,
            error_count: 0,
            silent_recovery: false,
            premature_eof_emitted: false,
            pending_split: None,
            no_inferred_lambda: false,
            no_trailing_lambda: false,
            class_body_depth: 0,
            in_local_body: false,
            mode,
            full_body_depth: 0,
            context_error_code: None,
            last_error_offset: None,
            mark_moved_back_at: None,
            annotations_past_limit: None,
            method_body_required: false,
            implicit_no_body_depth: 0,
            frontier: None,
            speculations: Speculations::default(),
        }
    }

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
    fn cover_lexer_error(&mut self, pos: usize) {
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
            self.mark_moved_back_at = Some(MovedMark {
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
            // A fault that loses no token, such as a bad Unicode escape, is
            // inside a comment that closes.
            frontier
                .lexer_faults_within(start, end)
                .iter()
                .any(|fault| fault.token_lost)
                .then_some(end)
        })
    }

    /// Returns `true` when the parser is in diet mode (body-skipping mode).
    #[inline]
    ///
    /// A body kept in full inside a diet parse (a Kotlin `inline` function's) reports
    /// `false`, so every declaration inside it parses as it does in a full parse.
    pub(crate) fn is_diet(&self) -> bool {
        self.mode == ParseMode::Diet && self.full_body_depth == 0
    }

    /// Run `f` with bodies kept in full even in diet mode.
    pub(crate) fn with_full_bodies<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.full_body_depth += 1;
        let result = f(self);
        self.full_body_depth -= 1;
        result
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

    /// Parse up to the absolute meaningful token position `end`.
    ///
    /// The boundary acts as EOF for grammar rules. Its caller reports the
    /// recovery diagnostic after restoring the enclosing view. `annotations`
    /// are the start and the end of those that begin at `end`, if any do.
    pub(crate) fn with_token_limit<T>(
        &mut self,
        end: usize,
        annotations: Option<(u32, u32)>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = self.source.set_end(end);
        let outer = std::mem::replace(&mut self.annotations_past_limit, annotations);
        let result = f(self);
        self.annotations_past_limit = outer;
        self.source.set_end(previous);
        self.refuel();
        result
    }

    // === Navigation ===

    /// Kind of current meaningful token. Returns EOF at end.
    /// Consumes fuel to detect infinite loops.
    pub fn current(&self) -> SyntaxKind {
        if let Some(kind) = self.pending_split {
            return kind;
        }
        let fuel = self.fuel.get();
        if fuel == 0 {
            // Fuel exhausted — parser is stuck. Return EOF to stop parsing
            // gracefully instead of panicking. Error recovery should have
            // kicked in before this point; if we reach here, the input is
            // malformed enough that no recovery rule matched.
            return SyntaxKind::EOF;
        }
        self.fuel.set(fuel - 1);
        self.source.kind_at(self.pos)
    }

    /// Lookahead: kind of nth meaningful token ahead (0 = current).
    /// Does NOT consume fuel.
    pub fn nth(&self, n: usize) -> SyntaxKind {
        if n == 0
            && let Some(kind) = self.pending_split
        {
            return kind;
        }
        self.source.kind_at(self.pos + n)
    }

    /// Is current token `kind`?
    #[inline]
    pub fn at(&self, kind: SyntaxKind) -> bool {
        self.current() == kind
    }

    /// Text of current meaningful token.
    pub fn current_text(&self) -> &str {
        self.source.text_at(self.pos)
    }

    /// Is current token an identifier with the given text?
    #[inline]
    pub(crate) fn at_ident(&self, text: &str) -> bool {
        self.at(SyntaxKind::IDENT) && self.current_text() == text
    }

    /// Is nth token ahead an identifier with the given text?
    #[inline]
    pub(crate) fn nth_is_ident(&self, n: usize, text: &str) -> bool {
        self.nth(n) == SyntaxKind::IDENT && self.nth_text(n) == text
    }

    /// Text of the nth token ahead.
    pub fn nth_text(&self, n: usize) -> &str {
        self.source.text_at(self.pos + n)
    }

    /// True if parser is at EOF.
    #[inline]
    pub fn at_end(&self) -> bool {
        self.current() == SyntaxKind::EOF
    }

    /// Current token position in the stream.
    pub fn current_pos(&self) -> usize {
        self.pos
    }

    /// Kind of the meaningful token `n` before the current one (1 = the token
    /// just consumed), or EOF before the first token.
    pub(crate) fn nth_back(&self, n: usize) -> SyntaxKind {
        self.pos
            .checked_sub(n)
            .map_or(SyntaxKind::EOF, |pos| self.source.kind_at(pos))
    }

    /// True if there are unconsumed tokens remaining (regardless of fuel).
    pub(crate) fn has_remaining_tokens(&self) -> bool {
        self.source.kind_at(self.pos) != SyntaxKind::EOF
    }

    /// Reset fuel (used for recovery after fuel exhaustion).
    pub(crate) fn refuel(&self) {
        self.fuel.set(DEFAULT_FUEL);
    }

    /// Returns whether a lambda with inferred parameters is suppressed, as it
    /// is at a switch label's `when` guard's own level.
    pub(crate) fn no_inferred_lambda(&self) -> bool {
        self.no_inferred_lambda
    }

    /// Execute `f` at a `when` guard's own level, where a `->` after `x` or
    /// `(x)` is the switch arrow.
    pub(crate) fn at_guard_level<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.with_no_inferred_lambda(true, f)
    }

    /// Execute `f` in a construct whose own delimiters close before any switch
    /// arrow, such as an argument list, a block, an array initializer, a class
    /// body, a lambda body or a switch body, so every lambda form is a lambda
    /// there again.
    pub(crate) fn below_guard_level<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.with_no_inferred_lambda(false, f)
    }

    fn with_no_inferred_lambda<T>(&mut self, value: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        let prev = std::mem::replace(&mut self.no_inferred_lambda, value);
        let result = f(self);
        self.no_inferred_lambda = prev;
        result
    }

    // === Consumption ===

    /// Consume current token. Emits Token event. Resets fuel.
    pub fn bump(&mut self) {
        if self.source.is_at_recovery_end(self.pos) {
            return;
        }
        if let Some(kind) = self.pending_split.take() {
            self.events.push(Event::Token {
                kind,
                n_raw_tokens: 1,
            });
            self.pos += 1;
            self.fuel.set(DEFAULT_FUEL);
            return;
        }
        let kind = self.source.kind_at(self.pos);
        debug_assert_ne!(kind, SyntaxKind::EOF, "bump() called at EOF");
        self.events.push(Event::Token {
            kind,
            n_raw_tokens: 1,
        });
        self.cover_lexer_error(self.pos);
        if matches!(
            kind,
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE
        ) {
            self.silent_recovery = false;
        }
        self.pos += 1;
        self.fuel.set(DEFAULT_FUEL);
    }

    /// Whether no further error is reported: the file's error cap is spent, or
    /// a recovery skip stopped at its budget and the fault goes on.
    #[inline]
    fn errors_closed(&self) -> bool {
        self.errors_stopped() || self.source.is_at_recovery_end(self.pos)
    }

    /// Whether the parser reports nothing more for now, wherever it stands.
    fn errors_stopped(&self) -> bool {
        self.silent_recovery || self.error_count >= MAX_ERRORS_PER_FILE
    }

    /// Consume current token, remapping its kind.
    pub fn bump_remap(&mut self, kind: SyntaxKind) {
        if self.source.is_at_recovery_end(self.pos) {
            return;
        }
        if self.pending_split.is_some() {
            self.pending_split = None;
            self.events.push(Event::Token {
                kind,
                n_raw_tokens: 1,
            });
            self.pos += 1;
            self.fuel.set(DEFAULT_FUEL);
            return;
        }
        debug_assert_ne!(
            self.source.kind_at(self.pos),
            SyntaxKind::EOF,
            "bump_remap() called at EOF"
        );
        self.events.push(Event::Token {
            kind,
            n_raw_tokens: 1,
        });
        self.cover_lexer_error(self.pos);
        self.pos += 1;
        self.fuel.set(DEFAULT_FUEL);
    }

    /// Consume any single token. Used in error recovery, which can find none
    /// left: past the recursion budget it takes the rest of the file at once.
    #[inline]
    pub fn bump_any(&mut self) {
        if !self.at_end() {
            self.bump();
        }
    }

    /// Consume current token if it matches `kind`. Returns true if consumed.
    pub fn eat(&mut self, kind: SyntaxKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    // === Token Splitting ===

    /// Split the current compound token and consume only the first character.
    pub fn bump_split(&mut self, consumed: SyntaxKind, remainder: SyntaxKind) {
        self.events.push(Event::Token {
            kind: consumed,
            n_raw_tokens: 0,
        });
        self.pending_split = Some(remainder);
        self.fuel.set(DEFAULT_FUEL);
    }

    // === Node Management ===

    /// Start a new node. Returns a Marker.
    pub fn start(&mut self) -> Marker {
        let pos = self.events.len() as u32;
        self.events.push(Event::Placeholder);
        Marker::new(pos)
    }

    // === Error Emission ===

    /// Stop descending past the thread's recursion budget (REQ-9889): report
    /// `kind` once at the current token, and wrap the rest of the nested
    /// construct in one `ERROR` node, up to the next `;` or the closer that
    /// ends the construct's enclosing group. Always consumes at least one token
    /// unless at the end or at that closer, so the caller can't loop on it.
    pub(crate) fn depth_exceeded(&mut self, kind: DiagnosticKind) {
        let m = self.start();
        self.error_diagnostic(kind);
        let mut open: u32 = 0;
        while !self.at_end() {
            match self.current() {
                SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET | SyntaxKind::L_BRACE => open += 1,
                SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET | SyntaxKind::R_BRACE => {
                    if open == 0 {
                        break;
                    }
                    open -= 1;
                }
                SyntaxKind::SEMICOLON if open == 0 => break,
                _ => {}
            }
            self.bump_any();
        }
        m.complete(self, SyntaxKind::ERROR);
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
            offset: Some(anchor),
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
            offset: Some(offset),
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
            offset: Some(start),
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
            offset: Some(start),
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
            offset: Some(start),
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
                offset: Some(start),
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
                    offset: Some(offset),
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

    /// Skip tokens, wrapping them in one `ERROR` node and reporting nothing,
    /// until `at_recovery_point` holds, the file ends, or
    /// [`MAX_RECOVERY_TOKENS`] tokens are skipped, so one fault cannot swallow
    /// the rest of the file. `at_recovery_point` runs once for each token
    /// before it is skipped, and not for a token the budget leaves behind.
    pub(crate) fn skip_to_recovery_point(
        &mut self,
        at_recovery_point: impl FnMut(&Parser<'t>) -> bool,
    ) -> SkipEnd {
        let mut node = None;
        let end = self.skip_bounded(at_recovery_point, |p| node = Some(p.start()));
        if let Some(node) = node {
            node.complete(self, SyntaxKind::ERROR);
        }
        end
    }

    /// Like [`skip_to_recovery_point`](Self::skip_to_recovery_point), for a
    /// caller that opened the `ERROR` node `node` ahead of the skip, to hold
    /// the error it reported for the fault. The node always completes.
    pub(crate) fn skip_into_error(
        &mut self,
        node: Marker,
        at_recovery_point: impl FnMut(&Parser<'t>) -> bool,
    ) -> SkipEnd {
        let end = self.skip_bounded(at_recovery_point, |_| {});
        node.complete(self, SyntaxKind::ERROR);
        end
    }

    /// The skip loop. `before_first` runs before the first token is skipped.
    /// A stop at the budget leaves the parser in silent recovery: the tokens
    /// left still belong to the fault, so the loop that resumes reports nothing
    /// for them until it passes a `;`, `{` or `}`.
    fn skip_bounded(
        &mut self,
        mut at_recovery_point: impl FnMut(&Parser<'t>) -> bool,
        before_first: impl FnOnce(&mut Self),
    ) -> SkipEnd {
        let mut before_first = Some(before_first);
        let mut skipped = 0u32;
        loop {
            if self.at_end() {
                return SkipEnd::RecoveryPoint;
            }
            if skipped >= MAX_RECOVERY_TOKENS {
                self.silent_recovery = true;
                return SkipEnd::Budget;
            }
            if at_recovery_point(self) {
                self.silent_recovery = false;
                return SkipEnd::RecoveryPoint;
            }
            if let Some(before_first) = before_first.take() {
                before_first(self);
            }
            self.bump_any();
            skipped += 1;
        }
    }

    // === Diet Mode (Body Skipping) ===

    /// Skip a brace-delimited block in diet mode, emitting a `BLOCK_STUB` node.
    ///
    /// The current token must be `{`. The scan ends after its matching `}` or at EOF.
    pub(crate) fn diet_skip_block(&mut self) {
        debug_assert!(self.at(SyntaxKind::L_BRACE));
        let m = self.start();
        let mut depth: u32 = 0;
        loop {
            match self.current() {
                SyntaxKind::L_BRACE => {
                    depth += 1;
                    self.bump();
                }
                SyntaxKind::R_BRACE => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    self.bump();
                    if depth == 0 {
                        break;
                    }
                }
                SyntaxKind::EOF => break,
                _ => self.bump(),
            }
        }
        m.complete(self, SyntaxKind::BLOCK_STUB);
    }

    /// Skip a Kotlin expression body (`= expr`) in diet mode, emitting an `EXPRESSION_BODY_STUB` node.
    ///
    /// Precondition: current token is `=`.
    pub(crate) fn diet_skip_expression_body(&mut self) {
        debug_assert!(self.at(SyntaxKind::EQ));
        let m = self.start();
        self.bump(); // =
        self.diet_skip_expression(m);
    }

    /// Skip a Kotlin expression after `=` or `by` into the open stub marker.
    ///
    /// The scan is balanced over `()`, `[]` and `{}` and ends where the full parser
    /// ends the expression: at a `;`, an unmatched closer, EOF, a declaration that an
    /// unclosed `(` or `[` runs into, or the start of a line when the expression is
    /// complete and the line's first token cannot continue it
    /// (see [`Parser::expression_ends_before_newline`]). Between braces only braces
    /// count, because the full parser ends a list left open there at the `}`.
    pub(crate) fn diet_skip_expression(&mut self, m: Marker) {
        if self.at_non_expr_declaration_keyword() {
            m.complete(self, SyntaxKind::EXPRESSION_BODY_STUB);
            return;
        }
        let mut paren_depth: u32 = 0;
        let mut bracket_depth: u32 = 0;
        let mut brace_depth: u32 = 0;
        // An expression can start on the next line with a token such as `object`.
        let start = self.pos;
        // `if (...)`, `while (...)`, `for (...)`, `when (...)` and `catch (...)` need a body
        // after their parenthesized header, so the `)` that closes one does not end an
        // expression.
        let mut header_pending = false;
        let mut in_header = false;
        let mut header_close: Option<usize> = None;
        loop {
            let top = paren_depth == 0 && bracket_depth == 0 && brace_depth == 0;
            let kind = self.current();
            match kind {
                SyntaxKind::EOF => break,
                SyntaxKind::R_PAREN if brace_depth == 0 && paren_depth == 0 => break,
                SyntaxKind::R_BRACKET if brace_depth == 0 && bracket_depth == 0 => break,
                SyntaxKind::R_BRACE if brace_depth == 0 => break,
                SyntaxKind::SEMICOLON if brace_depth == 0 => break,
                _ => {}
            }
            if !top && brace_depth == 0 && self.at_declaration_in_open_list() {
                break;
            }
            if top && self.pos != start {
                // A keyword that cannot start an expression ends it wherever it stands, as
                // the full parser leaves it to the enclosing declaration list. After `.`,
                // `?.` or `::` the full parser reads any keyword as a member name instead.
                let member_name = matches!(
                    self.source.kind_at(self.pos - 1),
                    SyntaxKind::DOT | SyntaxKind::SAFE_DOT | SyntaxKind::COLON_COLON
                );
                if self.at_non_expr_declaration_keyword() && !member_name {
                    break;
                }
                if self.source.has_newline_before(self.pos)
                    && self.expression_ends_before_newline(header_close)
                {
                    break;
                }
            }
            match kind {
                SyntaxKind::L_BRACE => brace_depth += 1,
                SyntaxKind::R_BRACE => brace_depth -= 1,
                _ if brace_depth > 0 => {}
                SyntaxKind::L_PAREN => {
                    if top && header_pending {
                        in_header = true;
                    }
                    paren_depth += 1;
                }
                SyntaxKind::R_PAREN => {
                    paren_depth -= 1;
                    if paren_depth == 0 && in_header {
                        in_header = false;
                        header_close = Some(self.pos);
                    }
                }
                SyntaxKind::L_BRACKET => bracket_depth += 1,
                SyntaxKind::R_BRACKET => bracket_depth -= 1,
                _ => {}
            }
            header_pending = top
                && (matches!(
                    kind,
                    SyntaxKind::KT_IF_KW
                        | SyntaxKind::KT_WHILE_KW
                        | SyntaxKind::KT_FOR_KW
                        | SyntaxKind::KT_WHEN_KW
                ) || (kind == SyntaxKind::IDENT && self.current_text() == "catch"));
            self.bump();
        }
        m.complete(self, SyntaxKind::EXPRESSION_BODY_STUB);
    }

    /// Whether a declaration starts at the current token, between a `(` or a `[` and its
    /// closer, and so shows that the closer is missing. The `val` that opens the subject
    /// of a `when` belongs there, and so does the function an operator takes as its
    /// operand.
    fn at_declaration_in_open_list(&self) -> bool {
        let previous = self.source.kind_at(self.pos - 1);
        let opens_when_subject = self.pos > 1
            && previous == SyntaxKind::L_PAREN
            && self.source.kind_at(self.pos - 2) == SyntaxKind::KT_WHEN_KW;
        if opens_when_subject {
            return false;
        }
        let awaits_operand = !can_end_expression(previous)
            && !matches!(
                previous,
                SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET | SyntaxKind::COMMA
            );
        match crate::parser::kotlin::statements::declaration_on_new_line(self) {
            Some(SyntaxKind::KT_FUN_KW) if awaits_operand => false,
            _ => crate::parser::kotlin::statements::at_declaration_after_unclosed_list(self),
        }
    }

    /// Whether an expression ends at the newline before the current token, as the full
    /// Kotlin parser ends it: the previous token can end an expression (an operator, `as`,
    /// `else` or an `if (...)` header still awaits an operand, as does a trailing `and`/`shl`-style infix name) and
    /// the current token is not one that continues an expression across a newline (a token
    /// accepted by `kotlin::newlines::is_continuation_op`, or `else`, `catch` or `finally`).
    fn expression_ends_before_newline(&self, header_close: Option<usize>) -> bool {
        debug_assert!(self.pos > 0);
        let prev = self.pos - 1;
        if !can_end_expression(self.source.kind_at(prev)) || header_close == Some(prev) {
            return false;
        }
        // `a and\n b`: a well-known infix function name at the end of a line waits for its
        // right operand.
        if self.source.kind_at(prev) == SyntaxKind::IDENT
            && prev > 0
            && can_end_expression(self.source.kind_at(prev - 1))
            && matches!(
                self.source.text_at(prev),
                "and" | "or" | "xor" | "shl" | "shr" | "ushr" | "to" | "until" | "downTo" | "step"
            )
        {
            return false;
        }
        let current = self.current();
        !(crate::parser::kotlin::newlines::is_continuation_op(current)
            || current == SyntaxKind::KT_ELSE_KW
            || (current == SyntaxKind::IDENT && matches!(self.current_text(), "catch" | "finally")))
    }

    /// Returns `true` when the current token is a hard Kotlin declaration
    /// keyword that can never start an expression (so an empty expression body
    /// like `fun f() =\nval x = 1` ends immediately in diet mode, matching full
    /// mode).
    fn at_non_expr_declaration_keyword(&self) -> bool {
        matches!(
            self.current(),
            SyntaxKind::KT_VAL_KW
                | SyntaxKind::KT_VAR_KW
                | SyntaxKind::KT_CLASS_KW
                | SyntaxKind::KT_INTERFACE_KW
                | SyntaxKind::KT_TYPEALIAS_KW
                | SyntaxKind::IMPORT_KW
                | SyntaxKind::PACKAGE_KW
        )
    }

    // === Kotlin Newline Extensions ===

    /// Disable newline significance (entering `()`, `[]`, `<>`).
    pub fn disable_newlines(&mut self) {
        self.newline_depth += 1;
    }

    /// Re-enable newline significance (leaving `()`, `[]`, `<>`).
    pub fn enable_newlines(&mut self) {
        debug_assert!(self.newline_depth > 0, "enable_newlines: already at 0");
        self.newline_depth -= 1;
    }

    /// Is there a significant newline before the current token?
    pub fn at_newline_boundary(&self) -> bool {
        if self.newline_depth > 0 {
            return false;
        }
        self.source.has_newline_before(self.pos)
    }

    /// Are the current token and the next meaningful token adjacent in the raw
    /// stream with no trivia (whitespace / comments / newlines) between them?
    pub fn current_and_next_adjacent(&self) -> bool {
        self.source.adjacent(self.pos)
    }

    /// Whether the current token directly follows the previous meaningful one,
    /// with no whitespace, comment, or newline between them.
    pub(crate) fn follows_previous_directly(&self) -> bool {
        self.pos > 0 && self.source.adjacent(self.pos - 1)
    }

    /// Is there a newline in the trivia immediately before the `n`th meaningful
    /// token ahead of the current position (0 = current token)? Unlike
    /// `at_newline_boundary`, this ignores `newline_depth` — callers doing
    /// fixed-lookahead disambiguation (not token consumption) need the raw answer.
    pub fn has_newline_before_nth(&self, n: usize) -> bool {
        self.source.has_newline_before(self.pos + n)
    }

    /// Execute `f`, which parses what a pair of brackets encloses, with
    /// newlines disabled. No `{` in there can start the class body that
    /// follows a delegation expression, so lambda call suffixes are allowed:
    /// `by (Sizer { 1 }) { .. }`.
    pub fn with_disabled_newlines<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.disable_newlines();
        let no_trailing_lambda = std::mem::take(&mut self.no_trailing_lambda);
        let result = f(self);
        self.no_trailing_lambda = no_trailing_lambda;
        self.enable_newlines();
        result
    }

    /// Execute `f` with newlines restored to significant (depth reset to 0).
    ///
    /// Use inside block bodies that are syntactically nested inside a
    /// newline-disabling context (e.g. a lambda default value inside a
    /// parameter list), so that statement-separating newlines inside the
    /// block remain significant.
    pub fn with_newlines_reset<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.newline_depth;
        self.newline_depth = 0;
        let result = f(self);
        self.newline_depth = saved;
        result
    }

    /// Returns true if we are currently inside a class/object/interface body.
    pub(crate) fn in_class_body(&self) -> bool {
        self.class_body_depth > 0
    }

    /// Execute `f` in a local statement body, restoring the enclosing context.
    pub(crate) fn with_local_body<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.in_local_body;
        self.in_local_body = true;
        let result = f(self);
        self.in_local_body = saved;
        result
    }

    /// Execute `f` while recording that we are inside a class body.
    pub(crate) fn with_class_body<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.in_local_body;
        self.in_local_body = false;
        self.class_body_depth += 1;
        let result = f(self);
        self.class_body_depth -= 1;
        self.in_local_body = saved;
        result
    }

    // === Backtracking ===

    /// The number of events so far, for [`outer_node_since`](Self::outer_node_since).
    pub(crate) fn event_count(&self) -> usize {
        self.events.len()
    }

    /// The kind of the outermost node parsed from the event `from` on, or
    /// `None` when the parser made none there.
    pub(crate) fn outer_node_since(&self, from: usize) -> Option<SyntaxKind> {
        let mut at = self.events[from..]
            .iter()
            .position(|event| matches!(event, Event::Start { .. } | Event::Token { .. }))?
            + from;
        loop {
            match self.events[at] {
                Event::Start {
                    forward_parent: Some(distance),
                    ..
                } => at += distance as usize,
                Event::Start { kind, .. } => return Some(kind),
                _ => return None,
            }
        }
    }

    /// Save current state for speculative parsing.
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            pos: self.pos,
            event_len: self.events.len(),
            pending_split: self.pending_split,
            error_count: self.error_count,
            silent_recovery: self.silent_recovery,
            last_error_offset: self.last_error_offset,
            mark_moved_back_at: self.mark_moved_back_at,
            premature_eof_emitted: self.premature_eof_emitted,
            frontier_at: self.frontier.as_ref().and_then(|f| f.at),
            consumed: self.frontier.as_ref().and_then(|f| f.consumed),
            error_end: self.frontier.as_ref().and_then(|f| f.error_end),
        }
    }

    /// Rollback to a previously saved checkpoint, discarding the events and
    /// the error bookkeeping recorded since it.
    pub fn rollback(&mut self, checkpoint: Checkpoint) {
        self.pos = checkpoint.pos;
        self.events.truncate(checkpoint.event_len);
        self.pending_split = checkpoint.pending_split;
        self.error_count = checkpoint.error_count;
        self.silent_recovery = checkpoint.silent_recovery;
        self.last_error_offset = checkpoint.last_error_offset;
        self.mark_moved_back_at = checkpoint.mark_moved_back_at;
        self.premature_eof_emitted = checkpoint.premature_eof_emitted;
        if let Some(frontier) = &mut self.frontier {
            frontier.at = checkpoint.frontier_at;
            frontier.consumed = checkpoint.consumed;
            frontier.error_end = checkpoint.error_end;
        }
        self.fuel.set(DEFAULT_FUEL);
    }

    /// Consume the parser and return the event stream.
    pub(crate) fn finish(self) -> Vec<Event> {
        self.events
    }
}

/// Whether a Kotlin token can be the last token of an expression, so that a newline after
/// it may end the expression.
fn can_end_expression(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::UINT_LITERAL
            | SyntaxKind::ULONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::IDENT
            | SyntaxKind::R_PAREN
            | SyntaxKind::R_BRACKET
            | SyntaxKind::R_BRACE
            | SyntaxKind::GT
            | SyntaxKind::QUESTION
            | SyntaxKind::BANG_BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS
            | SyntaxKind::KT_THIS_KW
            | SyntaxKind::KT_SUPER_KW
            | SyntaxKind::KT_NULL_KW
            | SyntaxKind::KT_TRUE_KW
            | SyntaxKind::KT_FALSE_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_BREAK_KW
            | SyntaxKind::KT_CONTINUE_KW
            | SyntaxKind::KT_RETURN_KW
    )
}
