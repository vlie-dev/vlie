// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads inside a closure that can run after a later write of their local.
//!
//! kotlinc collects the assignments that can follow the creation of each
//! closure from the structure of the body, and makes the local unstable
//! inside a closure that does not run in place.

use super::{Needs, Scene, assert_unstable};

#[test]
fn a_closure_reads_unstable_what_the_code_after_it_writes() {
    assert_unstable(&[
        ("a lambda", "var x = 0\nkeep { r1(x) }\nx = 1\nr2(x)", "r1"),
        (
            "an anonymous function",
            "var x = 0\nkeep(fun() { r1(x) })\nx = 1",
            "r1",
        ),
        (
            "a local function",
            "var x = 0\nfun read() { r1(x) }\nx = 1",
            "r1",
        ),
        (
            "a local function with an expression body",
            "var x = 0\nfun read() = r1(x)\nx = 1",
            "r1",
        ),
        (
            "a write before the closure",
            "var x = 0\nx = 1\nkeep { r1(x) }",
            "",
        ),
        (
            "closures on both sides of the write",
            "var x = 0\nkeep { r1(x) }\nx = 1\nkeep { r2(x) }",
            "r1",
        ),
        (
            "a later write in another closure",
            "var x = 0\nkeep { r1(x) }\nkeep { x = 1 }",
            "r1",
        ),
        (
            "a later write in a lambda that runs in place",
            "var x = 0\nkeep { r1(x) }\nrun { x = 1 }\nr2(x)",
            "r1",
        ),
        (
            "a later write of another local",
            "var x = 0\nvar y = 0\nkeep { r1(x); r2(y) }\ny = 1",
            "r2",
        ),
        (
            "a later compound assignment",
            "var x = 0\nkeep { r1(x) }\nx += 1",
            "r1",
        ),
        (
            "a later increment in an argument",
            "var x = 0\nkeep { r1(x) }\ntake(x++)",
            "r1",
        ),
    ]);
}

#[test]
fn only_closures_that_escape_read_a_later_write() {
    assert_unstable(&[
        ("in place", "var x = 0\nrun { r1(x) }\nx = 1", ""),
        (
            "escaping inside in place",
            "var x = 0\nrun { r1(x); keep { r2(x) } }\nx = 1",
            "r2",
        ),
        (
            "in place inside escaping",
            "var x = 0\nkeep { r1(x); run { r2(x) } }\nx = 1",
            "r1 r2",
        ),
        (
            "a write at the end of a lambda that runs in place",
            "var x = 0\nrun { keep { r1(x) }; x = 1 }",
            "r1",
        ),
        (
            "a local of an escaping closure",
            "keep { var x = 0; keep { r1(x) }; r2(x); x = 1 }",
            "r1",
        ),
        (
            "a local of an escaping closure, read in place",
            "keep { var x = 0; run { r1(x) }; x = 1 }",
            "",
        ),
    ]);
}

#[test]
fn a_write_in_another_branch_is_no_later_write() {
    assert_unstable(&[
        (
            "the other branch of an if",
            "var x = 0\nif (c) keep { r1(x) } else x = 1",
            "",
        ),
        (
            "the other branch of an if, in a closure of its own",
            "var x = 0\nif (c) keep { r1(x) } else keep { x = 1 }",
            "",
        ),
        (
            "the same branch",
            "var x = 0\nif (c) { keep { r1(x) }; x = 1 }",
            "r1",
        ),
        (
            "the branch taken when a condition holds",
            "var x = 0\nif (keep { r1(x) }) x = 1",
            "r1",
        ),
        (
            "the branch taken when a condition fails",
            "var x = 0\nif (keep { r1(x) }) a() else x = 1",
            "",
        ),
        (
            "branches at different depths",
            "var x = 0\nif (c) { if (c) keep { r1(x) } } else { if (c) x = 1 }",
            "",
        ),
        (
            "an inner branch and the code after it",
            "var x = 0\nif (c) { if (c) keep { r1(x) } else a(); x = 1 }",
            "r1",
        ),
        (
            "after the if",
            "var x = 0\nif (c) keep { r1(x) } else a()\nx = 1",
            "r1",
        ),
        (
            "an else-if branch",
            "var x = 0\nif (c) keep { r1(x) } else if (take(x++)) x = 1 else x = 2",
            "",
        ),
        (
            "the right side of a conjunction",
            "var x = 0\nkeep { r1(x) } && take(x++)",
            "r1",
        ),
        (
            "the fallback of an elvis operator",
            "var x = 0\na(keep { r1(x) } ?: x++)",
            "r1",
        ),
    ]);
}

