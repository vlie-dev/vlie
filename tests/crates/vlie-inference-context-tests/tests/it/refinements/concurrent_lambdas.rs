// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lambda arguments of a call in progress. kotlinc enters each function with
//! the assignments of every other lambda argument of the calls around it,
//! also when each runs in place.

use super::assert_unstable;

#[test]
fn lambda_arguments_of_one_call_race_with_each_other() {
    // `capturedByMultipleLambdas.kt` and `flowFromTwoInplaceLambdas.kt` of
    // kotlinc's diagnostic tests.
    assert_unstable(&[
        (
            "the read comes first",
            "var x = 0\nrun2({ r1(x) }, { x = 1 })\nr2(x)",
            "r1",
        ),
        (
            "the write comes first",
            "var x = 0\nrun2({ x = 1 }, { r1(x) })\nr2(x)",
            "r1",
        ),
        (
            "a trailing lambda reads",
            "var x = 0\nrun2({ x = 1 }) { r1(x) }",
            "r1",
        ),
        (
            "no lambda writes",
            "var x = 0\nrun2({ r1(x) }, { r2(x) })\nx = 1",
            "",
        ),
        (
            "a lambda reads what it writes itself",
            "var x = 0\nrun2({ x = 1; r1(x) }, { })",
            "",
        ),
        (
            "one of three lambdas writes",
            "var x = 0\nrun3({ r1(x) }, { x = 1; r2(x) }, { r3(x) })",
            "r1 r3",
        ),
        (
            "named arguments",
            "var x = 0\nrun2(a = { r1(x) }, b = { x = 1 })",
            "r1",
        ),
        (
            "anonymous functions",
            "var x = 0\nrun2(fun() { r1(x) }, fun() { x = 1 })",
            "r1",
        ),
        (
            "an escaping call",
            "var x = 0\nkeep2({ r1(x) }, { x = 1 })",
            "r1",
        ),
    ]);
}

#[test]
fn a_function_inside_a_lambda_argument_races_with_it() {
    assert_unstable(&[
        (
            "a write before a nested lambda in place",
            "var x = 0\nrun { x = 1; r1(x); run { r2(x) } }",
            "r2",
        ),
        (
            "a write after a nested lambda in place",
            "var x = 0\nrun { run { r1(x) }; x = 1; r2(x) }",
            "r1",
        ),
        (
            "an escaping nested lambda",
            "var x = 0\nrun { x = 1; keep { r1(x) } }",
            "r1",
        ),
        (
            "a local function",
            "var x = 0\nrun { x = 1; fun read() { r1(x) } }",
            "r1",
        ),
        (
            "a method of an object",
            "var x = 0\nrun { x = 1; object { fun m() { r1(x) } } }",
            "r1",
        ),
        (
            "an accessor of an object",
            "var x = 0\nrun { x = 1; object { val y: Int get() = r1(x) } }",
            "r1",
        ),
        (
            "an initializer of an object, which is no function",
            "var x = 0\nrun { x = 1; object { init { r1(x) } } }",
            "",
        ),
        (
            "an initializer of a local class, which is no function",
            "var x = 0\nrun { x = 1; class C { init { r1(x) } } }",
            "",
        ),
        (
            "a lambda in the initializer of an object",
            "var x = 0\nrun { x = 1; object { init { run { r1(x) } } } }",
            "r1",
        ),
        (
            "an object in a lambda in the initializer of an object",
            "var x = 0\nrun { x = 1; object { init { run { object { init { r1(x) } } } } } }",
            "r1",
        ),
        (
            "a local of the outer lambda",
            "run { var x = 0; x = 1; run { r1(x) } }",
            "",
        ),
        (
            "a lambda that no call takes",
            "val g = { var x = 0; x = 1; run { r1(x) } }",
            "",
        ),
    ]);
}

#[test]
fn an_ordinary_argument_reads_while_the_lambdas_wait() {
    assert_unstable(&[
        (
            "a lambda in an ordinary argument",
            "var x = 0\nrunWith(run { r1(x) }) { x = 1 }",
            "r1",
        ),
        (
            "the ordinary argument itself",
            "var x = 0\nrunWith(take(r1(x))) { x = 1 }",
            "",
        ),
        (
            "the receiver of the call",
            "var x = 0\nrun { r1(x) }.run { x = 1 }",
            "r1",
        ),
        (
            "the receiver of a chain of calls",
            "var x = 0\nrun { r1(x) }.run { r2(x) }.run { x = 1 }",
            "r1 r2",
        ),
        (
            "the receiver of a safe call, which comes first",
            "var x = 0\nrun { r1(x) }?.run { x = 1 }",
            "",
        ),
        (
            "a write in the receiver",
            "var x = 0\nrun { x = 1 }.run { r1(x) }",
            "",
        ),
        (
            "two calls in sequence",
            "var x = 0\nrun { r1(x) }\nrun { x = 1 }\nrun { r2(x) }",
            "",
        ),
    ]);
}

#[test]
fn a_race_reaches_everything_inside_the_lambdas() {
    assert_unstable(&[
        (
            "nested lambdas in place",
            "var x = 0\nrun2({ run { r1(x) } }, { run { x = 1 } })",
            "r1",
        ),
        (
            "a local of one of the lambdas",
            "run2({ var x = 0; run { x = 1 }; r1(x) }, { })",
            "",
        ),
        (
            "a race inside a lambda that races",
            "var x = 0\nrun2({ run2({ r1(x) }, { x = 1 }); r2(x) }, { r3(x) })",
            "r1 r3",
        ),
        (
            "a race inside a closure that escapes",
            "keep { var x = 0; run2({ r1(x) }, { x = 1 }); r2(x) }",
            "r1",
        ),
    ]);
}

#[test]
fn members_of_an_object_take_part_in_the_race() {
    // `objectInParallelLambda` in `objectMembers.kt` of kotlinc's diagnostic
    // tests.
    assert_unstable(&[
        (
            "an initializer reads and a lambda writes",
            "var x = 0\nkeep3(\nobject { init { r1(x) } },\n\
             { object { init { r2(x) } } },\n{ x = 1 })\nr3(x)",
            "r2 r3",
        ),
        (
            "an initializer writes and a lambda reads",
            "var x = 0\nrun2({ object { init { x = 1 } } }, { r1(x) })",
            "r1",
        ),
        (
            "two lambdas of one call in an initializer",
            "var x = 0\nobject { init { run2({ r1(x) }, { x = 1 }) } }",
            "r1",
        ),
        (
            "the lambdas of two initializers",
            "var x = 0\nobject { init { run { r1(x) } } }\n\
             object { init { run { x = 1 } } }",
            "",
        ),
        (
            "the arguments of a superclass constructor",
            "var x = 0\nobject : Base2({ r1(x) }, { x = 1 }) { }",
            "r1",
        ),
    ]);
}
