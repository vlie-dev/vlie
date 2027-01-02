// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Skipping bodies in diet mode.

use super::Parser;
use crate::parser::ParseMode;

impl<'t> Parser<'t> {
    /// Returns `true` when the parser is in diet mode (body-skipping mode).
    ///
    /// A body kept in full inside a diet parse (a Kotlin `inline` function's) reports
    /// `false`, so every declaration inside it parses as it does in a full parse.
    #[inline]
    pub fn is_diet(&self) -> bool {
        self.mode == ParseMode::Diet && self.full_body_depth == 0
    }

    /// Run `f` with bodies kept in full even in diet mode.
    pub fn with_full_bodies<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.enter_full_bodies();
        let result = f(self);
        self.leave_full_bodies();
        result
    }

    /// Increment `full_body_depth` for explicit-stack drivers; pair with `leave_full_bodies`.
    pub fn enter_full_bodies(&mut self) {
        self.full_body_depth += 1;
    }

    /// Decrement `full_body_depth` entered by `enter_full_bodies`.
    pub fn leave_full_bodies(&mut self) {
        self.full_body_depth -= 1;
    }

    /// The position where the construct that `parse` reads in full ends. The
    /// parser stays where it is.
    ///
    /// Only the full grammar tells where a construct with a syntax error ends,
    /// so a diet parse reads one this way before it skips it. The fault stays
    /// known: what comes after the construct resynchronizes from it, as it does
    /// in a full parse.
    pub fn end_of_full_parse<T>(&mut self, parse: impl FnOnce(&mut Self) -> T) -> usize {
        let checkpoint = self.checkpoint();
        self.with_full_bodies(parse);
        let end = self.pos;
        let error_end = self.frontier.as_ref().and_then(|f| f.error_end);
        self.rollback(checkpoint);
        if let Some(frontier) = &mut self.frontier {
            frontier.error_end = error_end;
        }
        end
    }

    /// Consume the tokens up to the absolute position `end`.
    pub fn bump_to(&mut self, end: usize) {
        while self.pos < end {
            self.bump();
        }
    }
}
