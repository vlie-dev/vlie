// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Copies made by assignments and the representative of each place.

use vlie_hir_queries::PropertyReceiver;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

use super::{assign, place, relation, run, text};
use crate::support::{binding, flow, local, member};

#[test]
fn a_place_without_copies_represents_itself() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    for name in ["a", "a.x", "a.x.y"] {
        assert_eq!(text(&flow.representative(&place(name))), name);
    }
    run(&mut flow, "c=b");
    for name in ["a", "a.x", "b", "b.x"] {
        assert_eq!(text(&flow.representative(&place(name))), name);
        assert!(!flow.is_alias(&place(name)), "{name}");
    }
}

#[test]
fn copies_follow_the_oldest_place_of_their_value() {
    for (history, expected) in [
        ("b=a", "b=a"),
        ("b=a c=b", "b=a c=a"),
        ("b=a c=b d=c", "b=a c=a d=a"),
        ("b=a.x c=b", "b=a.x c=a.x"),
        ("b=a c=b.x", "b=a c=a.x"),
        ("b=a.x c=b.y d=c.z", "b=a.x c=a.x.y d=a.x.y.z"),
        ("c=b b=a", "b=a"),
        ("d=b d=a", "d=a"),
    ] {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        run(&mut flow, history);
        assert_eq!(relation(&flow), expected, "{history}");
    }
}

#[test]
fn a_path_through_a_copy_is_read_through_its_representative() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a c=b.x d=c.y");
    for (name, representative) in [
        ("b", "a"),
        ("b.x", "a.x"),
        ("b.x.y.z", "a.x.y.z"),
        ("c", "a.x"),
        ("c.x", "a.x.x"),
        ("d.z", "a.x.y.z"),
        ("a.x", "a.x"),
    ] {
        assert_eq!(
            text(&flow.representative(&place(name))),
            representative,
            "{name}"
        );
        assert_eq!(
            flow.is_alias(&place(name)),
            name != representative,
            "{name}"
        );
    }
}

#[test]
fn assigning_a_place_its_own_value_records_nothing() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(0), &local(0));
    assert_eq!(relation(&flow), "");
    run(&mut flow, "b=a");
    // `a` represents the value of `b`, so the two are equal already.
    flow.alias(&local(0), &local(1));
    assert_eq!(relation(&flow), "b=a");
}

#[test]
fn a_value_read_through_the_variable_itself_names_no_source() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.alias(&local(0), &place("a.next"));
    assert_eq!(relation(&flow), "");
    // `b.next` is `a.next` as well.
    run(&mut flow, "b=a");
    flow.alias(&local(0), &place("b.next"));
    assert_eq!(relation(&flow), "b=a");
}

#[test]
fn a_known_copy_keeps_its_place_in_creation_order() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a c=a");
    flow.alias(&local(1), &local(0));
    assert_eq!(relation(&flow), "b=a c=a");
}

#[test]
fn a_variable_known_to_equal_an_older_place_brings_its_copies_along() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "c=b d=b.x e=a.y");
    flow.alias(&local(1), &place("a.z"));
    assert_eq!(relation(&flow), "c=a.z d=a.z.x e=a.y b=a.z");
}

#[test]
fn facts_about_a_variable_move_to_the_place_it_becomes_a_copy_of() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&place("b"), Narrowing::NotNull);
    flow.narrow_target(&place("b.x"), Narrowing::Null);
    flow.alias(&local(1), &local(0));
    let mut facts: Vec<_> = flow
        .facts()
        .map(|(target, fact)| (text(&target), fact))
        .collect();
    facts.sort_by(|(a, _), (b, _)| a.cmp(b));
    assert_eq!(
        facts,
        [
            ("a".to_owned(), Narrowing::NotNull),
            ("a.x".to_owned(), Narrowing::Null)
        ]
    );
}

#[test]
fn a_local_of_an_enclosing_body_is_a_copy_as_a_local_is() {
    let (mut db, file) = TestDb::single_kotlin("fun outer() {}");
    db.seal_workspace();
    let owner = vlie_hir_queries::FunctionLoc::of_member(
        db.db(),
        file.file_id(db.db()),
        vlie_hir_queries::ItemLoc::top_level(0),
        0,
    );
    let captured = |index| NarrowTarget::Captured {
        owner,
        binding: binding(index),
    };
    let mut flow = flow(db.db());
    flow.alias(&captured(1), &captured(0));
    assert_eq!(
        flow.representative(&member(&captured(1), "x")),
        member(&captured(0), "x")
    );
    // The local with the same number in the body itself is another place.
    assert_eq!(flow.representative(&local(1)), local(1));
}

#[test]
fn a_copy_of_a_receiver_shares_its_properties() {
    let db = TestDb::default();
    let db = db.db();
    let owner = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("", &["Receiver"]),
    );
    let receiver = PropertyReceiver::Dispatch(owner);
    let this = NarrowTarget::Receiver(receiver);
    let property = NarrowTarget::Property {
        receiver,
        name: "value".into(),
    };
    let copy = local(0);
    let mut flow = flow(db);
    assign(&mut flow, &copy, &this);
    flow.narrow_target(&member(&copy, "value"), Narrowing::NotNull);
    assert_eq!(flow.representative(&member(&copy, "value")), property);
    assert_eq!(
        flow.representative(&member(&member(&copy, "value"), "inner")),
        member(&property, "inner")
    );
    assert!(flow.has_narrowing(&property));
    flow.clear_target(&property);
    assert!(!flow.has_narrowing(&member(&copy, "value")));
    assert_eq!(flow.representative(&copy), this);
}

#[test]
fn a_copy_of_a_property_is_apart_from_other_receivers_of_its_name() {
    let db = TestDb::default();
    let db = db.db();
    let property = |class| NarrowTarget::Property {
        receiver: PropertyReceiver::Dispatch(TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("", &[class]),
        )),
        name: "value".into(),
    };
    let mut flow = flow(db);
    assign(&mut flow, &local(0), &property("Inner"));
    flow.clear_target(&property("Outer"));
    assert_eq!(flow.representative(&local(0)), property("Inner"));
    flow.clear_target(&property("Inner"));
    assert_eq!(flow.representative(&local(0)), local(0));
}
