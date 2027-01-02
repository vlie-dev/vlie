// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind::{self, *};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, direct_visit, end_of, offset_of, parse_root, preview_at, raw, run_check,
    run_check_all, run_on_root, slice,
};

const MIXED_CHECK: &str = "MixedSwitchStyles";
const STRUCT_CHECK: &str = "SwitchLabelStructure";

fn structure_all(source: &str, target: TargetVersions) -> Vec<vlie_diagnostics::Diagnostic> {
    run_check_all(source, STRUCT_CHECK, DuplicateDefaultLabel, target)
}

#[test]
fn mixed_switch_styles_handles_both_orders_valid_forms_and_single_emission() {
    for (source, expected_span) in [
        (
            "class A { void m(int n) { switch (n) { case 0 -> {} case 1: break; } } }",
            "case 1: break;",
        ),
        (
            "class A { void m(int n) { switch (n) { case 0: break; case 1 -> {} } } }",
            "case 1 -> {}",
        ),
        (
            concat!(
                "class A { void m(int n) { switch (n) { ",
                "case 0 -> {} case 1: break; case 2: break; } } }"
            ),
            "case 1: break;",
        ),
    ] {
        let diags = run_check(
            source,
            MIXED_CHECK,
            JMixedSwitchStyles,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }

    for valid in [
        "class A { void m(int n) { switch (n) { case 0 -> {} default -> {} } } }",
        "class A { void m(int n) { switch (n) { case 0: break; default: break; } } }",
        "class A { void m(int n) { switch (n) {} } }",
    ] {
        let diags = run_check(
            valid,
            MIXED_CHECK,
            JMixedSwitchStyles,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn empty_switch_expression_reports_switch_keyword_and_ignores_statements() {
    let empty_expr = "class A { int m(int n) { return switch (n) {}; } }";
    let diags = structure_all(empty_expr, TargetVersions::default());
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, EmptySwitchExpression);
    assert_eq!(slice(empty_expr, diags[0].range), "switch");
    assert_eq!(diags[0].range.start(), offset_of(empty_expr, "switch"));
    assert_eq!(diags[0].range.end(), end_of(empty_expr, "switch"));

    for valid in [
        "class A { void m(int n) { switch (n) {} } }",
        "class A { int m(int n) { return switch (n) { default -> 1; }; } }",
    ] {
        let diags = structure_all(valid, TargetVersions::default());
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    let mut no_kw = GreenNodeBuilder::new();
    no_kw.start_node(raw(SyntaxKind::SWITCH_EXPR));
    no_kw.start_node(raw(SyntaxKind::SWITCH_BODY));
    no_kw.token(raw(SyntaxKind::L_BRACE), "{");
    no_kw.token(raw(SyntaxKind::R_BRACE), "}");
    no_kw.finish_node();
    no_kw.finish_node();
    let root = SyntaxNode::new_root(no_kw.finish());
    assert!(
        run_on_root(
            &root,
            STRUCT_CHECK,
            EmptySwitchExpression,
            TargetVersions::default()
        )
        .is_empty()
    );
}

#[test]
fn duplicate_default_label_covers_reversed_case_default_triple_colon_and_version_gate() {
    let reversed =
        "class A { void m(Object o) { switch (o) { default -> {} case null, default -> {} } } }";
    let diags = run_check(
        reversed,
        STRUCT_CHECK,
        DuplicateDefaultLabel,
        at_release(21),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(reversed, diags[0].range), "default");
    assert_eq!(
        usize::from(diags[0].range.start()),
        reversed.rfind("default").expect("second default")
    );

    assert!(
        run_check(
            reversed,
            STRUCT_CHECK,
            DuplicateDefaultLabel,
            at_release(20)
        )
        .is_empty(),
        "case null, default gated below 21"
    );
    assert_eq!(
        run_check(
            reversed,
            STRUCT_CHECK,
            DuplicateDefaultLabel,
            preview_at(20, true),
        )
        .len(),
        1
    );

    let triple =
        "class A { void m(int n) { switch (n) { default -> {} default -> {} default -> {} } } }";
    let diags = run_check(triple, STRUCT_CHECK, DuplicateDefaultLabel, at_release(21));
    assert_eq!(diags.len(), 2, "{diags:?}");
    let first_end = end_of(triple, "default");
    for diag in &diags {
        assert_eq!(slice(triple, diag.range), "default");
        assert!(diag.range.start() > first_end);
    }

    let colon_dup = "class A { void m(int n) { switch (n) { default: break; default: break; } } }";
    let diags = run_check(
        colon_dup,
        STRUCT_CHECK,
        DuplicateDefaultLabel,
        at_release(21),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        usize::from(diags[0].range.start()),
        colon_dup.rfind("default").expect("second colon default")
    );
}

#[test]
fn invalid_case_label_combinations_and_fallthrough_suppression_rules() {
    for (case_clause, expected) in [
        (
            "case 1, String s -> {}",
            &[(InvalidCaseLabelCombination, "String s")][..],
        ),
        (
            "case String _, 1 -> {}",
            &[(InvalidCaseLabelCombination, "1")][..],
        ),
        (
            "case String _, null -> {}",
            &[(InvalidCaseLabelCombination, "null")][..],
        ),
        (
            "case null, String s -> {}",
            &[(InvalidCaseLabelCombination, "String s")][..],
        ),
        (
            "case null, default, 1 -> {}",
            &[(InvalidCaseLabelCombination, "1")][..],
        ),
        (
            "case default, null -> {}",
            &[(InvalidCaseLabelCombination, "null")][..],
        ),
        (
            "case String s, 1 -> {}",
            &[(FallthroughFromPattern, "1")][..],
        ),
        (
            "case String s, Integer i, 1 -> {}",
            &[
                (FallthroughFromPattern, "Integer i"),
                (InvalidCaseLabelCombination, "1"),
            ][..],
        ),
    ] {
        let source = format!("class A {{ void m(Object o) {{ switch (o) {{ {case_clause} }} }} }}");
        let diags = structure_all(&source, at_release(22));
        let actual: Vec<(DiagnosticKind, &str)> = diags
            .iter()
            .map(|d| (d.kind, slice(&source, d.range).trim()))
            .collect();
        assert_eq!(actual, expected, "{source}: {diags:?}");
    }

    for valid in [
        "case String _, Integer _ -> {}",
        "case _, Integer _ -> {}",
        "case null, default -> {}",
        "case 1, 2, 3 -> {}",
    ] {
        let source = format!("class A {{ void m(Object o) {{ switch (o) {{ {valid} }} }} }}");
        let diags = structure_all(&source, at_release(22));
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn fallthrough_from_pattern_handles_record_unnamed_and_later_binding_patterns() {
    for (body, expected_span) in [
        ("case Point(int x, int _), String _ -> {}", "String _"),
        (
            "case Point(int x, int _): case String _: break;",
            "Point(int x, int _)",
        ),
        ("case _, String s -> {}", "String s"),
        ("case String _, Integer i -> {}", "Integer i"),
        (
            "case Integer _ when o instanceof Point(int x, int _): case String _: break;",
            "Integer _",
        ),
    ] {
        let source = format!("class A {{ void m(Object o) {{ switch (o) {{ {body} }} }} }}");
        let diags = run_check(
            &source,
            STRUCT_CHECK,
            FallthroughFromPattern,
            at_release(22),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }

    for valid in [
        "case Point(int _, int _), String _ -> {}",
        "case Point(int _, int _): case String _: break;",
        "case Integer _ when o instanceof Point(int _, int _): case String _: break;",
        "case String s: case Integer i:",
        "case Integer i: break; case String s:",
    ] {
        let source = format!("class A {{ void m(Object o) {{ switch (o) {{ {valid} }} }} }}");
        let diags = run_check(
            &source,
            STRUCT_CHECK,
            FallthroughFromPattern,
            at_release(22),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn error_node_in_case_labels_is_not_classified_as_constant_label() {
    let parsed_recovery = "class A { void m(Object o) { switch (o) { case String _ @ -> {} } } }";
    let root = parse_root(parsed_recovery);
    assert!(
        root.descendants().any(|n| n.kind() == SyntaxKind::ERROR),
        "recovery should produce ERROR node in case"
    );
    let diags = structure_all(parsed_recovery, at_release(22));
    assert!(diags.is_empty(), "{diags:?}");

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::SWITCH_BODY));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    builder.start_node(raw(SyntaxKind::SWITCH_RULE));
    builder.token(raw(SyntaxKind::CASE_KW), "case");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.start_node(raw(SyntaxKind::TYPE_PATTERN));
    builder.start_node(raw(SyntaxKind::CLASS_TYPE));
    builder.token(raw(SyntaxKind::IDENT), "String");
    builder.finish_node();
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "_");
    builder.finish_node();
    builder.finish_node();
    builder.token(raw(SyntaxKind::COMMA), ",");
    builder.start_node(raw(SyntaxKind::ERROR));
    builder.token(raw(SyntaxKind::QUESTION), "?");
    builder.finish_node();
    builder.token(raw(SyntaxKind::ARROW), "->");
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    builder.finish_node();
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    let synth_root = SyntaxNode::new_root(builder.finish());
    let diags = run_on_root(
        &synth_root,
        STRUCT_CHECK,
        InvalidCaseLabelCombination,
        at_release(22),
    );
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn guard_binding_scan_does_not_descend_into_lambda_class_body_or_nested_switch() {
    let cases = [
        (
            concat!(
                "class A { void m(Object o) { switch (o) { ",
                "case Integer _ when ((java.util.function.Predicate<Object>) ",
                "(Object x) -> x instanceof String s).test(o): ",
                "case String _: break; default: break; } } }"
            ),
            SyntaxKind::LAMBDA_EXPR,
        ),
        (
            concat!(
                "class A { void m(Object o) { switch (o) { ",
                "case Integer _ when new Object() { ",
                "boolean f(Object x) { return x instanceof String s; } }.f(o): ",
                "case String _: break; default: break; } } }"
            ),
            SyntaxKind::CLASS_BODY,
        ),
        (
            concat!(
                "class A { void m(Object o) { switch (o) { ",
                "case Integer _ when switch (o) { case String s -> true; default -> false; }: ",
                "case String _: break; default: break; } } }"
            ),
            SyntaxKind::SWITCH_EXPR,
        ),
    ];

    for (source, nested_kind) in cases {
        let root = parse_root(source);
        let first_case = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::SWITCH_CASE)
            .expect("colon switch case");
        assert!(
            first_case.descendants().any(|n| n.kind() == nested_kind),
            "{nested_kind:?} should appear inside guard of `{source}`"
        );
        let diags = run_check(source, STRUCT_CHECK, FallthroughFromPattern, at_release(22));
        assert!(diags.is_empty(), "{nested_kind:?}: {diags:?}");
    }
}

#[test]
fn switch_checks_direct_visit_ignores_unrelated_kinds() {
    let source = "class A { void m(int n) { switch (n) { case 0 -> {} } } }";
    let root = parse_root(source);
    for kind in [SyntaxKind::SWITCH_STMT, SyntaxKind::BLOCK] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("node kind present");
        assert!(
            direct_visit(&node, &root, MIXED_CHECK, JMixedSwitchStyles).is_empty(),
            "{kind:?}"
        );
        assert!(
            direct_visit(&node, &root, STRUCT_CHECK, DuplicateDefaultLabel).is_empty(),
            "{kind:?}"
        );
    }
}
