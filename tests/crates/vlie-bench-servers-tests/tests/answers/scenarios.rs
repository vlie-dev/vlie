// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which groups the scenario run holds and which rows it still owes.

use vlie_bench_servers::servers::scenarios::{groups, unrecorded};

#[test]
fn the_run_holds_every_group_but_the_milestones_and_the_sampler() {
    assert_eq!(
        groups(),
        [
            'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'O', 'P', 'Q'
        ]
    );
}

#[test]
fn a_silent_scenario_still_gets_a_row() {
    let ids = |group, recorded: &[&str]| -> Vec<&str> {
        unrecorded(group, |id| recorded.contains(&id))
            .iter()
            .map(|s| s.id)
            .collect()
    };
    assert_eq!(ids('F', &[]), ["F1", "F2", "F3", "F4", "F5"]);
    assert_eq!(ids('F', &["F2", "F4"]), ["F1", "F3", "F5"]);
    assert!(ids('F', &["F1", "F2", "F3", "F4", "F5"]).is_empty());
    // M3 and Q5 record in sessions of their own.
    assert!(!ids('M', &[]).contains(&"M3"));
    assert!(ids('M', &[]).contains(&"M1"));
    assert!(!ids('Q', &[]).contains(&"Q5"));
    assert!(ids('Z', &[]).is_empty());
}
