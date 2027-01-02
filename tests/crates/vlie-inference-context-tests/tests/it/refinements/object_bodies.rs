// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads and writes in the members of anonymous objects and local classes.
//!
//! An anonymous object initializes where it is written, and a method of it
//! or any member of a local class can run later. The expectations follow
//! `objectMembers.kt` of kotlinc's diagnostic tests.

use super::assert_unstable;

#[test]
fn a_write_in_a_deferred_member_captures_its_local() {
    assert_unstable(&[
        (
            "a method of an object",
            "var x = 0\nr1(x)\nobject { fun m() { x = 1 } }\nr2(x)",
            "r2",
        ),
        (
            "a method of a local class",
            "var x = 0\nr1(x)\nclass C { fun m() { x = 1 } }\nr2(x)",
            "r2",
        ),
        (
            "an initializer of a local class",
            "var x = 0\nr1(x)\nclass C { init { x = 1 } }\nr2(x)",
            "r2",
        ),
        (
            "a property of a local class",
            "var x = 0\nclass C { val y = x++ }\nr1(x)",
            "r1",
        ),
        (
            "an accessor of a local class",
            "var x = 0\nclass C { val y: Int get() = x++ }\nr1(x)",
            "r1",
        ),
        (
            "a secondary constructor of a local class",
            "var x = 0\nclass C { constructor() { x = 1 } }\nr1(x)",
            "r1",
        ),
        (
            "an initializer of an inner class of an object",
            "var x = 0\nobject { inner class C { init { x = 1 } } }\nr1(x)",
            "r1",
        ),
        (
            "a nested object in a method",
            "var x = 0\nobject { fun m() { object { init { x = 1 } } } }\nr1(x)",
            "r1",
        ),
        (
            "a method of a nested object",
            "var x = 0\nobject { init { object { fun m() { x = 1 } } } }\nr1(x)",
            "r1",
        ),
    ]);
}

#[test]
fn a_write_that_initializes_an_object_runs_in_place() {
    assert_unstable(&[
        (
            "an initializer block",
            "var x = 0\nobject { init { x = 1 } }\nr1(x)",
            "",
        ),
        ("a property", "var x = 0\nobject { val y = x++ }\nr1(x)", ""),
        (
            "an accessor, for which the analysis records no closure",
            "var x = 0\nobject { val y: Int get() = x++ }\nr1(x)",
            "",
        ),
        (
            "a nested object",
            "var x = 0\nobject { init { object { init { x = 1 } } } }\nr1(x)",
            "",
        ),
        (
            "a lambda in place in the initializer",
            "var x = 0\nobject { init { run { x = 1 } } }\nr1(x)",
            "",
        ),
        (
            "a closure that escapes the initializer",
            "var x = 0\nr1(x)\nobject { init { keep { x = 1 } } }\nr2(x)",
            "r2",
        ),
        (
            "an object in a lambda in place in the initializer",
            "var x = 0\nobject { init { run { object { init { x = 1 } } } } }\nr1(x)",
            "",
        ),
        (
            "an object in a closure that escapes the initializer",
            "var x = 0\nobject { init { keep { object { init { x = 1 } } } } }\nr1(x)",
            "r1",
        ),
        (
            "an object in a lambda in place of the body",
            "var x = 0\nrun { object { init { x = 1 } }; r1(x) }\nr2(x)",
            "",
        ),
        (
            "an object in a closure of the body",
            "var x = 0\nkeep { object { init { x = 1 } } }\nr1(x)",
            "r1",
        ),
    ]);
}

#[test]
fn a_write_anywhere_in_an_object_reaches_every_read_inside_it() {
    assert_unstable(&[
        (
            "initializer blocks around the write",
            "var x = 0\nvar y = 0\nobject {\ninit { r1(x) }\ninit { x = 1 }\n\
             init { r2(x); r3(y) }\nfun m() { r4(x) } }\nr5(x)",
            "r1 r2 r4",
        ),
        (
            "a method writes",
            "var x = 0\nobject { init { r1(x) }\nfun a() { r2(x) }\n\
             fun b() { x = 1 }\nfun d() { r3(x) } }\nr4(x)",
            "r1 r2 r3 r4",
        ),
        (
            "an accessor writes",
            "var x = 0\nobject { init { r1(x) }\nval y: Int get() = x++ }\nr2(x)",
            "r1",
        ),
        (
            "a nested object writes",
            "var x = 0\nobject { init { r1(x); object { init { x = 1; r2(x) } } } }",
            "r1 r2",
        ),
        (
            "a nested object reads",
            "var x = 0\nobject { init { object { init { r1(x) } }; x = 1 } }",
            "r1",
        ),
        (
            "a write in another object",
            "var x = 0\nobject { init { r1(x) } }\nobject { init { x = 1 } }",
            "",
        ),
        (
            "two objects in one object",
            "var x = 0\nobject { init { object { init { r1(x) } }\nobject { init { x = 1 } } } }",
            "r1",
        ),
        (
            "a read and a write in lambdas in place",
            "var x = 0\nobject { init { run { r1(x) }; run { x = 1 } } }",
            "r1",
        ),
    ]);
}

