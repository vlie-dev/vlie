// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Skipping bodies in diet mode.

use vlie_syntax_kind::SyntaxKind;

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

    /// Skip a brace-delimited block in diet mode, emitting a `BLOCK_STUB` node.
    ///
    /// The current token must be `{`. The scan ends after its matching `}` or at EOF.
    pub fn diet_skip_block(&mut self) {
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
}
