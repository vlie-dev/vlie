// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::outcome::{Outcome, Tally};
use vlie_test_support as _;

#[test]
fn a_tally_reports_the_passed_share_and_every_other_outcome() {
    let mut tally = Tally::default();
    for outcome in [
        Outcome::Passed,
        Outcome::Passed,
        Outcome::Timeout,
        Outcome::NotOffered,
    ] {
        tally.add(outcome);
    }
    assert_eq!(tally.to_string(), "passed 2/4, timeout 1, not offered 1");
}

#[test]
fn an_outcome_serializes_in_kebab_case() {
    assert_eq!(
        serde_json::to_string(&Outcome::NotOffered).unwrap(),
        "\"not-offered\""
    );
}