#[test]
fn a_member_that_can_run_later_reads_later_writes() {
    assert_unstable(&[
        (
            "a method of an object",
            "var x = 0\nobject { fun m() { r1(x) } }\nx = 1",
            "r1",
        ),
        (
            "an accessor of an object",
            "var x = 0\nobject { val y: Int get() = r1(x) }\nx = 1",
            "r1",
        ),
        (
            "a setter of an object",
            "var x = 0\nobject { var y = 0\nset(v) { r1(x) } }\nx = 1",
            "r1",
        ),
        (
            "an initializer of an object",
            "var x = 0\nobject { init { r1(x) } }\nx = 1",
            "",
        ),
        (
            "a property of an object",
            "var x = 0\nobject { val y = r1(x) }\nx = 1",
            "",
        ),
        (
            "a lambda in place in the initializer of an object",
            "var x = 0\nobject { init { run { r1(x) } } }\nx = 1",
            "",
        ),
        (
            "a closure that escapes the initializer of an object",
            "var x = 0\nobject { init { keep { r1(x) } } }\nx = 1",
            "r1",
        ),
        (
            "an object in a closure that escapes the initializer",
            "var x = 0\nobject { init { keep { object { init { r1(x) } } } } }\nx = 1",
            "r1",
        ),
        (
            "an object in a closure of the body",
            "var x = 0\nkeep { object { init { r1(x) } } }\nx = 1",
            "r1",
        ),
        (
            "an object in a lambda in place of the body",
            "var x = 0\nrun { object { init { r1(x) } } }\nx = 1",
            "",
        ),
        (
            "a method of a local class",
            "var x = 0\nclass C { fun m() { r1(x) } }\nx = 1",
            "r1",
        ),
        (
            "an initializer of a local class",
            "var x = 0\nclass C { init { r1(x) } }\nx = 1",
            "r1",
        ),
        (
            "an initializer of a local class, in a lambda in place",
            "var x = 0\nvar y = 0\nrun { class C { init { r1(x) } }\nx = 1 }\ny = 1",
            "r1",
        ),
        (
            "a write before the class",
            "var x = 0\nx = 1\nclass C { init { r1(x) } }\nobject { fun m() { r2(x) } }",
            "",
        ),
        (
            "the branch without the class",
            "var x = 0\nif (c) { object { fun m() { r1(x) } } } else { x = 1 }",
            "",
        ),
    ]);
}

#[test]
fn a_member_body_writes_later_than_a_closure_before_it() {
    assert_unstable(&[
        (
            "a method of an object",
            "var x = 0\nkeep { r1(x) }\nobject { fun m() { x = 1 } }",
            "r1",
        ),
        (
            "an initializer of an object",
            "var x = 0\nkeep { r1(x) }\nobject { init { x = 1 } }",
            "r1",
        ),
        (
            "an initializer of a local class",
            "var x = 0\nkeep { r1(x) }\nclass C { init { x = 1 } }",
            "r1",
        ),
        (
            "an initializer of an object, for a lambda in place",
            "var x = 0\nrun { r1(x) }\nobject { init { x = 1 } }",
            "",
        ),
        (
            "an object on the other branch",
            "var x = 0\nif (c) keep { r1(x) } else object { init { x = 1 } }",
            "",
        ),
        (
            "a method of a class reads, one of a later object writes",
            "var x = 0\nclass C { fun m() { r1(x) } }\nobject { fun m() { x = 1 } }",
            "r1",
        ),
    ]);
}

#[test]
fn a_member_name_reaches_the_local_it_resolves_to() {
    assert_unstable(&[
        (
            "a local of the member hides the captured one",
            "var x = 0\nobject { fun m() { var x = 0; x = 1 } }\nr1(x)",
            "",
        ),
        (
            "a parameter of the member hides the captured one",
            "var x = 0\nobject { fun m(x: Int) { r1(x) } }\nx = 1",
            "",
        ),
        (
            "a local of a body between the two hides the captured one",
            "var x = 0\n\
             object { fun m() { var x = 0\nobject { fun n() { x = 1 } }\nr1(x) } }\nr2(x)",
            "r1",
        ),
        (
            "a property of this is no local",
            "var x = 0\nobject { var x = 0\nfun m() { this.x = 1 } }\nr1(x)",
            "",
        ),
        (
            "a local of a lambda in the body",
            "keep { var x = 0\nobject { fun m() { x = 1 } }\nr1(x) }",
            "r1",
        ),
        (
            "a local of a lambda in place, written from a local class",
            "run { var x = 0\nr1(x)\nclass C { init { x = 1 } }\nr2(x) }",
            "r2",
        ),
        (
            "a write of an unknown name in a member",
            "var x = 0\nobject { fun m() { z = 1; x.y = 1; a()++ } }\nr1(x)",
            "",
        ),
        (
            "a write of a constant in a member",
            "val x = 0\nobject { fun m() { x = 1 } }\nr1(x)",
            "",
        ),
        (
            "an annotated write in a member",
            "var x = 0\nobject { fun m() { (@A x) = 1 } }\nr1(x)",
            "r1",
        ),
    ]);
}

