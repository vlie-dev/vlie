// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The copies that are still known after two paths meet.

use vlie_inference_flow_facts::Narrowing;
use vlie_salsa::TestDb;

use super::{branch, place, relation, run};
use crate::support::flow;

/// The relation after `before` and the join of the two paths.
fn joined(before: &str, left: &str, right: &str) -> String {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, before);
    branch(&mut flow, left, right);
    relation(&flow)
}

#[test]
fn a_join_keeps_the_copies_that_both_paths_know() {
    for (before, left, right, expected) in [
        ("b=a", "", "", "b=a"),
        ("b=a", "c=a", "d=a", "b=a"),
        ("b=a", "c=b", "c=a", "b=a c=a"),
        // Each path assigns the same value anew.
        ("", "b=a", "b=a", "b=a"),
        ("", "b=a.x", "c=a b=c.x", "b=a.x"),
        ("b=a", "!b b=a", "", "b=a"),
        ("b=a c=a", "b=c", "c=b", "c=a b=a"),
        // Only one path makes the copy, or each makes another one.
        ("", "b=a", "", ""),
        ("", "", "b=a", ""),
        ("", "b=a", "b=c", ""),
        ("", "c=a d=a", "c=b d=b", ""),
        ("b=a", "!b", "", ""),
        ("b=a", "", "!b", ""),
        ("b=a", "!b", "!b", ""),
    ] {
        assert_eq!(
            joined(before, left, right),
            expected,
            "{before} [{left}] [{right}]"
        );
    }
}

#[test]
fn copies_from_before_the_paths_survive_a_write_of_their_representative() {
    for (before, written, expected) in [
        ("b=a c=a", "!a", "c=b"),
        ("b=a c=a d=a", "!a", "c=b d=b"),
        ("b=a c=a d=a", "!b", "c=a d=a"),
        ("b=a c=a d=a", "!a !b", "d=c"),
        ("b=a", "!a", ""),
        ("b=a.x c=a.x", "!a", "c=b"),
        ("b=a.x c=a.x", "!a.x", "c=b"),
        ("b=a.x c=a.x", "!a.y", "b=a.x c=a.x"),
        // The value that `a` gets again is another one.
        ("b=a c=a", "a=d", "c=b"),
    ] {
        for (left, right) in [(written, ""), ("", written)] {
            assert_eq!(
                joined(before, left, right),
                expected,
                "{before} [{left}] [{right}]"
            );
        }
    }
}

#[test]
fn different_writes_on_the_two_paths_leave_the_places_neither_wrote() {
    for (before, left, right, expected) in [
        ("b=a c=a d=a", "!a", "!b", "d=c"),
        ("b=a c=a d=a", "!a", "!a", "c=b d=b"),
        ("b=a c=a d=a e=a", "!a", "!b !c", "e=d"),
        ("b=a c=a", "!b", "!c", ""),
        ("b=a c=a", "!a", "!c", ""),
    ] {
        assert_eq!(
            joined(before, left, right),
            expected,
            "{before} [{left}] [{right}]"
        );
    }
}

#[test]
fn a_write_on_an_inner_path_counts_at_the_outer_join() {
    // if (p) { if (q) a = ... }
    for (inner_left, inner_right) in [("!a", ""), ("", "!a")] {
        for inner_first in [true, false] {
            let db = TestDb::default();
            let mut flow = flow(db.db());
            run(&mut flow, "b=a c=a");
            flow.defer_continuation();
            branch(&mut flow, inner_left, inner_right);
            let inner = flow.freeze_point();
            flow.follow_continuation();
            let skipped = flow.freeze_point();
            let node = if inner_first {
                flow.join_nodes(inner, skipped)
            } else {
                flow.join_nodes(skipped, inner)
            };
            flow.follow_point(node);
            assert_eq!(
                relation(&flow),
                "c=b",
                "[{inner_left}] [{inner_right}] inner first: {inner_first}"
            );
        }
    }
}

