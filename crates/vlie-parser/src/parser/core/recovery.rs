// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Moving past a fault: how far a rule skips, and where it stops descending.

use vlie_common::SyntaxKind;

use super::Parser;
use crate::parser::marker::{CompletedMarker, Marker};
use vlie_common::DiagnosticKind;

/// Maximum tokens one recovery step skips.
pub(crate) const MAX_RECOVERY_TOKENS: u32 = 50;

/// How a recovery skip ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SkipEnd {
    /// The skip reached the token it looks for, or the end of the file.
    RecoveryPoint,
    /// The skip passed `MAX_RECOVERY_TOKENS` tokens short of it. The tokens
    /// left belong to the same fault.
    Budget,
}

impl<'t> Parser<'t> {
    /// Stop descending past the thread's recursion budget (REQ-9889): report
    /// `kind` once at the current token, and wrap the rest of the nested
    /// construct in one `ERROR` node, up to the next `;`, Kotlin top-level
    /// newline boundary, or the closer that ends the construct's enclosing
    /// group. Always consumes at least one token unless at the end or at that
    /// closer, so the caller can't loop on it.
    pub(crate) fn depth_exceeded(&mut self, kind: DiagnosticKind) -> CompletedMarker {
        self.depth_exceeded_impl(kind, false)
    }

    /// Like [`Self::depth_exceeded`], also balancing nested `<...>` angle
    /// brackets and stopping before an enclosing `>`, `>>`, or `>>>` so outer
    /// type-argument lists keep their closing angles intact.
    pub(crate) fn depth_exceeded_in_angles(&mut self, kind: DiagnosticKind) -> CompletedMarker {
        self.depth_exceeded_impl(kind, true)
    }

    fn depth_exceeded_impl(&mut self, kind: DiagnosticKind, track_angles: bool) -> CompletedMarker {
        let m = self.start();
        self.error_diagnostic(kind);
        let mut open: u32 = 0;
        let mut angle_open: u32 = 0;
        let mut consumed = false;
        while !self.at_end() {
            if consumed
                && open == 0
                && kind == DiagnosticKind::KInternalLimit
                && self.newline_depth == 0
                && self.at_newline_boundary()
            {
                break;
            }
            match self.current() {
                SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET | SyntaxKind::L_BRACE => open += 1,
                SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET | SyntaxKind::R_BRACE => {
                    if open == 0 {
                        break;
                    }
                    open -= 1;
                }
                SyntaxKind::SEMICOLON if open == 0 => break,
                SyntaxKind::LT if track_angles && open == 0 => angle_open += 1,
                SyntaxKind::GT if track_angles && open == 0 => {
                    if angle_open == 0 {
                        break;
                    }
                    angle_open -= 1;
                }
                SyntaxKind::GT_GT if track_angles && open == 0 => {
                    if angle_open == 0 {
                        break;
                    }
                    angle_open -= 1;
                    self.bump_split(SyntaxKind::GT, SyntaxKind::GT);
                    consumed = true;
                    continue;
                }
                SyntaxKind::GT_GT_GT if track_angles && open == 0 => {
                    if angle_open == 0 {
                        break;
                    }
                    angle_open -= 1;
                    self.bump_split(SyntaxKind::GT, SyntaxKind::GT_GT);
                    consumed = true;
                    continue;
                }
                _ => {}
            }
            self.bump_any();
            consumed = true;
        }
        m.complete(self, SyntaxKind::ERROR)
    }

    /// Take a level of the native recursion budget for a rule that calls
    /// itself through native frames (REQ-9889). Past the budget, reports `kind`
    /// and skips the nested construct as [`depth_exceeded`](Self::depth_exceeded)
    /// does, and returns that construct's `ERROR` node.
    pub(crate) fn enter_native(
        &mut self,
        kind: DiagnosticKind,
    ) -> Result<vlie_common::depth::NativeDepthGuard, CompletedMarker> {
        vlie_common::depth::enter_native().ok_or_else(|| self.depth_exceeded(kind))
    }

    /// Report `fallback`, or the context's kind, at the current token unless
    /// `at_recovery_point` holds there, and skip up to that point.
    pub(crate) fn recover_to(
        &mut self,
        fallback: DiagnosticKind,
        at_recovery_point: impl Fn(&Parser<'t>) -> bool,
    ) {
        if self.at_end() || at_recovery_point(self) {
            return;
        }
        self.error_context_diagnostic(fallback);
        self.skip_fault(at_recovery_point);
    }

    /// Skip a fault whose end is known to be near: a list's next element or its
    /// end, or the end of a clause. Each [`MAX_RECOVERY_TOKENS`] tokens go into
    /// an `ERROR` node of their own, and the construct around the fault keeps
    /// what comes after it.
    pub(crate) fn skip_fault(&mut self, mut at_recovery_point: impl FnMut(&Parser<'t>) -> bool) {
        while self.skip_to_recovery_point(&mut at_recovery_point) == SkipEnd::Budget {}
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
}
