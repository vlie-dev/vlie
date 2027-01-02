// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The paths through a `try`, its catches, and its `finally`.

use vlie_inference_flow_facts::Narrowing;
use vlie_salsa::TestDb;
use vlie_type_model::{PrimitiveType, Type};

use super::{all_facts, true_implies};
use crate::support::{binding, flow, known, local, writes};

#[test]
fn a_catch_knows_the_entry_facts_the_body_did_not_write() {
    let db = TestDb::default();
    let (kept, written, checked) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.narrow_target(&kept, Narrowing::NotNull);
    flow.narrow_target(&written, Narrowing::NotNull);
    flow.begin_try();
    flow.narrow_target(&checked, Narrowing::NotNull);
    flow.clear_target(&written);
    flow.narrow_target(&written, Narrowing::NotNull);
    flow.finish_try_body(&writes([&written]));
    assert!(flow.has_normal_flow());
    assert_eq!(all_facts(db.db(), &flow), [(kept, Narrowing::NotNull)]);
}

#[test]
fn a_try_that_completes_keeps_what_body_and_catches_all_prove() {
    let db = TestDb::default();
    let (everywhere, in_body, in_catch) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.begin_try();
    flow.narrow_target(&everywhere, Narrowing::NotNull);
    flow.narrow_target(&in_body, Narrowing::NotNull);
    flow.finish_try_body(&writes([]));
    flow.narrow_target(&everywhere, Narrowing::NotNull);
    flow.narrow_target(&in_catch, Narrowing::NotNull);
    flow.finish_try_catch(&writes([]));
    flow.finish_try_without_finally();
    assert_eq!(
        all_facts(db.db(), &flow),
        [(everywhere, Narrowing::NotNull)]
    );
}

/// The body throws into one of the catches, so none sees what another did.
#[test]
fn every_catch_starts_from_the_same_facts() {
    let db = TestDb::default();
    let (x, y) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.narrow_target(&x, Narrowing::NotNull);
    flow.begin_try();
    flow.finish_try_body(&writes([]));
    flow.clear_target(&x);
    flow.narrow_target(&y, Narrowing::NotNull);
    flow.finish_try_catch(&writes([&x]));
    assert_eq!(all_facts(db.db(), &flow), [(x, Narrowing::NotNull)]);
    flow.finish_try_catch(&writes([]));
    flow.finish_try_without_finally();
    assert_eq!(all_facts(db.db(), &flow), []);
}

#[test]
fn a_catch_that_ends_the_flow_leaves_the_facts_of_the_body() {
    let db = TestDb::default();
    let (checked, written) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.narrow_target(&written, Narrowing::NotNull);
    flow.begin_try();
    flow.narrow_target(&checked, Narrowing::NotNull);
    flow.finish_try_body(&writes([]));
    flow.clear_target(&written);
    flow.end_normal_flow();
    flow.finish_try_catch(&writes([&written]));
    flow.finish_try_without_finally();
    assert!(flow.has_normal_flow());
    assert_eq!(
        all_facts(db.db(), &flow),
        [(checked, Narrowing::NotNull), (written, Narrowing::NotNull)]
    );
}

#[test]
fn a_body_that_ends_the_flow_leaves_the_facts_of_the_catch() {
    let db = TestDb::default();
    let (in_body, in_catch) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_try();
    flow.narrow_target(&in_body, Narrowing::NotNull);
    flow.end_normal_flow();
    flow.finish_try_body(&writes([]));
    assert!(flow.has_normal_flow(), "the exception reaches the catch");
    flow.narrow_target(&in_catch, Narrowing::NotNull);
    flow.finish_try_catch(&writes([]));
    flow.finish_try_without_finally();
    assert!(flow.has_normal_flow());
    assert_eq!(all_facts(db.db(), &flow), [(in_catch, Narrowing::NotNull)]);
}

#[test]
fn a_try_of_which_no_part_completes_ends_the_flow() {
    let db = TestDb::default();
    for has_finally in [true, false] {
        let mut flow = flow(db.db());
        flow.narrow_target(&local(0), Narrowing::NotNull);
        flow.begin_try();
        flow.end_normal_flow();
        flow.finish_try_body(&writes([]));
        flow.end_normal_flow();
        flow.finish_try_catch(&writes([]));
        if has_finally {
            flow.begin_try_finally();
            assert!(flow.has_normal_flow(), "a `finally` always runs");
            flow.finish_try_finally(&writes([]));
        } else {
            flow.finish_try_without_finally();
        }
        assert!(!flow.has_normal_flow(), "`finally`: {has_finally}");
        assert_eq!(
            all_facts(db.db(), &flow),
            [(local(0), Narrowing::NotNull)],
            "`finally`: {has_finally}"
        );
    }
}