#[test]
fn the_constructor_of_an_object_reads_later_writes_and_every_part_of_it() {
    // Its supertype arguments are in the body around the object, but kotlinc
    // enters a constructor to read them.
    assert_unstable(&[
        (
            "a later write",
            "var x = 0\nobject : Base(r1(x)) { }\nr2(x)\nx = 1",
            "r1",
        ),
        (
            "an earlier write",
            "var x = 0\nx = 1\nobject : Base(r1(x)) { }",
            "",
        ),
        (
            "a lambda argument before the read",
            "var x = 0\nobject : Base2({ x = 1 }, r1(x)) { }\nr2(x)",
            "r1 r2",
        ),
        (
            "a lambda argument after the read",
            "var x = 0\nobject : Base2(r1(x), { x = 1 }) { }\nr2(x)",
            "r1 r2",
        ),
        (
            "a method of the object",
            "var x = 0\nobject : Base(r1(x)) { fun m() { x = 1 } }",
            "r1",
        ),
        (
            "an initializer of the object",
            "var x = 0\nobject : Base(r1(x)) { init { x = 1 } }\nr2(x)",
            "r1",
        ),
        (
            "a lambda that runs in place",
            "var x = 0\nobject : Base(run { r1(x) }) { }\nx = 1",
            "r1",
        ),
        (
            "an argument of an argument",
            "var x = 0\nobject : Base(object : Base(r1(x)) { }) { init { x = 1 } }",
            "r1",
        ),
        (
            "another branch",
            "var x = 0\nif (c) { object : Base(r1(x)) { } } else { x = 1 }",
            "",
        ),
        (
            "a loop",
            "var x = 0\nwhile (c) { x = 1; object : Base(r1(x)) { } }",
            "r1",
        ),
        (
            "a local of each iteration",
            "while (c) { var x = 0; x = 1; object : Base(r1(x)) { } }",
            "",
        ),
        (
            "a local of a lambda argument",
            "object : Base(keep { var x = 0; r1(x); x = 1 }) { }",
            "",
        ),
        (
            "a write of the lambda around the object",
            "var x = 0\nrun { x = 1; object : Base(r1(x)) { } }",
            "r1",
        ),
    ]);
}

#[test]
fn a_write_in_the_constructor_of_an_object_stays_in_that_object() {
    assert_unstable(&[
        (
            "a write in place",
            "var x = 0\nobject : Base(run { x = 1 }) { init { r1(x) } }\nr2(x)",
            "r1",
        ),
        (
            "a write in the next argument",
            "var x = 0\nobject : Base2(x++, r1(x)) { fun m() { r2(x) } }\nr3(x)",
            "r1 r2",
        ),
        (
            "an object in the argument",
            "var x = 0\nobject : Base2(object { init { x = 1 } }, r1(x)) { init { r2(x) } }\n\
             r3(x)",
            "r1 r2",
        ),
        (
            "a method of an object in the argument",
            "var x = 0\nobject : Base(object { fun m() { x = 1 } }) { fun n() { r1(x) } }",
            "r1",
        ),
    ]);
}

#[test]
fn an_object_in_a_constructor_call_reads_what_the_constructor_reads() {
    assert_unstable(&[
        (
            "an object in the argument",
            "var x = 0\nobject : Base(object { init { r1(x) } }) { }\nx = 1",
            "r1",
        ),
        (
            "an object that no constructor call holds",
            "var x = 0\nobject { init { r1(x) } }\nx = 1",
            "",
        ),
        (
            "a local of the argument",
            "object : Base(run { var x = 0; object { init { r1(x) } }; x = 1 }) { }",
            "",
        ),
        (
            "a constructor call in an initializer",
            "var x = 0\nobject { init { object : Base(r1(x)) { } } }\nx = 1",
            "r1",
        ),
        (
            "a constructor call in an initializer that writes",
            "var x = 0\nobject { init { object : Base(r1(x)) { }; x = 1 } }\nr2(x)",
            "r1",
        ),
        (
            "an object in the argument of a constructor call in an initializer",
            "var x = 0\n\
             object { init { object : Base(object { init { r1(x) } }) { } } }\nx = 1",
            "r1",
        ),
        (
            "a local of an initializer inside the argument",
            "object : Base(object { init { var x = 0; object { init { r1(x) } }; x = 1 } }) { }",
            "",
        ),
        (
            "a local class",
            "var x = 0\nclass L : Base(r1(x)) { fun m() { x = 1 } }",
            "r1",
        ),
        (
            "a write in the constructor call of a local class",
            "var x = 0\nclass L : Base(run { x = 1 })\nr1(x)",
            "r1",
        ),
    ]);
}
