// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench::bench::api_change::text::{Added, TextChange, edit, matching_lines};

const CHANGE: TextChange<'_> = TextChange {
    old_name: "run",
    new_name: "execute",
    added: Some(Added {
        java_parameter: "boolean urgent",
        kotlin_parameter: "urgent: Boolean",
        argument: "false",
    }),
};

#[test]
fn declarations_calls_and_references_change_by_their_shape() {
    for (kotlin, before, after) in [
        (false, "int run() {", "int execute(boolean urgent) {"),
        (
            false,
            "List<A> run(int a) {",
            "List<A> execute(int a, boolean urgent) {",
        ),
        (false, "return run(1);", "return execute(1, false);"),
        (false, "x -> run(x)", "x -> execute(x, false)"),
        (false, "a.run(\")\");", "a.execute(\")\", false);"),
        (false, "{@link A#run(int)}", "{@link A#execute(int)}"),
        (
            false,
            "a.run(b.run(1));",
            "a.execute(b.execute(1, false), false);",
        ),
        (false, "f(A::run);", "f(A::execute);"),
        (
            true,
            "override fun run(a: Int)",
            "override fun execute(a: Int, urgent: Boolean)",
        ),
        (true, "= a.run()", "= a.execute(false)"),
    ] {
        assert_eq!(
            edit(before, kotlin, &CHANGE).as_deref(),
            Some(after),
            "{before}"
        );
    }
}

#[test]
fn a_change_that_keeps_the_parameters_only_renames() {
    let change = TextChange {
        added: None,
        ..CHANGE
    };
    assert_eq!(
        edit("int run() { return a.run(b::run); }", false, &change).as_deref(),
        Some("int execute() { return a.execute(b::execute); }")
    );
}

#[test]
fn another_word_is_no_match() {
    assert_eq!(edit("rerun(); runner(); run2();", false, &CHANGE), None);
    assert_eq!(matching_lines("rerun\na.run()\nrun\n", "run").count(), 2);
}

/// `a > run()` compares and `new run()` constructs, so neither is a
/// declaration that gains a parameter, unlike a generic return type.
#[test]
fn a_comparison_and_a_construction_are_calls() {
    for (before, after) in [
        ("if (x > run()) {}", "if (x > execute(false)) {}"),
        ("x = a >> run();", "x = a >> execute(false);"),
        ("a < b && c > run()", "a < b && c > execute(false)"),
        ("a<b&&c> run()", "a<b&&c> execute(false)"),
        ("new run(1)", "new execute(1, false)"),
        (
            "Map<K, List<V>> run()",
            "Map<K, List<V>> execute(boolean urgent)",
        ),
        (
            "public <T> T run(T a)",
            "public <T> T execute(T a, boolean urgent)",
        ),
        ("int[] run()", "int[] execute(boolean urgent)"),
    ] {
        assert_eq!(
            edit(before, false, &CHANGE).as_deref(),
            Some(after),
            "{before}"
        );
    }
}

#[test]
fn a_kotlin_declaration_keeps_its_type_parameters_and_receiver() {
    for (before, after) in [
        (
            "fun <T: Any> run(a: T)",
            "fun <T: Any> execute(a: T, urgent: Boolean)",
        ),
        ("fun List<*>.run()", "fun List<*>.execute(urgent: Boolean)"),
        (
            "fun <T: List<*>> T.run()",
            "fun <T: List<*>> T.execute(urgent: Boolean)",
        ),
        (
            "fun f(a: List<*>) = a.run()",
            "fun f(a: List<*>) = a.execute(false)",
        ),
        ("a < b && c > run()", "a < b && c > execute(false)"),
        (
            "fun <T> run(a: T)",
            "fun <T> execute(a: T, urgent: Boolean)",
        ),
        ("fun String.run()", "fun String.execute(urgent: Boolean)"),
        (
            "fun List<A>?.run()",
            "fun List<A>?.execute(urgent: Boolean)",
        ),
        (
            "fun <T> List<T>.run()",
            "fun <T> List<T>.execute(urgent: Boolean)",
        ),
        (
            "fun a.b.Type.run()",
            "fun a.b.Type.execute(urgent: Boolean)",
        ),
        ("fun f() = a.run()", "fun f() = a.execute(false)"),
        ("refun.run()", "refun.execute(false)"),
        ("a > run()", "a > execute(false)"),
        (
            "fun f() = listOf<T>().run()",
            "fun f() = listOf<T>().execute(false)",
        ),
    ] {
        assert_eq!(
            edit(before, true, &CHANGE).as_deref(),
            Some(after),
            "{before}"
        );
    }
}

#[test]
fn a_parenthesis_inside_a_literal_does_not_close_the_arguments() {
    for (before, after) in [
        ("run(')');", "execute(')', false);"),
        ("run(\"\\\")\");", "execute(\"\\\")\", false);"),
        ("run((a), (b));", "execute((a), (b), false);"),
        ("run(  );", "execute(  false);"),
        // Nothing closes the list, so only the name changes.
        ("run(a", "execute(a"),
        ("run (a)", "execute (a)"),
        ("run", "execute"),
    ] {
        assert_eq!(
            edit(before, false, &CHANGE).as_deref(),
            Some(after),
            "{before:?}"
        );
    }
}

#[test]
fn a_dollar_or_an_underscore_is_part_of_a_word() {
    for text in ["$run()", "run$()", "_run()", "run_()", "érun()"] {
        assert_eq!(edit(text, false, &CHANGE), None, "{text}");
        assert_eq!(matching_lines(text, "run").count(), 0, "{text}");
    }
    assert_eq!(matching_lines("rerun run", "run").count(), 1);
}
