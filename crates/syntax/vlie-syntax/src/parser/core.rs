// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The core Parser struct: token navigation, consumption and backtracking.
//!
//! Its submodules hold what the grammars build on: error reporting, recovery,
//! body skipping, the state of the Kotlin grammar, and two memos for lookahead.

use std::cell::{Cell, RefCell};

use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use super::ParseMode;
use super::event::Event;
use super::marker::Marker;
use super::token_source::TokenSource;

mod diet;
mod errors;
mod groups;
pub mod java_state;
mod kotlin_state;
pub mod recovery;
mod speculation;

use errors::ErrorFrontier;
pub use errors::MAX_ERRORS_PER_FILE;
use groups::GroupEnds;
pub use java_state::{MethodBodies, Scans};
pub use kotlin_state::{MemberBodies, NewlineState};
pub use speculation::At as SpeculationAt;
use speculation::Speculations;
pub use vlie_lexing::LexerFault;

/// Default fuel budget — prevents infinite loops.
const DEFAULT_FUEL: u32 = 256;

/// The core parser struct. Navigates tokens and emits events.
pub struct Parser<'t> {
    /// Underlying token source.
    pub source: TokenSource<'t>,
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
    pub no_trailing_lambda: bool,
    /// Depth of class/object/interface body nesting. > 0 means inside a class body.
    class_body_depth: u32,
    /// Whether the innermost declaration context is a local statement body.
    pub in_local_body: bool,
    /// Parse mode: Full or Diet.
    mode: ParseMode,
    /// Nesting depth of bodies kept in full inside a diet parse (see `with_full_bodies`).
    full_body_depth: u32,
    /// Context-specific diagnostic kind for recovery.
    /// Set by inner parsers (e.g. type parse sets KtUnexpectedInType). Recovery helpers
    /// call `context_kind()` to retrieve the corresponding kind for the current context.
    pub context_error_code: Option<DiagnosticKind>,
    /// Set by modifier-parsing to signal whether the current method/function declaration
    /// requires a body. `true` for concrete (non-abstract, non-native, non-external)
    /// declarations; `false` for abstract/native/external/interface-implicit-abstract.
    /// Consumed by `parse_method_after_name` / `parse_function_declaration` to decide
    /// whether a missing body should emit an ERROR node + diagnostic.
    pub method_body_required: bool,
    /// Which methods of the enclosing Java type have bodies.
    pub method_bodies: MethodBodies,
    /// Kotlin: whether functions of the innermost class body have bodies.
    pub member_bodies: MemberBodies,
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
    /// The closers of the bracketed groups that lookahead has measured.
    group_ends: RefCell<GroupEnds>,
    /// Memoized forward scans of Java tokens.
    pub scans: Scans,
}

/// A place the error mark was moved back at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct MovedMark {
    /// The token position the parser stood at.
    pos: usize,
    /// The offset a token missing there is reported at.
    missing_at: u32,
}

/// The saved enclosing token limit and its recovery annotations.
pub struct TokenLimit {
    end: usize,
    annotations: Option<(u32, u32)>,
}

/// The state around a body, saved by [`Parser::enter_body_context`].
pub struct BodyContext {
    context_error_code: Option<DiagnosticKind>,
    newline_depth: u32,
    no_inferred_lambda: bool,
    no_trailing_lambda: bool,
    class_body_depth: u32,
    method_body_required: bool,
    method_bodies: MethodBodies,
    member_bodies: MemberBodies,
}

