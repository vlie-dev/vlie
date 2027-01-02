// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The points the walk saves while it takes another path: the other branch,
//! the next entry of a `when`, and the common exit.

use vlie_inference_flow_facts::{InferenceFlow, Narrowing};
use vlie_salsa::TestDb;

use super::{all_facts, branch};
use crate::support::{flow, local};

#[test]
fn a_deferred_point_resumes_with_the_facts_it_had() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.defer_continuation();
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.clear_target(&local(0));
    flow.follow_continuation();
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

#[test]
fn what_follows_a_saved_point_does_not_change_it() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let saved = flow.freeze_point();
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.follow_point(saved);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.follow_point(saved);
    assert_eq!(all_facts(db.db(), &flow), []);
}

#[test]
fn saved_points_come_back_last_first() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let first = flow.freeze_point();
    let second = flow.freeze_point();
    flow.hold_continuation(first);
    flow.hold_continuation(second);
    assert_ne!(first, second);
    assert_eq!(flow.take_continuation(), second);
    assert_eq!(flow.take_continuation(), first);
}

/// The right operand of `a && b` runs only if `a` holds, so the join is with
/// the path that skips it.
#[test]
fn a_skipped_region_is_joined_with_its_entry() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.defer_continuation();
    flow.clear_target(&local(1));
    flow.narrow_target(&local(2), Narrowing::NotNull);
    flow.join_continuation();
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

/// A skipped region that never completes leaves the flow to its entry.
#[test]
fn a_region_that_ends_the_flow_is_skipped_by_the_join() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.defer_continuation();
    flow.clear_target(&local(0));
    flow.end_normal_flow();
    flow.join_continuation();
    assert!(flow.has_normal_flow());
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

/// Walk a `when` whose entries run `entries`, and follow its exit. Its
/// subject reaches the exit without an entry unless an `else` takes it.
fn when<'db>(
    flow: &mut InferenceFlow<'db>,
    entries: &[&dyn Fn(&mut InferenceFlow<'db>)],
    has_else: bool,
) {
    flow.hold_unreached_join();
    for entry in entries {
        flow.defer_continuation();
        entry(flow);
        flow.finish_alternative();
    }
    if has_else {
        flow.end_normal_flow();
    }
    flow.join_continuation();
}

#[test]
fn a_fact_of_every_when_entry_holds_after_an_exhaustive_when() {
    let db = TestDb::default();
    for (has_else, known) in [
        (true, vec![(local(0), Narrowing::NotNull)]),
        (false, vec![]),
    ] {
        let mut flow = flow(db.db());
        when(
            &mut flow,
            &[
                &|entry| {
                    entry.narrow_target(&local(0), Narrowing::NotNull);
                    entry.narrow_target(&local(1), Narrowing::NotNull);
                },
                &|entry| entry.narrow_target(&local(0), Narrowing::NotNull),
            ],
            has_else,
        );
        assert!(flow.has_normal_flow());
        assert_eq!(all_facts(db.db(), &flow), known, "`else`: {has_else}");
    }
}

#[test]
fn a_when_entry_starts_from_the_facts_before_the_when() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    when(
        &mut flow,
        &[
            &|entry| {
                entry.clear_target(&local(0));
                entry.narrow_target(&local(1), Narrowing::NotNull);
            },
            &|entry| {
                assert!(entry.has_narrowing(&local(0)));
                assert!(!entry.has_narrowing(&local(1)));
            },
        ],
        true,
    );
    assert_eq!(all_facts(db.db(), &flow), []);
}

#[test]
fn a_when_entry_that_ends_the_flow_takes_no_part_in_the_exit() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    when(
        &mut flow,
        &[
            &|entry| entry.end_normal_flow(),
            &|entry| entry.narrow_target(&local(0), Narrowing::NotNull),
            &|entry| entry.end_normal_flow(),
        ],
        true,
    );
    assert!(flow.has_normal_flow());
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

#[test]
fn a_when_whose_entries_all_end_the_flow_ends_it() {
    let db = TestDb::default();
    for has_else in [true, false] {
        let mut flow = flow(db.db());
        flow.alias(&local(1), &local(0));
        when(&mut flow, &[&|entry| entry.end_normal_flow()], has_else);
        assert_eq!(flow.has_normal_flow(), !has_else, "`else`: {has_else}");
    }
}

/// An `if` in an entry saves and takes its own points only.
#[test]
fn branches_nest_in_when_entries() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    when(
        &mut flow,
        &[
            &|entry| {
                branch(
                    entry,
                    |then| then.narrow_target(&local(0), Narrowing::NotNull),
                    |other| other.end_normal_flow(),
                );
            },
            &|entry| entry.narrow_target(&local(0), Narrowing::NotNull),
        ],
        true,
    );
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "take_continuation pairs with an earlier hold_continuation")]
fn no_point_comes_back_that_was_not_saved() {
    let db = TestDb::default();
    flow(db.db()).take_continuation();
}
