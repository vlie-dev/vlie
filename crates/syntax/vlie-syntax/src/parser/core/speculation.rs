// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Speculative parses that are asked once per place.
//!
//! A speculative parse reads annotations, whose arguments hold whole
//! expressions, so it can hold speculations of its own. The text is read again
//! after a rollback, so an answer is kept: asking again would double the work
//! at each level of nesting.
//!
//! An answer holds only where the parser would read the same way again, so it
//! is kept by [`At`], the position together with the state that steers the
//! parse. The recursion budget is part of it: past the budget, a parse gives
//! up where a shallower one reads on.

use std::collections::{BTreeMap, BTreeSet};

use super::Parser;

/// Where a speculation starts, and everything outside the tokens ahead that
/// steers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    pos: usize,
    /// The end of the token view, which an open member body's recovery can
    /// temporarily place before the end of the file.
    token_end: usize,
    /// How much of the thread's recursion budget is taken.
    depth: u32,
    split_pending: bool,
    newlines_insignificant: bool,
    in_class_body: bool,
    in_local_body: bool,
    bodies_kept: bool,
    no_inferred_lambda: bool,
    no_trailing_lambda: bool,
}

/// What the speculations of one parse have answered.
#[derive(Debug, Default)]
pub(super) struct Speculations {
    no_declaration_at: BTreeSet<At>,
    no_property_part_at: BTreeSet<At>,
    no_type_annotation_arguments_at: BTreeSet<At>,
    missing_braces: BTreeMap<At, bool>,
}

