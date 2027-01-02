// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a write cuts a place out of the class of its value.

use vlie_inference_flow_facts::{InferenceFlow, Narrowing, VariableImplications};
use vlie_salsa::TestDb;

use super::{place, relation, run, text};
use crate::support::{binding, flow, local};

#[test]
fn a_write_leaves_the_surviving_places_of_a_value_equal() {
    for (history, expected) in [
        // A copy leaves the class alone.
        ("b=a c=a !b", "c=a"),
        ("b=a !b", ""),
        // The oldest copy replaces a written representative.
        ("b=a !a", ""),
        ("b=a c=a !a", "c=b"),
        ("b=a c=a d=b !a", "c=b d=b"),
        // A property read before the write is the survivor's property.
        ("b=a c=a.x !a", "c=b.x"),
        ("c=a.x b=a !a", "c=b.x"),
        ("b=a.x c=a.x !a", "c=b"),
        ("b=a.x c=a.x.y !a", "c=b.y"),
        ("c=a.x.y b=a.x !a", "c=b.y"),
        ("b=a c=a.x d=a.x.y !a", "c=b.x d=b.x.y"),
        ("b=a.x c=a.y d=a.x e=a.y !a", "d=b e=c"),
        // A write through a property keeps its receiver.
        ("b=a c=a.x d=a.x !a.x", "b=a d=c"),
        ("b=a c=a.x d=a.x !b.x", "b=a d=c"),
        ("b=a.x.y c=a.x d=a !a.x", "b=c.y d=a"),
        ("b=a.x c=a.y !a.x", "c=a.y"),
        // No place of the relation is written.
        ("b=a !c", "b=a"),
        ("b=a.x !a.y", "b=a.x"),
        ("b=a !a.x", "b=a"),
    ] {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        run(&mut flow, history);
        assert_eq!(relation(&flow), expected, "{history}");
    }
}

#[test]
fn a_replaced_variable_can_be_copied_again() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a !a c=a");
    assert_eq!(relation(&flow), "c=a");
    assert_eq!(text(&flow.representative(&place("b"))), "b");
    run(&mut flow, "a=b");
    assert_eq!(relation(&flow), "a=b");
}

#[test]
fn facts_and_implications_follow_the_oldest_surviving_copy() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    let condition = binding(4);
    run(&mut flow, "b=a c=b");
    flow.narrow_target(&place("c"), Narrowing::NotNull);
    flow.record_implications(
        condition,
        VariableImplications {
            on_true: vec![(place("a"), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    let on_true = |flow: &InferenceFlow<'_>| {
        let implied = flow.implications_for(&local(4)).unwrap();
        let (target, fact) = &implied.on_true[0];
        assert_eq!((implied.on_true.len(), fact), (1, &Narrowing::NotNull));
        text(target)
    };
    assert_eq!(on_true(&flow), "a");
    assert!(flow.has_narrowing(&place("a")));

    flow.defer_continuation();
    run(&mut flow, "!a");
    assert_eq!(relation(&flow), "c=b");
    assert_eq!(on_true(&flow), "b");
    assert!(!flow.has_narrowing(&place("a")));
    assert!(flow.has_narrowing(&place("b")));

    flow.join_continuation();
    assert_eq!(relation(&flow), "c=b");
    assert_eq!(on_true(&flow), "b");
    assert!(!flow.has_narrowing(&place("a")));
    assert!(flow.has_narrowing(&place("b")));

    run(&mut flow, "!c");
    assert!(!flow.has_narrowing(&place("c")));
    assert!(flow.has_narrowing(&place("b")));
}

#[test]
fn a_property_outlives_each_receiver_it_was_read_through() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a c=b.x");
    flow.narrow_target(&place("c"), Narrowing::NotNull);
    for (step, representative, lost) in [("", "a.x", "b"), ("!a", "b.x", "a.x"), ("!b", "c", "b.x")]
    {
        run(&mut flow, step);
        assert_eq!(text(&flow.representative(&place("c"))), representative);
        assert!(flow.has_narrowing(&place(representative)), "{step}");
        assert!(!flow.has_narrowing(&place(lost)), "{step}");
    }
}

#[test]
fn a_closure_write_detaches_a_copy_that_stays_known_as_one() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a c=a ~b");
    assert_eq!(relation(&flow), "c=a");
    for (name, alias, detached) in [
        ("a", false, false),
        ("b", false, true),
        ("b.x", false, true),
        ("c", true, true),
        ("c.x", true, true),
        ("d", false, false),
    ] {
        assert_eq!(flow.is_alias(&place(name)), alias, "{name}");
        assert_eq!(
            flow.is_alias_or_closure_detached(&place(name)),
            detached,
            "{name}"
        );
    }
}

#[test]
fn a_closure_write_to_a_variable_that_is_no_copy_marks_nothing() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a ~a ~c");
    assert_eq!(relation(&flow), "b=a");
    assert!(!flow.is_alias_or_closure_detached(&place("a")));
    assert!(!flow.is_alias_or_closure_detached(&place("c")));
}

#[test]
fn a_direct_write_ends_the_mark_of_a_closure_write() {
    for (history, detached) in [
        ("b=a ~b", true),
        ("b=a ~b !b", false),
        ("b=a ~b !a", true),
        ("b=a ~b !c", true),
    ] {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        run(&mut flow, history);
        assert_eq!(
            flow.is_alias_or_closure_detached(&place("b")),
            detached,
            "{history}"
        );
    }
}

#[test]
fn a_copy_made_after_a_closure_write_is_one_until_it_is_written() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a ~b");
    // The source is known to hold the same value again without a write.
    flow.alias(&local(1), &local(0));
    assert!(flow.is_alias(&place("b")));
    run(&mut flow, "!b");
    assert!(!flow.is_alias_or_closure_detached(&place("b")));
}