/// A `finally` also runs after an exception of the body or of a catch, so it
/// knows neither what they prove nor what they may have written.
#[test]
fn a_finally_knows_what_holds_on_every_way_into_it() {
    let db = TestDb::default();
    let (kept, body_written, catch_written, checked) = (local(0), local(1), local(2), local(3));
    let mut flow = flow(db.db());
    for place in [&kept, &body_written, &catch_written] {
        flow.narrow_target(place, Narrowing::NotNull);
    }
    flow.begin_try();
    flow.narrow_target(&checked, Narrowing::NotNull);
    flow.finish_try_body(&writes([&body_written]));
    assert!(flow.has_narrowing(&catch_written));
    flow.end_normal_flow();
    flow.finish_try_catch(&writes([&catch_written]));
    flow.begin_try_finally();
    assert_eq!(all_facts(db.db(), &flow), [(kept, Narrowing::NotNull)]);
}

/// After the `try` the flow came from a part that completed, so the facts of
/// that part hold again beside those of the `finally`.
#[test]
fn a_finally_adds_its_facts_to_those_of_the_normal_exit() {
    let db = TestDb::default();
    let (checked, in_finally) = (local(0), local(1));
    let mut flow = flow(db.db());
    flow.begin_try();
    flow.narrow_target(&checked, Narrowing::NotNull);
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    assert!(!flow.has_narrowing(&checked));
    flow.narrow_target(&in_finally, Narrowing::NotNull);
    flow.finish_try_finally(&writes([]));
    assert!(flow.has_normal_flow());
    assert_eq!(
        all_facts(db.db(), &flow),
        [
            (checked, Narrowing::NotNull),
            (in_finally, Narrowing::NotNull)
        ]
    );
}

#[test]
fn a_finally_replaces_the_facts_about_what_it_writes() {
    let db = TestDb::default();
    let int = Type::new_primitive(db.db(), PrimitiveType::Int);
    let x = local(0);
    for (after_write, expected) in [
        (None, vec![]),
        (Some(Narrowing::NotNull), vec![Narrowing::NotNull]),
    ] {
        let mut flow = flow(db.db());
        flow.begin_try();
        flow.narrow_target(&x, Narrowing::IsType(int));
        flow.finish_try_body(&writes([]));
        flow.begin_try_finally();
        flow.clear_target(&x);
        if let Some(fact) = after_write {
            flow.narrow_target(&x, fact);
        }
        flow.finish_try_finally(&writes([&x]));
        assert_eq!(known(&flow, &x), expected);
    }
}

#[test]
fn a_finally_that_ends_the_flow_ends_every_path() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.begin_try();
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.end_normal_flow();
    flow.finish_try_finally(&writes([]));
    assert!(!flow.has_normal_flow());
}

#[test]
fn a_try_keeps_the_implications_no_part_of_it_ended() {
    let db = TestDb::default();
    let (x, y, z) = (local(3), local(4), local(5));
    let (of_x, of_y, of_z) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.record_implications(binding(0), true_implies(&x));
    flow.record_implications(binding(1), true_implies(&y));

    flow.begin_try();
    flow.clear_target(&x);
    flow.finish_try_body(&writes([&x]));
    assert_eq!(flow.implications_for(&of_x), None);
    assert_eq!(flow.implications_for(&of_y), Some(&true_implies(&y)));
    flow.end_normal_flow();
    flow.finish_try_catch(&writes([]));

    flow.begin_try_finally();
    assert_eq!(flow.implications_for(&of_y), Some(&true_implies(&y)));
    flow.clear_target(&y);
    flow.record_implications(binding(2), true_implies(&z));
    flow.finish_try_finally(&writes([&y]));
    assert_eq!(flow.implications_for(&of_x), None);
    assert_eq!(flow.implications_for(&of_y), None);
    assert_eq!(flow.implications_for(&of_z), Some(&true_implies(&z)));
}

