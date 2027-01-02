// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, file_check, fixture, slices};
use vlie_diagnostics::DiagnosticKind as K;

const CHECK: &str = "PatternRedeclarationCheck";

fn assert_pattern(source: &str, stubs: &[&str], expected: &[(K, &str, &str)]) {
    let (db, file) = fixture(source, stubs);
    let found = file_check(&db, file, CHECK);
    assert_eq!(found.len(), expected.len(), "{source}: {found:?}");
    let texts = slices(source, &found);
    for (index, (kind, at, name)) in expected.iter().enumerate() {
        assert_eq!(found[index].kind, *kind, "{source}");
        assert_eq!(texts[index], *at, "{source}");
        assert_eq!(found[index].args[0], *name, "{source}");
    }
}

#[test]
fn condition_operands_and_paired_outcomes_have_distinct_report_positions() {
    for (expression, expected) in [
        ("a instanceof String s && b instanceof String s", "s"),
        ("!(a instanceof String s) || !(b instanceof String s)", "s"),
        ("a instanceof String s ? b instanceof String s : false", "s"),
        ("a instanceof String s || b instanceof String s", "||"),
        ("!(a instanceof String s) && !(b instanceof String s)", "&&"),
        ("flag ? a instanceof String s : b instanceof String s", "?"),
        ("a instanceof String s ? false : b instanceof String s", "?"),
    ] {
        let source = format!(
            "class C {{ boolean f(Object a, Object b, boolean flag) {{ return {expression}; }} }}"
        );
        assert_pattern(
            &source,
            &[OBJECT, STRING],
            &[(K::DuplicatePatternVariable, expected, "s")],
        );
    }
}

#[test]
fn non_block_branches_and_blocks_classify_redeclarations_differently() {
    for (body, expected) in [
        (
            "if (a instanceof String s) if (b instanceof String s) {}",
            Some(K::DuplicatePatternVariable),
        ),
        (
            "while (a instanceof String s) if (b instanceof String s) return;",
            Some(K::DuplicatePatternVariable),
        ),
        (
            "if (a instanceof String s) { if (b instanceof String s) {} }",
            Some(K::VariableAlreadyDefined),
        ),
        (
            "if (a instanceof String s) {} if (b instanceof String s) {}",
            None,
        ),
        (
            "if (a instanceof String s) {} else if (b instanceof String s) {}",
            None,
        ),
        (
            "if (!(a instanceof String s)) return; int s = 0;",
            Some(K::VariableAlreadyDefined),
        ),
        ("if (!(a instanceof String s)) {} int s = 0;", None),
        ("while (a instanceof String s) {} int s = 0;", None),
    ] {
        let source = format!("class C {{ void f(Object a, Object b) {{ {body} }} }}");
        let expected = expected
            .map(|kind| (kind, "s", "s"))
            .into_iter()
            .collect::<Vec<_>>();
        assert_pattern(&source, &[OBJECT, STRING], &expected);
    }
}

#[test]
fn patterns_with_repeated_record_bindings_report_the_later_name_including_nested_patterns() {
    for pattern in [
        "Pair(String s, String s)",
        "Pair(Pair(String s, Object other), String s)",
    ] {
        let source = format!(
            "record Pair(Object a, Object b) {{}} class C {{ boolean f(Object a) {{ return a instanceof {pattern}; }} }}"
        );
        assert_pattern(
            &source,
            &[OBJECT, STRING],
            &[(K::DuplicatePatternVariable, "s", "s")],
        );
    }
    let source = "record Pair(Object a, Object b) {} class C { boolean f(Object a) { return a instanceof Pair(String _, String _); } }";
    assert_pattern(source, &[OBJECT, STRING], &[]);
}

