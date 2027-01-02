// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which of several nested functions a `return` leaves.

use super::assert_returned;

#[test]
fn a_return_without_a_label_leaves_the_nearest_function() {
    assert_returned(&[
        // The function `test`.
        ("run { if (c) return a; b }", &["b"]),
        ("run { each { return a }; b }", &["b"]),
        // The anonymous one.
        ("val f = fun(): String { return a }", &["a"]),
        (
            "val f = fun(): String { each { return a }; return b }",
            &["a", "b"],
        ),
        (
            "fun local(): String { each { return a }; return b }",
            &["a", "b"],
        ),
    ]);
}

#[test]
fn a_label_names_the_literal_a_return_leaves() {
    assert_returned(&[
        ("run l@{ return@l a }", &["a"]),
        // `run` isn't the name of a literal with a label of its own.
        ("run l@{ if (c) return@run a; b }", &["b"]),
        ("run { if (c) return@other a; b }", &["b"]),
        ("run { if (c) return@test a; b }", &["b"]),
        ("val f = l@{ return@l a }", &["a"]),
        ("val f = l@ fun(): String { return@l a }", &["a"]),
        ("fun local(): String { return@local a }", &["a"]),
    ]);
}

#[test]
fn a_return_out_of_an_inner_literal_reaches_the_outer_one() {
    assert_returned(&[
        ("run { each { return@run a }; b }", &["a", "b"]),
        ("run { each { each { return@run a } }; b }", &["a", "b"]),
        ("run { call(1, { return@run a }); b }", &["a", "b"]),
        ("run { val f = { return@run a }; b }", &["a", "b"]),
        (
            "run { each { if (c) return@run a; b } }",
            &["each { if (c) return@run a; b }", "a"],
        ),
        ("run l@{ each { return@l a }; b }", &["a", "b"]),
    ]);
}

#[test]
fn what_an_inner_literal_returns_is_its_own() {
    assert_returned(&[
        ("run { each { a }; b }", &["b"]),
        ("run { each { return@each a }; b }", &["b"]),
        ("run { each l@{ return@l a }; b }", &["b"]),
        ("run { fun local(): String { return a }; b }", &["b"]),
        ("run { val f = fun(): String { return a }; b }", &["b"]),
        ("run { { a } }", &["{ a }"]),
    ]);
}

#[test]
fn the_innermost_of_two_literals_with_one_name_is_left() {
    assert_returned(&[
        ("run { run { return@run a }; b }", &["b"]),
        ("run l@{ each l@{ return@l a }; b }", &["b"]),
    ]);
}

#[test]
fn a_return_after_an_inner_literal_leaves_the_outer_one_again() {
    assert_returned(&[
        ("run { run { 1 }; if (c) return@run a; b }", &["a", "b"]),
        (
            "run { call({ run { 1 } }, d ?: return@run a); b }",
            &["a", "b"],
        ),
        (
            "fun local(): String { val f = fun(): Int { return 1 }; return a }",
            &["a"],
        ),
    ]);
}
