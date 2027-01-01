// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;
use vlie_analysis::driver::costs::priorities;

const fn ns(nanos: u64) -> Option<Duration> {
    Some(Duration::from_nanos(nanos))
}

/// With nothing recalled the priority is the static size, which is the
/// ordering a first run has always had.
#[test]
fn without_recalled_costs_the_size_is_the_priority() {
    assert_eq!(priorities(&[3, 9, 1], &[None, None, None]), [3, 9, 1]);
}

/// A recalled cost wins over size, and an unseen body is priced at the
/// rate the recalled ones imply: 1000 ns over 10 expressions is 100 ns per
/// expression, so 4 and 7 unseen expressions are worth 400 and 700 ns.
#[test]
fn an_unseen_item_is_priced_at_the_recalled_rate() {
    assert_eq!(
        priorities(&[10, 4, 7], &[ns(1000), None, None]),
        [1000, 400, 700]
    );
}

/// A measured cost orders bodies against their static size: a small body
/// that was slow outranks a large one that was fast.
#[test]
fn a_slow_small_item_outranks_a_fast_large_one() {
    let costs = priorities(&[2, 50], &[ns(9_000), ns(100)]);
    assert!(costs[0] > costs[1]);
}