impl Parser<'_> {
    fn here(&self) -> At {
        At {
            pos: self.pos,
            token_end: self.source.end(),
            depth: vlie_runtime::depth::current(),
            split_pending: self.pending_split.is_some(),
            newlines_insignificant: self.newline_depth > 0,
            in_class_body: self.in_class_body(),
            in_local_body: self.in_local_body,
            bodies_kept: self.full_body_depth > 0,
            no_inferred_lambda: self.no_inferred_lambda,
            no_trailing_lambda: self.no_trailing_lambda,
        }
    }

    /// Run `declaration` and keep what it parsed, or roll back when it finds
    /// none, as the drivers do.
    #[cfg(test)]
    fn try_declaration(
        &mut self,
        declaration: impl FnOnce(&mut Self) -> bool,
        run: impl FnOnce(&Self) -> usize,
    ) -> bool {
        let Some((at, checkpoint)) = self.begin_try_declaration() else {
            return false;
        };
        if declaration(self) {
            return true;
        }
        self.fail_try_declaration(at, checkpoint, run);
        false
    }

    /// Begin a trivia-separated type annotation's speculative argument list.
    pub fn begin_type_annotation_arguments(&mut self) -> Option<(At, super::Checkpoint, u32)> {
        let at = self.here();
        (!self
            .speculations
            .no_type_annotation_arguments_at
            .contains(&at))
        .then(|| (at, self.checkpoint(), self.error_count))
    }

    /// Keep a complete error-free list unless it ends immediately before an arrow.
    pub fn finish_type_annotation_arguments(
        &mut self,
        at: At,
        checkpoint: super::Checkpoint,
        errors: u32,
        complete: bool,
    ) {
        if !complete || self.error_count != errors || self.at(vlie_syntax_kind::SyntaxKind::ARROW) {
            self.rollback(checkpoint);
            self.speculations.no_type_annotation_arguments_at.insert(at);
        }
    }

    /// Whether statements of a body whose opening brace is missing are ahead.
    /// Nothing the lookahead parses is kept.
    pub fn peek_missing_brace(&mut self, look: impl FnOnce(&mut Self) -> bool) -> bool {
        let at = self.here();
        if let Some(&known) = self.speculations.missing_braces.get(&at) {
            return known;
        }
        let checkpoint = self.checkpoint();
        let answer = look(self);
        self.rollback(checkpoint);
        self.speculations.missing_braces.insert(at, answer);
        answer
    }

    /// The answer about the statements starting here, if another missing
    /// brace lookahead already read them.
    pub fn missing_brace_at(&self) -> (At, Option<bool>) {
        let at = self.here();
        (at, self.speculations.missing_braces.get(&at).copied())
    }

    /// A declaration that can also stand as a member leaves the answer to
    /// the statements after it. Remember their shared answer at each start.
    pub fn remember_missing_braces(&mut self, positions: Vec<At>, answer: bool) {
        self.speculations
            .missing_braces
            .extend(positions.into_iter().map(|at| (at, answer)));
    }

    /// Begin a memoized speculative declaration attempt for explicit-stack
    /// drivers. Returns `None` if a previous attempt at the same parser state
    /// already found no declaration; otherwise returns the memo key and
    /// rollback checkpoint.
    pub fn begin_try_declaration(&mut self) -> Option<(At, super::Checkpoint)> {
        let at = self.here();
        if self.speculations.no_declaration_at.contains(&at) {
            return None;
        }
        Some((at, self.checkpoint()))
    }

    /// Roll back a failed speculative declaration attempt begun with
    /// [`Self::begin_try_declaration`] and memoize the failure, also for the
    /// `run` tokens from there: from each of them the attempt would read on to
    /// the same place and find none.
    pub fn fail_try_declaration(
        &mut self,
        at: At,
        checkpoint: super::Checkpoint,
        run: impl FnOnce(&Self) -> usize,
    ) {
        self.rollback(checkpoint);
        for offset in 0..run(self).max(1) {
            let pos = at.pos + offset;
            self.speculations.no_declaration_at.insert(At { pos, ..at });
        }
    }

    /// Begin an accessor or backing-field attempt after a positive
    /// lookahead. A malformed annotation can read farther than predicted.
    pub fn begin_try_property_part(&self) -> Option<(At, super::Checkpoint)> {
        let at = self.here();
        (!self.speculations.no_property_part_at.contains(&at)).then(|| (at, self.checkpoint()))
    }

    /// Restore the property boundary when no accessor or backing field
    /// follows the modifiers, remembering that answer across rollbacks.
    pub fn fail_try_property_part(&mut self, at: At, checkpoint: super::Checkpoint) {
        self.rollback(checkpoint);
        self.speculations.no_property_part_at.insert(at);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::ParseMode;
    use super::super::super::event::Event;
    use super::super::super::token_source::TokenSource;
    use super::*;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_lexing::lexer;

    /// A lookahead that finds nothing once the recursion budget is used up.
    fn within_budget(p: &mut Parser) -> bool {
        let Some(_depth) = vlie_runtime::depth::enter() else {
            p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return false;
        };
        true
    }

    #[test]
    fn an_answer_found_past_the_budget_is_not_given_within_it() {
        let source = "a b c";
        let lex = lexer::java::token_stream(source);
        let mut p = Parser::new(TokenSource::new(&lex.tokens, source), ParseMode::Full);

        let held: Vec<_> = std::iter::from_fn(vlie_runtime::depth::enter).collect();
        assert!(!p.try_declaration(within_budget, |_| 1));
        drop(held);

        assert!(p.try_declaration(within_budget, |_| 1));
        assert_eq!(p.current_text(), "a");
        let errors = p.finish().into_iter();
        assert_eq!(
            errors.filter(|e| matches!(e, Event::Error { .. })).count(),
            0
        );
    }

    #[test]
    fn a_run_without_a_declaration_is_read_once() {
        let source = "a b c d";
        let lex = lexer::java::token_stream(source);
        let mut p = Parser::new(TokenSource::new(&lex.tokens, source), ParseMode::Full);

        let mut reads = 0;
        for _ in 0..4 {
            let found = p.try_declaration(
                |_| {
                    reads += 1;
                    false
                },
                |_| 3,
            );
            assert!(!found);
            p.bump();
        }

        assert_eq!(reads, 2, "once for the run and once for the token after it");
    }
}
