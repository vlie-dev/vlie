// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value of a `return` that leaves the literal, wherever it stands.

use super::assert_returned;

#[test]
fn a_return_gives_its_whole_value() {
    assert_returned(&[
        ("run { return@run a }", &["a"]),
        ("run { return@run }", &[]),
        ("run { return@run if (c) a else b }", &["if (c) a else b"]),
        ("run { return@run a ?: b }", &["a ?: b"]),
        (
            "run { return@run when { c -> a; else -> b } }",
            &["when { c -> a; else -> b }"],
        ),
    ]);
}

#[test]
fn the_values_come_in_the_order_of_the_source() {
    assert_returned(&[
        ("run { if (c) { return@run a }; b }", &["a", "b"]),
        (
            "run { if (c) return@run a; if (d) return@run b; e }",
            &["a", "b", "e"],
        ),
        ("run { if (c) return@run a else return@run b }", &["a", "b"]),
        ("run { if (c) { return@run a } else b }", &["a", "b"]),
    ]);
}

#[test]
fn a_return_in_any_statement_is_found() {
    for statement in [
        "if (c) return@run a",
        "if (c) { } else { return@run a }",
        "while (c) { return@run a }",
        "do { return@run a } while (c)",
        "for (i in d) { return@run a }",
        "when (c) { true -> return@run a }",
        "when { c -> { return@run a } }",
        "try { return@run a } catch (e: E) { }",
        "try { } catch (e: E) { return@run a }",
        "try { } finally { return@run a }",
        "l@ while (c) { return@run a }",
    ] {
        let body = format!("run {{ {statement}; end() }}");
        assert_returned(&[(&body, &["a", "end()"])]);
    }
}

#[test]
fn a_return_inside_an_expression_is_found() {
    for expression in [
        "val s = d ?: return@run a",
        "val s = if (c) d else return@run a",
        "s = d ?: return@run a",
        "s += d ?: return@run a",
        "call(return@run a)",
        "call(1, d ?: return@run a)",
        "call(name = d ?: return@run a)",
        "(d ?: return@run a).call()",
        "(d ?: return@run a).name",
        "d[return@run a]",
        "throw d ?: return@run a",
        "if (d ?: return@run a) { }",
        "while (d ?: return@run a) { }",
        "do { } while (d ?: return@run a)",
        "for (i in d ?: return@run a) { }",
        "when (d ?: return@run a) { else -> 1 }",
        "when (c) { d ?: return@run a -> 1 }",
        "when { d ?: return@run a -> 1 }",
        "when (c) { in d ?: return@run a -> 1 }",
        "when (c) { is D if d ?: return@run a -> 1; else -> 2 }",
        "val s = \"${d ?: return@run a}\"",
        "val s = c && d ?: return@run a",
        "val s = !(d ?: return@run a)",
        "val s = (d ?: return@run a) as String",
        "val s = (d ?: return@run a) is String",
        "val (p, q) = d ?: return@run a",
        "val s by d ?: return@run a",
    ] {
        let body = format!("run {{ {expression}; end() }}");
        assert_returned(&[(&body, &["a", "end()"])]);
    }
}

#[test]
fn a_return_inside_the_last_expression_follows_it() {
    assert_returned(&[
        ("run { d ?: return@run a }", &["d ?: return@run a", "a"]),
        (
            "run { call(d ?: return@run a) }",
            &["call(d ?: return@run a)", "a"],
        ),
        ("run { if (d ?: return@run a) x else y }", &["a", "x", "y"]),
        (
            "run { when (d ?: return@run a) { 1 -> x; else -> y } }",
            &["a", "x", "y"],
        ),
        (
            "run { when (c) { d ?: return@run a -> x; else -> y } }",
            &["a", "x", "y"],
        ),
        (
            "run { when (c) { is D if d ?: return@run a -> x; else -> y } }",
            &["a", "x", "y"],
        ),
    ]);
}

#[test]
fn a_return_in_the_value_of_a_return_is_one_more() {
    assert_returned(&[(
        "run { return@run d ?: return@run a }",
        &["d ?: return@run a", "a"],
    )]);
}