/// A copy made in the `finally` is a copy of the value the variable has on
/// the normal exit, and one a closure may write there stays marked as such.
#[test]
fn a_finally_hands_on_the_copies_it_makes() {
    let db = TestDb::default();
    let (source, copy, detached) = (local(0), local(1), local(2));
    let mut flow = flow(db.db());
    flow.begin_try();
    flow.narrow_target(&source, Narrowing::NotNull);
    flow.finish_try_body(&writes([]));
    flow.begin_try_finally();
    flow.alias(&copy, &source);
    flow.alias(&detached, &source);
    flow.clear_dependent_targets(&detached);
    flow.finish_try_finally(&writes([&copy, &detached]));
    assert_eq!(flow.representative(&copy), source);
    assert_eq!(known(&flow, &copy), [Narrowing::NotNull]);
    assert!(!flow.is_alias(&detached));
    assert!(flow.is_alias_or_closure_detached(&detached));
}

#[test]
fn a_nested_try_is_a_part_of_the_outer_body() {
    let db = TestDb::default();
    let (x, y) = (local(0), local(1));
    let mut flow = flow(db.db());
    assert_eq!(flow.try_depth(), 0);
    flow.begin_try();
    flow.narrow_target(&x, Narrowing::NotNull);
    flow.begin_try();
    assert_eq!(flow.try_depth(), 2);
    flow.narrow_target(&y, Narrowing::NotNull);
    flow.finish_try_body(&writes([]));
    assert_eq!(flow.try_depth(), 2, "the catches belong to the `try`");
    assert_eq!(all_facts(db.db(), &flow), [(x.clone(), Narrowing::NotNull)]);
    flow.begin_try_finally();
    flow.finish_try_finally(&writes([]));
    assert_eq!(flow.try_depth(), 1);
    assert!(flow.has_narrowing(&x));
    assert!(flow.has_narrowing(&y));
    flow.finish_try_body(&writes([]));
    assert_eq!(all_facts(db.db(), &flow), []);
    flow.finish_try_without_finally();
    assert_eq!(flow.try_depth(), 0);
}

/// A `return` inside the `try` runs the `finally` on its way out.
#[test]
fn a_return_passes_through_the_finally() {
    let db = TestDb::default();
    let (kept, written, added) = (local(0), local(1), local(2));
    for (return_lives, finally_completes) in
        [(true, true), (false, true), (true, false), (false, false)]
    {
        let mut flow = flow(db.db());
        flow.narrow_target(&kept, Narrowing::NotNull);
        flow.narrow_target(&written, Narrowing::NotNull);
        if !return_lives {
            flow.end_normal_flow();
        }
        let returned = flow.freeze_point();
        let entry = flow.freeze_point();
        flow.follow_point(entry);
        flow.enter_callable();
        flow.clear_target(&kept);
        flow.clear_target(&written);
        flow.narrow_target(&added, Narrowing::NotNull);
        if !finally_completes {
            flow.end_normal_flow();
        }
        let finally = flow.freeze_point();

        let exit = flow.through_finally(returned, finally, &writes([&written]));
        let case = format!("return: {return_lives}, finally: {finally_completes}");
        assert_eq!(
            flow.reaches(exit),
            return_lives && finally_completes,
            "{case}"
        );
        flow.follow_point(exit);
        assert_eq!(
            all_facts(db.db(), &flow),
            [
                (kept.clone(), Narrowing::NotNull),
                (added.clone(), Narrowing::NotNull),
            ],
            "{case}"
        );
    }
}

/// Every step of a `try` needs the one that began it.
#[cfg(debug_assertions)]
mod unpaired {
    use super::{TestDb, flow, writes};

    #[test]
    #[should_panic(expected = "finish_try_body pairs with begin_try")]
    fn a_body_belongs_to_a_try() {
        let db = TestDb::default();
        flow(db.db()).finish_try_body(&writes([]));
    }

    #[test]
    #[should_panic(expected = "finish_try_catch pairs with begin_try")]
    fn a_catch_belongs_to_a_try() {
        let db = TestDb::default();
        flow(db.db()).finish_try_catch(&writes([]));
    }

    #[test]
    #[should_panic(expected = "begin_try_finally pairs with begin_try")]
    fn the_start_of_a_finally_belongs_to_a_try() {
        let db = TestDb::default();
        flow(db.db()).begin_try_finally();
    }

    #[test]
    #[should_panic(expected = "finish_try_finally pairs with begin_try")]
    fn the_end_of_a_finally_belongs_to_a_try() {
        let db = TestDb::default();
        flow(db.db()).finish_try_finally(&writes([]));
    }

    #[test]
    #[should_panic(expected = "finish_try_without_finally pairs with begin_try")]
    fn the_end_of_a_try_belongs_to_one() {
        let db = TestDb::default();
        flow(db.db()).finish_try_without_finally();
    }
}