#[test]
fn the_branches_of_a_when_exclude_each_other() {
    assert_unstable(&[
        (
            "a later branch",
            "var x = 0\nwhen { c -> keep { r1(x) }\nelse -> x = 1 }",
            "",
        ),
        (
            "an earlier branch",
            "var x = 0\nwhen { c -> x = 1\nelse -> keep { r1(x) } }",
            "",
        ),
        (
            "the condition of a later branch",
            "var x = 0\nwhen { keep { r1(x) } -> a()\ntake(x++) -> a() }",
            "",
        ),
        (
            "the condition and the body of one branch",
            "var x = 0\nwhen { keep { r1(x) } -> x = 1 }",
            "r1",
        ),
        (
            "the subject and a branch",
            "var x = 0\nwhen (keep { r1(x) }) { true -> x = 1\nelse -> a() }",
            "r1",
        ),
        (
            "the subject and a condition",
            "var x = 0\nwhen (keep { r1(x) }) { take(x++) -> a() }",
            "r1",
        ),
        (
            "branches of a when with a subject",
            "var x = 0\nwhen (c) { true -> keep { r1(x) }\nelse -> x = 1 }",
            "",
        ),
        (
            "conditions of a when with a subject",
            "var x = 0\nwhen (c) { keep { r1(x) } -> a()\ntake(x++) -> a() }",
            "",
        ),
        (
            "two conditions of one branch",
            "var x = 0\nwhen (c) { keep { r1(x) }, take(x++) -> a() }",
            "r1",
        ),
        (
            "after the when",
            "var x = 0\nwhen (c) { true -> keep { r1(x) } }\nx = 1",
            "r1",
        ),
    ]);
}

#[test]
fn a_jump_ends_no_path() {
    // kotlinc has no liveness here, as `capturedWithControlJumps.kt` of its
    // diagnostic tests shows.
    assert_unstable(&[
        ("a return", "var x = 0\nkeep { r1(x) }\nreturn\nx = 1", "r1"),
        (
            "a return on one path",
            "var x = 0\nkeep { r1(x) }\nif (c) return\nx = 1",
            "r1",
        ),
        (
            "a throw",
            "var x = 0\nkeep { r1(x) }\nthrow fail()\nx = 1",
            "r1",
        ),
        (
            "a break",
            "var x = 0\nwhile (c) { x = 1; keep { r1(x) }; break }",
            "r1",
        ),
        (
            "a return from a loop",
            "var x = 0\nwhile (c) { x = 1; keep { r1(x) }; return }",
            "r1",
        ),
        (
            "a continue",
            "var x = 0\nwhile (c) { keep { r1(x) }; continue; x = 1 }",
            "r1",
        ),
        (
            "a labelled break",
            "var x = 0\nouter@ while (c) { while (c) { keep { r1(x) }; break@outer }; x = 1 }",
            "r1",
        ),
        (
            "a labelled continue",
            "var x = 0\nouter@ while (c) { x = 1\nwhile (c) { keep { r1(x) }; continue@outer } }",
            "r1",
        ),
        (
            "a labelled return from a lambda that runs in place",
            "var x = 0\nrun { keep { r1(x) }; return@run; x = 1 }",
            "r1",
        ),
    ]);
}

#[test]
fn a_loop_repeats_the_writes_before_its_closure() {
    assert_unstable(&[
        (
            "a while loop",
            "var x = 0\nwhile (c) { x = 1; keep { r1(x) } }",
            "r1",
        ),
        (
            "a do-while loop",
            "var x = 0\ndo { x = 1; keep { r1(x) } } while (c)",
            "r1",
        ),
        (
            "the condition of a while loop",
            "var x = 0\nwhile (take(x++)) { keep { r1(x) } }",
            "r1",
        ),
        (
            "the condition of a do-while loop",
            "var x = 0\ndo { keep { r1(x) } } while (take(x++))",
            "r1",
        ),
        (
            "a for loop",
            "var x = 0\nfor (i in items()) { x = 1; keep { r1(x) } }",
            "r1",
        ),
        (
            "the range of a for loop runs once",
            "var x = 0\nfor (i in items(x++)) { keep { r1(x) } }",
            "",
        ),
        (
            "branches that exclude each other within one iteration",
            "var x = 0\nwhile (c) { if (c) keep { r1(x) } else x = 1 }",
            "r1",
        ),
        (
            "a write before the loop",
            "var x = 0\nx = 1\nwhile (c) { keep { r1(x) } }",
            "",
        ),
        (
            "a write after the loop",
            "var x = 0\nwhile (c) { keep { r1(x) } }\nx = 1",
            "r1",
        ),
        (
            "the outer of two loops",
            "var x = 0\nwhile (c) { x = 1\nwhile (c) { keep { r1(x) } } }",
            "r1",
        ),
        (
            "two loops in sequence",
            "var x = 0\nwhile (c) { x = 1 }\nwhile (c) { keep { r1(x) } }",
            "",
        ),
        (
            "a loop inside the closure",
            "keep { var x = 0\nwhile (c) { x = 1; keep { r1(x) } } }",
            "r1",
        ),
    ]);
}

