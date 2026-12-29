// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the Kotlin grammar keeps about the brackets and bodies around the
//! current token: whether a newline ends a statement there, whether a `{` is a
//! trailing lambda, and which body a declaration stands in.

use super::Parser;

/// Whether the functions declared in a Kotlin class body have bodies.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MemberBodies {
    /// Each has one, unless it's `abstract` or `external`.
    #[default]
    Required,
    /// An interface's functions may leave it out.
    Optional,
    /// Nothing in an `expect` or `external` declaration has one.
    Never,
}

/// How a Kotlin rule reads newlines and a `{` after an expression, saved
/// while a block inside it is parsed.
#[derive(Copy, Clone, Debug)]
pub(crate) struct NewlineState {
    depth: u32,
    no_trailing_lambda: bool,
}

impl<'t> Parser<'t> {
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
        let saved = self.enter_disabled_newlines();
        let result = f(self);
        self.leave_disabled_newlines(saved);
        result
    }

    /// Disable newlines and clear `no_trailing_lambda`, returning its previous
    /// value for [`Self::leave_disabled_newlines`].
    pub(crate) fn enter_disabled_newlines(&mut self) -> bool {
        self.disable_newlines();
        std::mem::take(&mut self.no_trailing_lambda)
    }

    /// Restore the state saved by [`Self::enter_disabled_newlines`].
    pub(crate) fn leave_disabled_newlines(&mut self, saved_no_trailing_lambda: bool) {
        self.no_trailing_lambda = saved_no_trailing_lambda;
        self.enable_newlines();
    }

    /// Execute `f` with newlines restored to significant (depth reset to 0)
    /// and trailing lambdas allowed.
    ///
    /// Use inside block bodies that are syntactically nested inside a
    /// newline-disabling context (e.g. a lambda default value inside a
    /// parameter list), so that statement-separating newlines inside the
    /// block remain significant.
    pub fn with_newlines_reset<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.enter_newlines_reset();
        let result = f(self);
        self.leave_newlines_reset(saved);
        result
    }

    /// Make newlines significant and allow trailing lambdas, as between a
    /// pair of braces, and return the state around them for
    /// [`Self::leave_newlines_reset`].
    pub(crate) fn enter_newlines_reset(&mut self) -> NewlineState {
        NewlineState {
            depth: std::mem::take(&mut self.newline_depth),
            no_trailing_lambda: std::mem::take(&mut self.no_trailing_lambda),
        }
    }

    /// Restore the state saved by [`Self::enter_newlines_reset`].
    pub(crate) fn leave_newlines_reset(&mut self, saved: NewlineState) {
        self.newline_depth = saved.depth;
        self.no_trailing_lambda = saved.no_trailing_lambda;
    }

    /// Returns true if we are currently inside a class/object/interface body.
    pub(crate) fn in_class_body(&self) -> bool {
        self.class_body_depth > 0
    }

    /// Mark the parser inside a local statement body and return the previous
    /// flag for [`Self::leave_local_body`].
    pub(crate) fn enter_local_body(&mut self) -> bool {
        std::mem::replace(&mut self.in_local_body, true)
    }

    /// Restore `in_local_body` saved by [`Self::enter_local_body`].
    pub(crate) fn leave_local_body(&mut self, saved: bool) {
        self.in_local_body = saved;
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
}
