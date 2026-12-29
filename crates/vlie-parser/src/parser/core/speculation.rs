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
pub(crate) struct At {
    pos: usize,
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
    property_parts: BTreeMap<At, Option<PropertyPart>>,
    annotated_method_refs: BTreeMap<At, bool>,
}

/// What the annotations and modifiers after a Kotlin property belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropertyPart {
    Accessor,
    BackingField,
}

impl Parser<'_> {
    fn here(&self) -> At {
        At {
            pos: self.pos,
            depth: vlie_common::depth::current(),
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
    /// none. It isn't run again where it has found none.
    #[cfg(test)]
    pub(crate) fn try_declaration(&mut self, declaration: impl FnOnce(&mut Self) -> bool) -> bool {
        let Some((at, checkpoint)) = self.begin_try_declaration() else {
            return false;
        };
        if declaration(self) {
            return true;
        }
        self.fail_try_declaration(at, checkpoint);
        false
    }

    /// Begin a memoized speculative declaration attempt for explicit-stack
    /// drivers. Returns `None` if a previous attempt at the same parser state
    /// already found no declaration; otherwise returns the memo key and
    /// rollback checkpoint.
    pub(crate) fn begin_try_declaration(&mut self) -> Option<(At, super::Checkpoint)> {
        let at = self.here();
        if self.speculations.no_declaration_at.contains(&at) {
            return None;
        }
        Some((at, self.checkpoint()))
    }

    /// Roll back a failed speculative declaration attempt begun with
    /// [`Self::begin_try_declaration`] and memoize the failure.
    pub(crate) fn fail_try_declaration(&mut self, at: At, checkpoint: super::Checkpoint) {
        self.rollback(checkpoint);
        self.speculations.no_declaration_at.insert(at);
    }

    /// The part of a property that `look` finds ahead. Nothing it parses is
    /// kept.
    pub(crate) fn peek_property_part(
        &mut self,
        look: impl FnOnce(&mut Self) -> Option<PropertyPart>,
    ) -> Option<PropertyPart> {
        self.peek(|s| &mut s.property_parts, look)
    }

    /// Whether `look` finds a method reference with an annotated receiver
    /// type ahead. Nothing it parses is kept.
    pub(crate) fn peek_annotated_method_ref(
        &mut self,
        look: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        self.peek(|s| &mut s.annotated_method_refs, look)
    }

    fn peek<T: Copy>(
        &mut self,
        answers: fn(&mut Speculations) -> &mut BTreeMap<At, T>,
        look: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let at = self.here();
        if let Some(&answer) = answers(&mut self.speculations).get(&at) {
            return answer;
        }
        let checkpoint = self.checkpoint();
        let answer = look(self);
        self.rollback(checkpoint);
        answers(&mut self.speculations).insert(at, answer);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::ParseMode;
    use super::super::super::event::Event;
    use super::super::super::token_source::TokenSource;
    use super::*;
    use crate::lexer;
    use crate::parser::diagnostic::DiagnosticKind;

    /// A lookahead that finds nothing once the recursion budget is used up.
    fn within_budget(p: &mut Parser) -> bool {
        let Some(_depth) = vlie_common::depth::enter() else {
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

        let held: Vec<_> = std::iter::from_fn(vlie_common::depth::enter).collect();
        assert!(!p.peek_annotated_method_ref(within_budget));
        assert!(!p.try_declaration(within_budget));
        drop(held);

        assert!(p.peek_annotated_method_ref(within_budget));
        assert!(p.try_declaration(within_budget));
        assert_eq!(p.current_text(), "a");
        let errors = p.finish().into_iter();
        assert_eq!(
            errors.filter(|e| matches!(e, Event::Error { .. })).count(),
            0
        );
    }
}
