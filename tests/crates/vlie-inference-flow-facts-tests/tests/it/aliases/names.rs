// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names of a value: a fact that holds where a safe call ran is known
//! afterwards about each place that held the value there.

use vlie_inference_flow_facts::Narrowing;
use vlie_salsa::TestDb;

use super::{assign, run, text};
use crate::support::{expr, flow, local};

/// The places that a null check of `checked` is about, where the copies of
/// `history` are made only on the path on which a safe call runs.
fn names(history: &str, checked: &str) -> Vec<String> {
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.defer_continuation();
    run(&mut flow, history);
    flow.narrow_target(&super::place(checked), Narrowing::NotNull);
    flow.join_safe_call(expr(0));
    flow.non_null_result(expr(0))
        .into_iter()
        .map(|(target, fact)| {
            assert_eq!(fact, Narrowing::NotNull);
            text(&target)
        })
        .collect()
}

#[test]
fn a_value_has_the_name_of_its_representative_first_and_then_its_copies() {
    for (history, checked, expected) in [
        ("", "a", &["a"][..]),
        ("c=b", "a", &["a"]),
        ("c=a b=a", "a", &["a", "c", "b"]),
        ("c=a b=c", "b", &["a", "c", "b"]),
        ("b=a.x", "a.x", &["a.x", "b"]),
        ("b=a.x", "a", &["a"]),
        ("b=a", "a.x", &["a.x", "b.x"]),
        ("b=a c=a.x", "c", &["a.x", "b.x", "c"]),
        ("b=a c=a.x", "a.x.y", &["a.x.y", "b.x.y", "c.y"]),
        ("b=a.x", "a.y", &["a.y"]),
    ] {
        assert_eq!(names(history, checked), expected, "[{history}] {checked}");
    }
}

#[test]
fn a_value_has_as_many_names_as_it_has_copies() {
    const COPIES: u32 = 200;
    let db = TestDb::default();
    let mut flow = flow(db.db());
    flow.defer_continuation();
    for copy in 1..=COPIES {
        assign(&mut flow, &local(copy), &local(copy - 1));
    }
    flow.narrow_target(&local(COPIES), Narrowing::NotNull);
    flow.join_safe_call(expr(0));
    let places: Vec<_> = (0..=COPIES)
        .map(|index| (local(index), Narrowing::NotNull))
        .collect();
    assert_eq!(flow.non_null_result(expr(0)), places);
}