#[test]
fn the_latest_of_two_writes_to_a_place_counts() {
    // `b` has a write from before the outer fork on both inner paths, and a
    // newer one on one of them. So `b` isn't the copy from before the fork
    // any more, and no longer equals `c` once the other path writes `a`.
    for (inner_left, inner_right) in [("", "b=a"), ("b=a", "")] {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        run(&mut flow, "b=a c=a b=a");
        flow.defer_continuation();
        branch(&mut flow, inner_left, inner_right);
        assert_eq!(relation(&flow), "c=a b=a");
        let inner = flow.freeze_point();
        flow.follow_continuation();
        run(&mut flow, "!a");
        let other = flow.freeze_point();
        let node = flow.join_nodes(inner, other);
        flow.follow_point(node);
        assert_eq!(relation(&flow), "", "[{inner_left}] [{inner_right}]");
    }
}

#[test]
fn a_copy_made_after_a_join_is_the_youngest() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a");
    branch(&mut flow, "c=a d=a e=a", "e=a");
    run(&mut flow, "f=a !a");
    // `b` and `e` are known from before the join.
    assert_eq!(relation(&flow), "e=b f=b");
}

#[test]
fn a_fact_about_a_copy_says_nothing_of_another_copy_after_a_join_of_different_values() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    branch(&mut flow, "c=a d=a", "c=b d=b");
    flow.narrow_target(&place("c"), Narrowing::NotNull);
    assert!(!flow.has_narrowing(&place("d")));
    assert_ne!(
        flow.representative(&place("c")),
        flow.representative(&place("d"))
    );
}

#[test]
fn a_closure_detached_copy_stays_marked_where_both_paths_know_a_copy() {
    for (before, left, right, alias, marked) in [
        ("b=a", "~b", "~b", false, true),
        ("b=a", "~b", "", false, true),
        ("b=a", "", "~b", false, true),
        ("b=a ~b", "", "", false, true),
        ("b=a", "~b", "!b", false, false),
        ("b=a", "!b", "~b", false, false),
        ("", "b=a ~b", "", false, false),
        ("b=a ~b", "!b", "", false, false),
        // Each path makes the copy anew.
        ("b=a ~b", "b=a", "b=a", true, true),
        ("b=a ~b", "b=a", "", false, true),
    ] {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        run(&mut flow, before);
        branch(&mut flow, left, right);
        let case = format!("{before} [{left}] [{right}]");
        assert_eq!(flow.is_alias(&place("b")), alias, "{case}");
        assert_eq!(
            flow.is_alias_or_closure_detached(&place("b")),
            marked,
            "{case}"
        );
    }
}

#[test]
fn a_copy_that_the_join_knows_sheds_the_mark_with_its_next_write() {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    run(&mut flow, "b=a ~b");
    branch(&mut flow, "b=a", "b=a");
    assert_eq!(relation(&flow), "b=a");
    run(&mut flow, "!b");
    assert!(!flow.is_alias_or_closure_detached(&place("b")));
}

#[test]
fn a_finally_block_adds_its_copies_to_those_of_the_edge_through_it() {
    for (edge, finally, writes, expected, marked) in [
        ("b=a", "c=a", &["c"][..], "b=a c=a", false),
        ("b=a", "", &[], "b=a", false),
        ("b=a", "!b", &["b"], "", false),
        ("b=a c=a", "a=d", &["a"], "c=b a=d", false),
        ("", "b=a ~b", &["b"], "", true),
        ("b=a", "b=a ~b", &["b"], "", true),
    ] {
        let db = TestDb::default();
        let mut flow = flow(db.db());
        flow.defer_continuation();
        run(&mut flow, edge);
        let entry = flow.freeze_point();
        flow.follow_continuation();
        run(&mut flow, finally);
        let exit = flow.freeze_point();
        let writes = writes.iter().map(|name| place(name)).collect();
        let node = flow.through_finally(entry, exit, &writes);
        flow.follow_point(node);
        assert_eq!(relation(&flow), expected, "[{edge}] [{finally}]");
        assert_eq!(
            flow.is_alias_or_closure_detached(&place("b")) && !flow.is_alias(&place("b")),
            marked,
            "[{edge}] [{finally}]"
        );
    }
}
