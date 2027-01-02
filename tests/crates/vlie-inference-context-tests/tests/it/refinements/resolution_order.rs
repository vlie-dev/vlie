// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! kotlinc resolves the lambda arguments of a call after its other
//! arguments, whatever order they are written in.

use vlie_type_model::PrimitiveType;

use super::{Needs, assert_unstable, assert_unstable_for};

const INT: Needs = Needs::Value(PrimitiveType::Int);

#[test]
fn an_ordinary_argument_is_read_before_the_lambdas() {
    assert_unstable(&[
        (
            "the lambda is written first",
            "var x = 0\nkeep({ x = 1 }, r1(x))\nr2(x)",
            "r2",
        ),
        (
            "the lambda is written last",
            "var x = 0\nkeep(r1(x)) { x = 1 }\nr2(x)",
            "r2",
        ),
        (
            "an anonymous function with an expression body",
            "var x = 0\nkeep(fun() = x++, r1(x))\nr2(x)",
            "r2",
        ),
        (
            "ordinary arguments on both sides",
            "var x = 0\ntakeMiddle(r1(x), { x = 1 }, r2(x))\nr3(x)",
            "r3",
        ),
        (
            "a deeply nested read",
            "var x = 0\nkeep({ x = 1 }, take(take(1, r1(x))))",
            "",
        ),
        (
            "a call without other arguments",
            "var x = 0\nkeep { x = 1 }\nr1(x)",
            "r1",
        ),
    ]);
}

#[test]
fn an_ordinary_argument_writes_before_the_lambdas() {
    assert_unstable(&[
        (
            "the lambda is written first",
            "var x = 0\nkeep({ r1(x) }, x++)",
            "",
        ),
        (
            "the lambda is written last",
            "var x = 0\nkeep(x++) { r1(x) }",
            "",
        ),
        (
            "a write after the call",
            "var x = 0\nkeep({ r1(x) }, x++)\nx = 1",
            "r1",
        ),
    ]);
}

#[test]
fn nested_calls_order_their_own_lambdas() {
    assert_unstable(&[
        (
            "a call in a lambda of a call",
            "var x = 0\nkeep({ keep({ x = 1 }, r1(x)); r2(x) }, r3(x))\nr4(x)",
            "r1 r2 r4",
        ),
        (
            "a call in an ordinary argument of a call",
            "var x = 0\nkeep({ x = 1 }, keep({ x = 2 }, r1(x)))\nr2(x)",
            "r2",
        ),
        (
            "a local of a lambda",
            "keep({ var x = 0; keep({ x = 1 }, r1(x)); r2(x) }, 1)",
            "r2",
        ),
    ]);
}

#[test]
fn lambdas_of_one_call_resolve_in_their_written_order() {
    assert_unstable_for(
        INT,
        &[
            (
                "the write has its type",
                "var x = 0\nkeep2({ x = 1 }, { r1(x) })",
                "",
            ),
            (
                "the write has no type yet",
                "var x = 0\nkeep2({ r1(x) }, { x = 1 })",
                "r1",
            ),
        ],
    );
}

#[test]
fn a_member_orders_its_arguments_by_positions_of_the_declaring_body() {
    // The class starts far from the start of the body, and its positions are
    // measured from the start of the member.
    let padding = "val padding = \"some text in front of the local class\"";
    assert_unstable_for(
        INT,
        &[
            (
                "the lambda of a member has no type yet",
                &format!(
                    "{padding}\nvar x = 0\n\
                     class C {{ fun m() {{ keep({{ x = 1 }}, r1(x)) }} }}"
                ),
                "r1",
            ),
            (
                "the ordinary argument of a member has its type",
                &format!(
                    "{padding}\nvar x = 0\n\
                     class C {{ fun m() {{ keep({{ r1(x) }}, x++) }} }}"
                ),
                "",
            ),
            (
                "a member in a lambda that waits",
                &format!(
                    "{padding}\nvar x = 0\n\
                     keep({{ object {{ fun m() {{ x = 1 }} }} }}, r1(x))"
                ),
                "",
            ),
        ],
    );
}
