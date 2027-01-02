// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Variables that hold the value of another place, which share what is known
//! about it until one of them is written.

use vlie_inference_flow_facts::{NarrowTarget, Narrowing, VariableImplications};
use vlie_salsa::TestDb;
use vlie_type_model::{PrimitiveType, Type};

use super::{all_facts, branch, receiver, true_implies};
use crate::support::{binding, flow, known, local, member};

#[test]
fn a_copy_and_its_source_share_their_facts() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    assert!(flow.is_alias(&copy));
    assert!(!flow.is_alias(&source));
    assert_eq!(flow.representative(&copy), source);

    flow.narrow_target(&copy, Narrowing::NotNull);
    flow.narrow_target(&member(&source, "p"), Narrowing::Null);
    assert_eq!(known(&flow, &source), [Narrowing::NotNull]);
    assert_eq!(known(&flow, &copy), [Narrowing::NotNull]);
    assert_eq!(known(&flow, &member(&copy, "p")), [Narrowing::Null]);
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (source.clone(), Narrowing::NotNull),
            (member(&source, "p"), Narrowing::Null),
        ]
    );
}

#[test]
fn a_copy_of_a_copy_holds_the_value_of_the_oldest_place() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(1), &local(0));
    flow.alias(&local(2), &local(1));
    assert_eq!(flow.representative(&local(2)), local(0));
    assert_eq!(
        flow.value_aliases().as_ref(),
        [(local(1), local(0)), (local(2), local(0))]
    );
}

/// `val x = a.p` is a copy of the property, also through a copy of `a`.
#[test]
fn a_variable_can_copy_a_property() {
    let db = TestDb::default();
    let (a, b, x) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.alias(&b, &a);
    flow.alias(&x, &member(&b, "p"));
    assert_eq!(flow.representative(&x), member(&a, "p"));
    flow.narrow_target(&x, Narrowing::NotNull);
    assert_eq!(known(&flow, &member(&b, "p")), [Narrowing::NotNull]);

    flow.clear_target(&member(&b, "p"));
    assert!(!flow.has_narrowing(&member(&a, "p")));
    assert_eq!(known(&flow, &x), [Narrowing::NotNull]);
}

/// What was known about the variable and about what it reads before it was
/// found to hold the value of the source is now known about the source.
#[test]
fn linking_two_values_unites_their_facts() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.narrow_target(&source, Narrowing::NotNull);
    flow.narrow_target(&copy, Narrowing::IsType(int));
    flow.narrow_target(&copy, Narrowing::NotNull);
    flow.narrow_target(&member(&copy, "p"), Narrowing::Null);
    flow.narrow_target(&local(2), Narrowing::NotNull);

    flow.alias(&copy, &source);
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (source.clone(), Narrowing::NotNull),
            (source.clone(), Narrowing::IsType(int)),
            (local(2), Narrowing::NotNull),
            (member(&source, "p"), Narrowing::Null),
        ]
    );
}

#[test]
fn linking_two_values_unites_their_implications() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let (p, q) = (local(2), local(3));
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), true_implies(&p));
    flow.record_implications(
        binding(1),
        VariableImplications {
            on_true: vec![(q.clone(), Narrowing::NotNull)],
            on_null: vec![(p.clone(), Narrowing::Null)],
            ..VariableImplications::default()
        },
    );

    flow.alias(&copy, &source);
    let united = VariableImplications {
        on_true: vec![(p.clone(), Narrowing::NotNull), (q, Narrowing::NotNull)],
        on_null: vec![(p, Narrowing::Null)],
        ..VariableImplications::default()
    };
    assert_eq!(flow.implications_for(&source), Some(&united));
    assert_eq!(flow.implications_for(&copy), Some(&united));
}

#[test]
fn linking_a_place_renames_it_in_the_implications_of_others() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.record_implications(binding(2), true_implies(&member(&copy, "p")));
    flow.alias(&copy, &source);
    assert_eq!(
        flow.implications_for(&local(2)),
        Some(&true_implies(&member(&source, "p")))
    );
}

/// In `a = a.next` the old `a.next` is no longer the property of the new
/// `a`, so the value of `a` can't be named through `a` itself.
#[test]
fn a_value_read_through_the_variable_itself_makes_no_copy() {
    let db = TestDb::default();
    let a = local(0);
    let mut flow = flow(db.db());
    flow.narrow_target(&member(&a, "next"), Narrowing::NotNull);
    flow.alias(&a, &member(&a, "next"));
    flow.alias(&a, &a);
    assert!(!flow.is_alias(&a));
    assert_eq!(
        all_facts(db.db(), &flow),
        [(member(&a, "next"), Narrowing::NotNull)]
    );
}

#[test]
fn linking_a_copy_again_changes_nothing() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(1), &local(0));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.alias(&local(1), &local(0));
    flow.alias(&local(0), &local(1));
    assert_eq!(flow.value_aliases().as_ref(), [(local(1), local(0))]);
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

