// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the value of a variable implies about other places.

use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_salsa::TestDb;

use super::{Classes, branch, true_implies};
use crate::support::{binding, flow, local, member};

#[test]
fn a_value_keeps_what_each_of_its_outcomes_implies() {
    let db = TestDb::default();
    let (x, y) = (local(1), local(2));
    let implied = VariableImplications {
        on_true: vec![(x.clone(), Narrowing::NotNull)],
        on_false: vec![(x.clone(), Narrowing::Null)],
        on_not_null: vec![(y.clone(), Narrowing::NotNull)],
        on_null: vec![(y, Narrowing::Null)],
    };
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), implied.clone());
    assert_eq!(flow.implications_for(&local(0)), Some(&implied));
    assert_eq!(flow.implications_for(&x), None);
}

#[test]
fn later_implications_add_to_the_earlier_ones_without_repeats() {
    let db = TestDb::default();
    let (x, y) = (local(1), local(2));
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), true_implies(&x));
    flow.record_implications(
        binding(0),
        VariableImplications {
            on_true: vec![
                (y.clone(), Narrowing::NotNull),
                (x.clone(), Narrowing::NotNull),
            ],
            on_false: vec![(y.clone(), Narrowing::Null)],
            ..VariableImplications::default()
        },
    );
    assert_eq!(
        flow.implications_for(&local(0)),
        Some(&VariableImplications {
            on_true: vec![(x, Narrowing::NotNull), (y.clone(), Narrowing::NotNull)],
            on_false: vec![(y, Narrowing::Null)],
            ..VariableImplications::default()
        })
    );
}

#[test]
fn a_value_that_implies_nothing_has_no_implications() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), VariableImplications::default());
    assert_eq!(flow.implications_for(&local(0)), None);
}

#[test]
fn implications_are_empty_only_without_a_fact_for_any_outcome() {
    assert!(VariableImplications::default().is_empty());
    let fact = || vec![(local(0), Narrowing::NotNull)];
    for (outcome, implied) in [
        (
            "true",
            VariableImplications {
                on_true: fact(),
                ..VariableImplications::default()
            },
        ),
        (
            "false",
            VariableImplications {
                on_false: fact(),
                ..VariableImplications::default()
            },
        ),
        (
            "not null",
            VariableImplications {
                on_not_null: fact(),
                ..VariableImplications::default()
            },
        ),
        (
            "null",
            VariableImplications {
                on_null: fact(),
                ..VariableImplications::default()
            },
        ),
    ] {
        assert!(!implied.is_empty(), "{outcome}");
    }
}

/// The value may no longer say anything true once the place it speaks of, or
/// the receiver that place is read through, has another value.
#[test]
fn a_write_ends_the_implications_about_the_place() {
    let db = TestDb::default();
    let holder = local(0);
    let a = member(&holder, "a");
    let mut flow = flow(db.db());
    flow.record_implications(binding(1), true_implies(&member(&a, "b")));
    flow.record_implications(binding(2), true_implies(&member(&holder, "c")));

    flow.clear_target(&a);
    assert_eq!(flow.implications_for(&local(1)), None);
    assert_eq!(
        flow.implications_for(&local(2)),
        Some(&true_implies(&member(&holder, "c")))
    );
    flow.clear_target(&holder);
    assert_eq!(flow.implications_for(&local(2)), None);
}

#[test]
fn a_write_keeps_the_implications_about_other_places() {
    let db = TestDb::default();
    let (x, y) = (local(1), local(2));
    let mut flow = flow(db.db());
    flow.record_implications(
        binding(0),
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull), (y, Narrowing::NotNull)],
            on_false: vec![(x.clone(), Narrowing::Null)],
            ..VariableImplications::default()
        },
    );
    flow.clear_target(&local(2));
    assert_eq!(
        flow.implications_for(&local(0)),
        Some(&VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            on_false: vec![(x, Narrowing::Null)],
            ..VariableImplications::default()
        })
    );
}

#[test]
fn a_new_value_has_none_of_the_implications_of_the_old_one() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), true_implies(&local(1)));
    flow.clear_target(&local(0));
    assert_eq!(flow.implications_for(&local(0)), None);
}

#[test]
fn an_implication_about_a_copy_is_one_about_the_source() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    flow.record_implications(binding(2), true_implies(&copy));
    flow.record_implications(binding(1), true_implies(&local(3)));
    assert_eq!(
        flow.implications_for(&local(2)),
        Some(&true_implies(&source))
    );
    assert_eq!(
        flow.implications_for(&source),
        Some(&true_implies(&local(3)))
    );

    flow.clear_target(&source);
    assert_eq!(flow.implications_for(&local(2)), Some(&true_implies(&copy)));
}

#[test]
fn a_join_keeps_the_implications_that_hold_in_both_branches() {
    let db = TestDb::default();
    let (x, y) = (local(1), local(2));
    let (unwritten, partly_written, in_one) = (local(3), local(4), local(5));
    let mut flow = flow(db.db());
    flow.record_implications(binding(3), true_implies(&x));
    flow.record_implications(
        binding(4),
        VariableImplications {
            on_not_null: vec![
                (x.clone(), Narrowing::NotNull),
                (y.clone(), Narrowing::NotNull),
            ],
            on_null: vec![(y.clone(), Narrowing::Null)],
            ..VariableImplications::default()
        },
    );
    branch(
        &mut flow,
        |then| {
            then.clear_target(&y);
            then.record_implications(binding(5), true_implies(&x));
        },
        |_| {},
    );
    assert_eq!(flow.implications_for(&unwritten), Some(&true_implies(&x)));
    assert_eq!(
        flow.implications_for(&partly_written),
        Some(&VariableImplications {
            on_not_null: vec![(x, Narrowing::NotNull)],
            ..VariableImplications::default()
        })
    );
    assert_eq!(flow.implications_for(&in_one), None);
}

#[test]
fn implications_that_share_no_outcome_do_not_survive_a_join() {
    let db = TestDb::default();
    let x = local(1);
    let mut flow = flow(db.db());
    branch(
        &mut flow,
        |then| then.record_implications(binding(0), true_implies(&x)),
        |other| {
            other.record_implications(
                binding(0),
                VariableImplications {
                    on_false: vec![(x.clone(), Narrowing::NotNull)],
                    ..VariableImplications::default()
                },
            );
        },
    );
    assert_eq!(flow.implications_for(&local(0)), None);
}

/// The types an outcome implies in the two branches are joined as the types
/// of two paths are.
#[test]
fn a_join_finds_the_common_supertype_of_the_implied_types() {
    let classes = Classes::kotlin();
    let x = local(1);
    let implies = |class| VariableImplications {
        on_true: vec![(x.clone(), Narrowing::IsType(classes.of(class)))],
        ..VariableImplications::default()
    };
    let mut flow = classes.flow();
    branch(
        &mut flow,
        |then| then.record_implications(binding(0), implies("Left")),
        |other| other.record_implications(binding(0), implies("Right")),
    );
    assert_eq!(flow.implications_for(&local(0)), Some(&implies("Base")));
}

/// One branch writes the source, so after the branches the value is known by
/// the name of the copy alone.
#[test]
fn a_join_names_an_implied_place_as_both_branches_can() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    flow.record_implications(binding(2), true_implies(&source));
    branch(&mut flow, |then| then.clear_target(&source), |_| {});
    assert_eq!(flow.implications_for(&local(2)), Some(&true_implies(&copy)));
}