/// Opaque checkpoint for speculative parsing.
///
/// It holds the error bookkeeping as well as the position and event count,
/// because a rollback discards the speculative pass's error events: if the
/// bookkeeping survived, the committed pass would see its own first error as a
/// duplicate of one that no longer exists and drop it.
#[derive(Debug, Clone, Copy)]
pub struct Checkpoint {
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
            method_bodies: MethodBodies::default(),
            member_bodies: MemberBodies::default(),
            frontier: None,
            speculations: Speculations::default(),
            group_ends: RefCell::default(),
            scans: Default::default(),
        }
    }

    /// Let the parser see tokens up to the absolute meaningful position `end`,
    /// and return the end before that for [`Self::leave_token_limit`].
    ///
    /// The boundary acts as EOF for grammar rules. Its caller reports the
    /// recovery diagnostic after restoring the enclosing view.
    pub fn enter_token_limit(&mut self, end: usize, annotations: Option<(u32, u32)>) -> TokenLimit {
        TokenLimit {
            end: self.source.set_end(end),
            annotations: std::mem::replace(&mut self.annotations_past_limit, annotations),
        }
    }

    /// Restore the end saved by [`Self::enter_token_limit`].
    pub fn leave_token_limit(&mut self, saved: &TokenLimit) {
        self.source.set_end(saved.end);
        self.annotations_past_limit = saved.annotations;
        self.refuel();
    }

    /// The absolute meaningful-token end of the parser's current view.
    ///
    /// Forward-scan memos include this end in their key so a scan under a
    /// temporary [`Self::enter_token_limit`] view cannot leak into the
    /// enclosing view after [`Self::leave_token_limit`].
    pub fn token_view_end(&self) -> usize {
        self.source.end()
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

    /// Offset of the `)` closing the `(` `n` tokens ahead.
    pub fn closing_paren(&self, n: usize) -> Option<usize> {
        self.source
            .closing_paren(self.pos + n)
            .map(|close| close - self.pos)
    }

    /// Offset of the `}` closing the `{` `n` tokens ahead.
    pub fn closing_brace(&self, n: usize) -> Option<usize> {
        self.source
            .closing_brace(self.pos + n)
            .map(|close| close - self.pos)
    }

    /// Number of meaningful tokens remaining in the current view.
    pub fn tokens_left(&self) -> usize {
        self.source.end().saturating_sub(self.pos)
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
    pub fn at_ident(&self, text: &str) -> bool {
        self.at(SyntaxKind::IDENT) && self.current_text() == text
    }

    /// Is nth token ahead an identifier with the given text?
    #[inline]
    pub fn nth_is_ident(&self, n: usize, text: &str) -> bool {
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

    /// Kind of the meaningful token at absolute position `pos`.
    #[inline]
    pub fn kind_at(&self, pos: usize) -> SyntaxKind {
        self.source.kind_at(pos)
    }

    /// Text of the meaningful token at absolute position `pos`.
    #[inline]
    pub fn text_at(&self, pos: usize) -> &str {
        self.source.text_at(pos)
    }

    /// Whether a newline precedes the meaningful token at absolute position `pos`.
    #[inline]
    pub fn has_newline_before(&self, pos: usize) -> bool {
        self.source.has_newline_before(pos)
    }

    /// Current token position in the stream.
    pub fn current_pos(&self) -> usize {
        self.pos
    }

    /// Kind of the meaningful token `n` before the current one (1 = the token
    /// just consumed), or EOF before the first token.
    pub fn nth_back(&self, n: usize) -> SyntaxKind {
        self.pos
            .checked_sub(n)
            .map_or(SyntaxKind::EOF, |pos| self.source.kind_at(pos))
    }

    /// True if there are unconsumed tokens remaining (regardless of fuel).
    pub fn has_remaining_tokens(&self) -> bool {
        self.source.kind_at(self.pos) != SyntaxKind::EOF
    }

    /// Reset fuel (used for recovery after fuel exhaustion).
    pub fn refuel(&self) {
        self.fuel.set(DEFAULT_FUEL);
    }

    /// Returns whether a lambda with inferred parameters is suppressed, as it
    /// is at a switch label's `when` guard's own level.
    pub fn no_inferred_lambda(&self) -> bool {
        self.no_inferred_lambda
    }

    /// Set `no_inferred_lambda` to `value` and return its previous value, for
    /// iterative parser stacks that restore state on a heap frame.
    pub fn swap_no_inferred_lambda(&mut self, value: bool) -> bool {
        std::mem::replace(&mut self.no_inferred_lambda, value)
    }

    // === Consumption ===

    /// Consume current token. Emits Token event. Resets fuel.
    ///
    /// Nothing is left to consume at the end of the text, where a grammar rule
    /// that calls this is at fault and a release build ignores the call.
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
        if kind == SyntaxKind::EOF {
            return;
        }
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
        let at_end = self.source.kind_at(self.pos) == SyntaxKind::EOF;
        debug_assert!(!at_end, "bump_remap() called at EOF");
        if at_end {
            return;
        }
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

    // === Bodies ===

    /// Give the body of a method, constructor, function or initializer the
    /// context a new parser has, and return the one around it for
    /// [`Self::leave_body_context`]. Nothing around a body changes how it
    /// parses, so a full parse and a reparse of the body alone agree
    /// (REQ-9883).
    pub fn enter_body_context(&mut self) -> BodyContext {
        BodyContext {
            context_error_code: self.context_error_code.take(),
            newline_depth: std::mem::take(&mut self.newline_depth),
            no_inferred_lambda: std::mem::take(&mut self.no_inferred_lambda),
            no_trailing_lambda: std::mem::take(&mut self.no_trailing_lambda),
            class_body_depth: std::mem::take(&mut self.class_body_depth),
            method_body_required: std::mem::take(&mut self.method_body_required),
            method_bodies: std::mem::take(&mut self.method_bodies),
            member_bodies: std::mem::take(&mut self.member_bodies),
        }
    }

    /// Restore the context saved by [`Self::enter_body_context`].
    pub fn leave_body_context(&mut self, saved: &BodyContext) {
        self.context_error_code = saved.context_error_code;
        self.newline_depth = saved.newline_depth;
        self.no_inferred_lambda = saved.no_inferred_lambda;
        self.no_trailing_lambda = saved.no_trailing_lambda;
        self.class_body_depth = saved.class_body_depth;
        self.method_body_required = saved.method_body_required;
        self.method_bodies = saved.method_bodies;
        self.member_bodies = saved.member_bodies;
    }

    // === Backtracking ===

    /// The number of events so far, for [`outer_node_since`](Self::outer_node_since).
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// Borrow the events emitted so far.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The kind of the outermost node parsed from the event `from` on, or
    /// `None` when the parser made none there.
    pub fn outer_node_since(&self, from: usize) -> Option<SyntaxKind> {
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
        crate::counters::ROLLBACKS.incr();
        let discarded = self.events.len().saturating_sub(checkpoint.event_len);
        crate::counters::EVENTS_DISCARDED.add(discarded as u64);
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
    pub fn finish(self) -> Vec<Event> {
        self.events
    }
}
