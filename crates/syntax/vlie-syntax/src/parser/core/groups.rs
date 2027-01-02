// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a bracketed group ends, for lookahead.
//!
//! A rule that has to see what follows a `(...)` or a `[...]` asks for the
//! group's end. Groups nest, so a rule that asks at each level would read the
//! innermost tokens once per level. One scan measures every group it passes
//! and keeps the answers, so each token is read once.

use rustc_hash::FxHashMap;
use vlie_syntax_kind::SyntaxKind;

use super::Parser;

/// Where each measured group ends, by `(opener, stream_end)` so a measurement
/// taken under a temporary recovery token limit never leaks past it.
pub(super) type GroupEnds = FxHashMap<(usize, usize), GroupEnd>;

/// Where a group ends.
#[derive(Clone, Copy)]
pub(super) enum GroupEnd {
    /// The position after its closer.
    Closed(usize),
    /// The position of the `}` or the end of the file that leaves it open.
    Unclosed(usize),
}

impl Parser<'_> {
    /// The lookahead offset after the group that the `(` or the `[` at
    /// `offset` opens, or `None` when nothing closes it or no group opens
    /// there.
    ///
    /// Either closer ends either group, so a mistyped one doesn't open the
    /// rest of the file. A `}` ends the groups opened since its `{`.
    pub fn group_end(&self, offset: usize) -> Option<usize> {
        if !matches!(
            self.nth(offset),
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET
        ) {
            return None;
        }
        let start = self.pos + offset;
        let limit = self.source.end();
        let mut ends = self.group_ends.borrow_mut();
        if !ends.contains_key(&(start, limit)) {
            self.measure_groups(start, limit, &mut ends);
        }
        match ends.get(&(start, limit))? {
            GroupEnd::Closed(end) => end.checked_sub(self.pos),
            GroupEnd::Unclosed(_) => None,
        }
    }

    /// Like [`group_end`](Self::group_end), and the offset of the end of the
    /// file for a group that nothing closes.
    pub fn skip_group(&self, offset: usize) -> usize {
        self.group_end(offset)
            .unwrap_or_else(|| self.source.len().saturating_sub(self.pos))
    }

    /// Record the end of the group that opens at `start` and of each group in
    /// it.
    fn measure_groups(&self, start: usize, limit: usize, ends: &mut GroupEnds) {
        // The position of each open bracket, and whether it's a `{`.
        let mut open: Vec<(usize, bool)> = Vec::new();
        let mut at = start;
        loop {
            match self.source.kind_at(at) {
                SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                    // A group measured before is passed over in one step.
                    if let Some(&(GroupEnd::Closed(end) | GroupEnd::Unclosed(end))) =
                        ends.get(&(at, limit))
                    {
                        at = end;
                        continue;
                    }
                    open.push((at, false));
                }
                SyntaxKind::L_BRACE => open.push((at, true)),
                SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => {
                    while let Some((opener, is_brace)) = open.pop() {
                        if !is_brace {
                            ends.insert((opener, limit), GroupEnd::Closed(at + 1));
                            break;
                        }
                    }
                }
                SyntaxKind::R_BRACE => {
                    while let Some((opener, is_brace)) = open.pop() {
                        if is_brace {
                            break;
                        }
                        ends.insert((opener, limit), GroupEnd::Unclosed(at));
                    }
                }
                SyntaxKind::EOF => break,
                _ => {}
            }
            if open.is_empty() {
                return;
            }
            at += 1;
        }
        for (opener, is_brace) in open {
            if !is_brace {
                ends.insert((opener, limit), GroupEnd::Unclosed(at));
            }
        }
    }
}