#[test]
fn each_iteration_declares_its_own_local() {
    // `capturedWithControlJumps.kt`, test5 and test6, of kotlinc's
    // diagnostic tests.
    assert_unstable(&[
        (
            "a write before the closure",
            "while (c) { var x = 0; x = 1; keep { r1(x) } }",
            "",
        ),
        (
            "a write after the closure",
            "while (c) { var x = 0; keep { r1(x) }; x = 1 }",
            "r1",
        ),
        (
            "a local of the outer loop, read in the inner one",
            "while (c) { var x = 0\nwhile (c) { x = 1; keep { r1(x) } }\nkeep { r2(x) } }",
            "r1",
        ),
        (
            "branches of one iteration",
            "while (c) { var x = 0; if (c) x = 1 else keep { r1(x) } }",
            "",
        ),
        (
            "a for loop",
            "for (i in items()) { var x = 0; x = 1; keep { r1(x) } }",
            "",
        ),
        (
            "a method of a class",
            "while (c) { var x = 0; x = 1; class C { fun m() { r1(x) } } }",
            "",
        ),
    ]);
}

#[test]
fn a_try_leads_to_its_handlers() {
    // `capturedWithControlJumps.kt`, test3, of kotlinc's diagnostic tests.
    assert_unstable(&[
        (
            "a catch clause",
            "var x = 0\ntry { keep { r1(x) }; a() } catch (e: Throwable) { x = 1 }",
            "r1",
        ),
        (
            "a catch clause of a block that returns",
            "var x = 0\ntry { keep { r1(x) }; a()\nreturn } catch (e: Throwable) { x = 1 }",
            "r1",
        ),
        (
            "a finally clause",
            "var x = 0\ntry { keep { r1(x) }; return } finally { x = 1 }",
            "r1",
        ),
        (
            "the finally clause, for a closure in a catch clause",
            "var x = 0\ntry { a() } catch (e: Throwable) { keep { r1(x) } } finally { x = 1 }",
            "r1",
        ),
        (
            "the try block, for a closure in a catch clause",
            "var x = 0\ntry { x = 1 } catch (e: Throwable) { keep { r1(x) } }",
            "",
        ),
        (
            "another catch clause",
            "var x = 0\ntry { a() } catch (e: Error) { keep { r1(x) } }\n\
             catch (e: Throwable) { x = 1 }",
            "",
        ),
        (
            "after the try",
            "var x = 0\ntry { keep { r1(x) }; return } finally { a() }\nx = 1",
            "r1",
        ),
    ]);
}

#[test]
fn a_write_inside_its_own_value_follows_the_closure_in_that_value() {
    assert_unstable(&[
        ("an assignment", "var x = 0\nx = keep { r1(x) }", "r1"),
        (
            "an assignment in a branch",
            "var x = 0\nif (c) x = keep { r1(x) }",
            "r1",
        ),
        (
            "an initializer, which is no write",
            "var x = 0\nvar y = keep { r1(x) }",
            "",
        ),
        (
            "the arguments of the object that writes",
            "var x = 0\nobject : Base(keep { r1(x) }) { init { x = 1 } }",
            "r1",
        ),
    ]);
}

/// A closure that reads `x`, then `depth` nested `try` statements in loops,
/// with a write of `x` in the innermost `finally` clause.
fn nested_finally(depth: usize) -> Scene {
    let inner = (0..depth).fold(String::from("x = 1"), |inner, _| {
        format!("while (c) {{ try {{ if (c) break }} finally {{ {inner} }}; break }}")
    });
    Scene::new(&format!("var x = 0\nkeep {{ r1(x) }}\n{inner}"))
}

#[test]
fn the_depth_of_handlers_and_loops_hides_no_later_write() {
    for depth in [1, 17, 40] {
        assert_eq!(
            nested_finally(depth).unstable(Needs::SameValue),
            ["r1"],
            "{depth} statements"
        );
    }
}
