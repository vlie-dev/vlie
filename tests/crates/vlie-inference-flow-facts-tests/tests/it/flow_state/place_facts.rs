// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Facts about places, and the writes that end them.

use vlie_hir_queries::WhenCase;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_salsa::TestDb;
use vlie_type_model::{PrimitiveType, Type};

use super::{all_facts, receiver};
use crate::support::{binding, flow, known, local, member};

#[test]
fn a_fact_holds_about_its_own_place_alone() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);

    assert!(flow.has_narrowing(&local(0)));
    assert_eq!(known(&flow, &local(0)), [Narrowing::NotNull]);
    for other in [local(1), member(&local(0), "p")] {
        assert!(!flow.has_narrowing(&other), "{other:?}");
        assert_eq!(known(&flow, &other), [], "{other:?}");
    }
}

#[test]
fn facts_keep_the_order_they_were_learned_in_and_do_not_repeat() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let long = Type::new_primitive(db.db(), PrimitiveType::Long);
    let mut flow = flow(db.db());
    for fact in [
        Narrowing::IsNotType(long),
        Narrowing::NotNull,
        Narrowing::IsType(int),
        Narrowing::NotNull,
        Narrowing::IsNotType(long),
    ] {
        flow.narrow_target(&local(0), fact);
    }
    assert_eq!(
        known(&flow, &local(0)),
        [
            Narrowing::IsNotType(long),
            Narrowing::NotNull,
            Narrowing::IsType(int),
        ]
    );
}

#[test]
fn every_fact_is_published_with_its_place() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let mut flow = flow(db.db());
    assert_eq!(all_facts(db.db(), &flow), []);

    flow.narrow_target(&member(&local(1), "p"), Narrowing::Null);
    flow.narrow_target(&local(1), Narrowing::NotNull);
    flow.narrow_target(&local(0), Narrowing::IsType(int));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (local(0), Narrowing::IsType(int)),
            (local(0), Narrowing::NotNull),
            (local(1), Narrowing::NotNull),
            (member(&local(1), "p"), Narrowing::Null),
        ]
    );
}

#[test]
fn a_write_ends_every_fact_about_the_place() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::IsType(int));
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.narrow_target(&local(1), Narrowing::NotNull);

    flow.clear_target(&local(0));
    assert_eq!(all_facts(db.db(), &flow), [(local(1), Narrowing::NotNull)]);

    flow.narrow_target(&local(0), Narrowing::Null);
    assert_eq!(known(&flow, &local(0)), [Narrowing::Null]);
}

#[test]
fn a_write_to_an_unknown_place_changes_nothing() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.clear_target(&local(1));
    flow.clear_target(&member(&local(0), "p"));
    assert_eq!(all_facts(db.db(), &flow), [(local(0), Narrowing::NotNull)]);
}

/// `a.b` reads through `a`, so what is known about it ends with a write to
/// either of them, and a write to it leaves `a` and `a.c` alone.
#[test]
fn a_write_ends_the_facts_about_what_is_read_through_the_place() {
    let db = TestDb::default();
    let a = local(0);
    let a_b = member(&a, "b");
    let a_b_d = member(&a_b, "d");
    let a_c = member(&a, "c");
    let other_b = member(&local(1), "b");
    let all = [&a, &a_b, &a_b_d, &a_c, &other_b];

    for (written, kept) in [
        (&a, vec![&other_b]),
        (&a_b, vec![&a, &a_c, &other_b]),
        (&a_b_d, vec![&a, &a_b, &a_c, &other_b]),
        (&a_c, vec![&a, &a_b, &a_b_d, &other_b]),
    ] {
        let mut flow = flow(db.db());
        for place in all {
            flow.narrow_target(place, Narrowing::NotNull);
        }
        flow.clear_target(written);
        for place in all {
            assert_eq!(
                flow.has_narrowing(place),
                kept.contains(&place),
                "{place:?} after a write to {written:?}"
            );
        }
    }
}

#[test]
fn the_same_property_of_two_receivers_is_two_places() {
    let db = TestDb::default();
    let of = |class| NarrowTarget::Property {
        receiver: receiver(db.db(), class),
        name: "p".into(),
    };
    let mut flow = flow(db.db());
    flow.narrow_target(&of("C"), Narrowing::NotNull);
    flow.narrow_target(&of("D"), Narrowing::NotNull);
    flow.clear_target(&of("C"));
    assert!(!flow.has_narrowing(&of("C")));
    assert!(flow.has_narrowing(&of("D")));
}

/// `this.p` and a bare `p` read one property of the same receiver.
#[test]
fn a_property_read_through_this_is_the_property_of_the_receiver() {
    let db = TestDb::default();
    let receiver = receiver(db.db(), "C");
    let written = member(&NarrowTarget::Receiver(receiver), "p");
    let bare = NarrowTarget::Property {
        receiver,
        name: "p".into(),
    };
    let mut flow = flow(db.db());
    flow.narrow_target(&written, Narrowing::NotNull);
    assert_eq!(known(&flow, &bare), [Narrowing::NotNull]);
    flow.clear_target(&bare);
    assert!(!flow.has_narrowing(&written));
}

#[test]
fn each_kind_of_fact_answers_what_it_proves() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    // The fact, whether it is a passed type test, and whether it casts.
    for (fact, tests_type, casts) in [
        (Narrowing::IsType(int), true, true),
        (Narrowing::NotNull, false, true),
        (Narrowing::Null, false, true),
        (Narrowing::IsNotType(int), false, false),
        (Narrowing::NotEqualTo(WhenCase::Null), false, false),
    ] {
        let mut flow = flow(db.db());
        flow.narrow_target(&local(0), fact.clone());
        assert!(flow.has_narrowing(&local(0)), "{fact:?}");
        assert_eq!(flow.has_type_narrowing(&local(0)), tests_type, "{fact:?}");
        assert_eq!(flow.narrows(binding(0)), casts, "{fact:?}");
        let excluded: Vec<_> = (!casts).then_some(fact.clone()).into_iter().collect();
        assert_eq!(flow.exclusions(&local(0)), excluded, "{fact:?}");
    }
}

#[test]
fn a_place_without_facts_proves_nothing() {
    let db = TestDb::default();
    let flow = flow(db.db());
    assert!(!flow.has_narrowing(&local(0)));
    assert!(!flow.has_type_narrowing(&local(0)));
    assert!(!flow.narrows(binding(0)));
    assert_eq!(flow.exclusions(&local(0)), []);
}

#[test]
fn exclusions_are_the_failed_tests_alone_in_the_order_they_failed() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let unequal = Narrowing::NotEqualTo(WhenCase::Boolean(true));
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), unequal.clone());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.narrow_target(&local(0), Narrowing::IsNotType(int));
    flow.narrow_target(&local(1), Narrowing::NotEqualTo(WhenCase::Null));

    assert_eq!(
        flow.exclusions(&local(0)),
        [unequal, Narrowing::IsNotType(int)]
    );
    assert!(flow.narrows(binding(0)));
}

#[test]
fn only_a_fact_about_a_receiver_itself_narrows_receivers() {
    let db = TestDb::default();
    let this = NarrowTarget::Receiver(receiver(db.db(), "C"));
    let mut flow = flow(db.db());
    flow.narrow_target(&local(0), Narrowing::NotNull);
    flow.narrow_target(&member(&this, "p"), Narrowing::NotNull);
    assert!(!flow.narrows_receivers());
    flow.narrow_target(&this, Narrowing::NotNull);
    assert!(flow.narrows_receivers());
}