#[test]
fn a_written_copy_leaves_the_facts_with_the_source() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    flow.narrow_target(&copy, Narrowing::NotNull);
    flow.clear_target(&copy);

    assert!(!flow.is_alias(&copy));
    assert!(!flow.has_narrowing(&copy));
    assert_eq!(known(&flow, &source), [Narrowing::NotNull]);
    flow.narrow_target(&copy, Narrowing::Null);
    assert_eq!(known(&flow, &source), [Narrowing::NotNull]);
}

/// The value the source had goes on in its oldest copy, with everything
/// known about it and read through it.
#[test]
fn a_written_source_leaves_its_facts_with_the_oldest_copy() {
    let db = TestDb::default();
    let (source, first, second) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.alias(&first, &source);
    flow.alias(&second, &source);
    flow.narrow_target(&source, Narrowing::NotNull);
    flow.narrow_target(&member(&source, "p"), Narrowing::Null);
    flow.record_implications(binding(0), true_implies(&local(3)));
    flow.record_implications(binding(4), true_implies(&member(&source, "p")));

    flow.clear_target(&source);
    assert_eq!(flow.representative(&second), first);
    assert!(!flow.is_alias(&first));
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (first.clone(), Narrowing::NotNull),
            (member(&first, "p"), Narrowing::Null),
        ]
    );
    assert_eq!(flow.implications_for(&source), None);
    assert_eq!(
        flow.implications_for(&second),
        Some(&true_implies(&local(3)))
    );
    assert_eq!(
        flow.implications_for(&local(4)),
        Some(&true_implies(&member(&first, "p")))
    );
}

#[test]
fn writes_hand_a_property_value_from_copy_to_copy() {
    let db = TestDb::default();
    let (source, receiver, value) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.alias(&receiver, &source);
    flow.alias(&value, &member(&receiver, "p"));
    flow.narrow_target(&value, Narrowing::NotNull);

    flow.clear_target(&source);
    assert_eq!(flow.representative(&value), member(&receiver, "p"));
    assert!(!flow.has_narrowing(&member(&source, "p")));
    assert_eq!(known(&flow, &member(&receiver, "p")), [Narrowing::NotNull]);

    flow.clear_target(&receiver);
    assert_eq!(flow.representative(&value), value);
    assert!(!flow.has_narrowing(&member(&receiver, "p")));
    assert_eq!(known(&flow, &value), [Narrowing::NotNull]);
}

/// A write to `copy.p` changes the one object both names refer to.
#[test]
fn a_property_write_through_a_copy_ends_the_facts_of_the_source() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    flow.narrow_target(&source, Narrowing::NotNull);
    flow.narrow_target(&member(&source, "p"), Narrowing::NotNull);
    flow.narrow_target(&member(&source, "q"), Narrowing::NotNull);
    flow.clear_target(&member(&copy, "p"));
    assert!(flow.is_alias(&copy));
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (source.clone(), Narrowing::NotNull),
            (member(&source, "q"), Narrowing::NotNull),
        ]
    );
}

#[test]
fn a_copy_of_this_shares_the_properties_of_the_receiver() {
    let db = TestDb::default();
    let receiver = receiver(db.db(), "C");
    let copy = local(0);
    let property = NarrowTarget::Property {
        receiver,
        name: "p".into(),
    };
    let mut flow = flow(db.db());
    flow.alias(&copy, &NarrowTarget::Receiver(receiver));
    flow.narrow_target(&member(&copy, "p"), Narrowing::NotNull);
    assert_eq!(flow.representative(&member(&copy, "p")), property);
    assert_eq!(known(&flow, &property), [Narrowing::NotNull]);
    flow.clear_target(&property);
    assert!(!flow.has_narrowing(&member(&copy, "p")));
}

/// The closure may replace the value of the copy at any time, but the facts
/// about the value it had are still there for the stability check. What is
/// read through it, and what its value implies, may be stale.
#[test]
fn a_copy_a_closure_may_write_keeps_the_facts_about_itself_alone() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    flow.narrow_target(&copy, Narrowing::NotNull);
    flow.narrow_target(&member(&copy, "p"), Narrowing::NotNull);
    flow.record_implications(binding(0), true_implies(&local(2)));

    flow.clear_dependent_targets(&copy);
    assert!(!flow.is_alias(&copy));
    assert!(flow.is_alias_or_closure_detached(&copy));
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (source.clone(), Narrowing::NotNull),
            (copy.clone(), Narrowing::NotNull),
            (member(&source, "p"), Narrowing::NotNull),
        ]
    );
    assert_eq!(
        flow.implications_for(&source),
        Some(&true_implies(&local(2)))
    );
    assert_eq!(flow.implications_for(&copy), None);

    flow.clear_target(&copy);
    assert!(!flow.is_alias_or_closure_detached(&copy));
    assert!(!flow.has_narrowing(&copy));
}

