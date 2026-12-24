// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared editing-session schedule and memory budget (REQ-3964, REQ-4014).

use std::time::Duration;

use crate::facts::schema::Pos;

/// The required edit count in a full soak.
pub(super) const EDITS: usize = 5000;
/// The interval between typing slots.
pub(super) const PACE: Duration = Duration::from_millis(150);
/// The number of edits per completion request.
pub(super) const COMPLETION_EVERY: usize = 10;
/// The number of edits per measurement window.
pub(super) const WINDOW: usize = 500;
/// The maximum permitted increase between the first and last RSS samples.
pub(super) const MAX_GROWTH_PERCENT: u64 = super::budgets::Budget::MemoryGrowth.limit();

/// Whether the last window's resident memory meets the growth budget.
pub(super) fn within_memory_budget(first: u64, last: u64) -> bool {
    first > 0
        && last > 0
        && u128::from(last) * 100 <= u128::from(first) * u128::from(100 + MAX_GROWTH_PERCENT)
}

/// Edit `n` of the session: a space inserted at the start of `line` when
/// `n` is even and removed when it is odd, so after an even number of edits
/// the text is the original.
pub(super) fn space_edit(n: usize, line: u32) -> (Pos, Pos, &'static str) {
    if n.is_multiple_of(2) {
        (Pos(line, 0), Pos(line, 0), " ")
    } else {
        (Pos(line, 0), Pos(line, 1), "")
    }
}