#[test]
fn case_label_variables_are_visible_in_guards_rule_bodies_and_colon_groups() {
    for (body, expected) in [
        (
            "return switch(a) { case String s when b instanceof String s -> 1; default -> 0; };",
            Some(K::DuplicatePatternVariable),
        ),
        (
            "return switch(a) { case String s -> b instanceof String s ? 1 : 0; default -> 0; };",
            Some(K::DuplicatePatternVariable),
        ),
        (
            "switch(a) { case String s: if (b instanceof String s) return 1; default: return 0; }",
            Some(K::DuplicatePatternVariable),
        ),
        (
            "return switch(a) { case String s -> { int s = 0; yield s; } default -> 0; };",
            Some(K::VariableAlreadyDefined),
        ),
        (
            "return switch(a) { case String s -> 1; case Integer s -> 2; default -> 0; };",
            None,
        ),
    ] {
        let source = format!("class C {{ int f(Object a, Object b) {{ {body} }} }}");
        let integer = "package java.lang; public class Integer {}";
        let expected = expected
            .map(|kind| (kind, "s", "s"))
            .into_iter()
            .collect::<Vec<_>>();
        assert_pattern(&source, &[OBJECT, STRING, integer], &expected);
    }
}

#[test]
fn ordinary_variables_are_left_to_the_semantic_check_and_fields_do_not_redeclare_patterns() {
    let source = "class C { String s; void f(Object a) { int ordinary = 0; int ordinary = 1; if (a instanceof String s) {} } }";
    assert_pattern(source, &[OBJECT, STRING], &[]);
}

#[test]
fn a_pattern_binding_can_use_a_dollar_sign_and_conflicts_with_written_variables() {
    let source = "class C { void f(Object a) { int $value = 0; if (a instanceof String $value) {} } boolean g(Object a, Object b) { return a instanceof String $n && b instanceof String $n; } void h(Object a) { if (a instanceof String $ok) {} if (a instanceof String $ok) {} } }";
    assert_pattern(
        source,
        &[OBJECT, STRING],
        &[
            (K::VariableAlreadyDefined, "$value", "$value"),
            (K::DuplicatePatternVariable, "$n", "$n"),
        ],
    );
}

#[test]
fn enhanced_for_synthetic_binding_names_do_not_conflict_with_written_pattern_names() {
    let source = "class C { void f(Object[] values) { for (Object value : values) { if (value instanceof String $iter) {} } } }";
    assert_pattern(source, &[OBJECT, STRING], &[]);
}

#[test]
fn completing_and_exhaustive_noncompleting_switches_change_flow_introduction() {
    for (completes, expected) in [(true, Some(K::VariableAlreadyDefined)), (false, None)] {
        let action = if completes {
            "case E.A -> {} case E.B -> { return; }"
        } else {
            "case E.A -> { return; } case E.B -> { return; }"
        };
        let source = format!(
            "sealed interface S permits E {{}} enum E implements S {{ A, B }} class C {{ void f(S flag, Object value) {{ if (!(value instanceof String s)) return; else {{ switch(flag) {{ {action} }} }} int s = 0; }} }}"
        );
        let expected = expected
            .map(|kind| (kind, "s", "s"))
            .into_iter()
            .collect::<Vec<_>>();
        assert_pattern(&source, &[OBJECT, STRING], &expected);
    }
}

#[test]
fn colon_switch_group_locals_for_loop_patterns_and_lambda_bodies_report_already_defined() {
    let integer = "package java.lang; public class Integer {}";
    let runnable = "package java.lang; public interface Runnable { void run(); }";
    let stubs = [OBJECT, STRING, integer, runnable];

    for (body, expected) in [
        (
            "switch (a) { case String s: int s = 1; break; default: break; }",
            Some(K::VariableAlreadyDefined),
        ),
        (
            "switch (a) { case Integer i: int s = 1; break; case String s: break; default: break; }",
            Some(K::VariableAlreadyDefined),
        ),
        (
            "for (int i = 0; a instanceof String s; i++) { if (b instanceof String s) {} }",
            Some(K::VariableAlreadyDefined),
        ),
        (
            "for (int i = 0; !(a instanceof String s); ) { return; } int s = 1;",
            Some(K::VariableAlreadyDefined),
        ),
        (
            "if (a instanceof String s) { Runnable r = () -> { if (b instanceof String s) {} }; }",
            Some(K::VariableAlreadyDefined),
        ),
    ] {
        let source = format!("class C {{ void f(Object a, Object b) {{ {body} }} }}");
        let expected = expected
            .map(|k| (k, "s", "s"))
            .into_iter()
            .collect::<Vec<_>>();
        assert_pattern(&source, &stubs, &expected);
    }
}