#[test]
fn a_copy_without_facts_is_detached_for_a_closure_without_any() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(1), &local(0));
    flow.clear_dependent_targets(&local(1));
    assert!(flow.is_alias_or_closure_detached(&local(1)));
    assert_eq!(all_facts(db.db(), &flow), []);
}

#[test]
fn a_variable_a_closure_may_write_loses_what_depends_on_its_value() {
    let db = TestDb::default();
    let x = local(0);
    let mut flow = flow(db.db());
    flow.narrow_target(&x, Narrowing::NotNull);
    flow.narrow_target(&member(&x, "p"), Narrowing::NotNull);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.record_implications(binding(0), true_implies(&local(1)));
    flow.record_implications(binding(2), true_implies(&member(&x, "p")));
    flow.record_implications(binding(3), true_implies(&local(1)));

    flow.clear_dependent_targets(&x);
    assert!(!flow.is_alias_or_closure_detached(&x));
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (x.clone(), Narrowing::NotNull),
            (local(1), Narrowing::NotNull),
        ]
    );
    assert_eq!(flow.implications_for(&x), None);
    assert_eq!(flow.implications_for(&local(2)), None);
    assert_eq!(
        flow.implications_for(&local(3)),
        Some(&true_implies(&local(1)))
    );
}

/// Every copy made before the branch whose value no branch replaced is still
/// a copy of the others after it.
#[test]
fn copies_that_no_branch_writes_stay_copies_of_each_other() {
    let db = TestDb::default();
    let (source, first, second) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.alias(&first, &source);
    flow.alias(&second, &source);
    flow.narrow_target(&source, Narrowing::NotNull);
    branch(&mut flow, |then| then.clear_target(&source), |_| {});

    assert!(!flow.has_narrowing(&source));
    assert_eq!(flow.representative(&second), first);
    assert_eq!(known(&flow, &second), [Narrowing::NotNull]);
    assert_eq!(flow.value_aliases().as_ref(), [(second, first)]);
}

#[test]
fn a_copy_made_in_both_branches_is_a_copy_after_them() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    branch(
        &mut flow,
        |then| {
            then.alias(&copy, &source);
            then.narrow_target(&copy, Narrowing::NotNull);
        },
        |other| {
            other.narrow_target(&source, Narrowing::NotNull);
            other.alias(&copy, &source);
        },
    );
    assert_eq!(flow.representative(&copy), source);
    assert_eq!(all_facts(db.db(), &flow), [(source, Narrowing::NotNull)]);
}

#[test]
fn a_copy_made_in_one_branch_is_none_after_them() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    branch(&mut flow, |then| then.alias(&copy, &source), |_| {});
    assert!(!flow.is_alias(&copy));
    flow.narrow_target(&copy, Narrowing::NotNull);
    assert!(!flow.has_narrowing(&source));
}

#[test]
fn copies_of_a_different_source_in_each_branch_are_not_united() {
    let db = TestDb::default();
    let (left, right) = (local(0), local(1));
    let (first, second) = (local(2), local(3));
    let mut flow = flow(db.db());
    branch(
        &mut flow,
        |then| {
            then.alias(&first, &left);
            then.alias(&second, &left);
        },
        |other| {
            other.alias(&first, &right);
            other.alias(&second, &right);
        },
    );
    flow.narrow_target(&first, Narrowing::NotNull);
    for place in [&left, &right, &second] {
        assert!(!flow.has_narrowing(place), "{place:?}");
    }
}

/// The branch that never completes says nothing about the copies after it.
#[test]
fn a_branch_that_ends_the_flow_breaks_no_copy() {
    let db = TestDb::default();
    let (source, copy) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.alias(&copy, &source);
    branch(
        &mut flow,
        |then| {
            then.clear_target(&source);
            then.end_normal_flow();
        },
        |_| {},
    );
    assert_eq!(flow.representative(&copy), source);
}

/// The inner branch that returns is no path to its join, so the copies are
/// compared with those at the outer branch.
#[test]
fn nested_branches_keep_the_copies_made_before_the_outer_one() {
    let db = TestDb::default();
    let (source, first, second) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.alias(&first, &source);
    flow.alias(&second, &source);
    branch(
        &mut flow,
        |then| {
            branch(
                then,
                |inner| inner.end_normal_flow(),
                |inner| inner.clear_target(&source),
            );
            then.narrow_target(&first, Narrowing::NotNull);
        },
        |other| other.narrow_target(&second, Narrowing::NotNull),
    );
    assert_eq!(flow.representative(&second), first);
    assert_eq!(known(&flow, &second), [Narrowing::NotNull]);
    assert!(!flow.has_narrowing(&source));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "only a local becomes a copy")]
fn a_property_is_never_a_copy() {
    let db = TestDb::default();
    flow(db.db()).alias(&member(&local(0), "p"), &local(1));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a closure captures a local")]
fn a_closure_never_captures_a_property() {
    let db = TestDb::default();
    flow(db.db()).clear_dependent_targets(&member(&local(0), "p"));
}
