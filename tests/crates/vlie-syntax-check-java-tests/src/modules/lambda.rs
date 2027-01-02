// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{at_release, direct_visit, parse_root, run_check, slice};

const CHECK: &str = "MixedLambdaParameterTypes";

fn mixed_at(lambda: &str, target: TargetVersions) -> (String, Vec<vlie_diagnostics::Diagnostic>) {
    let source = format!("class A {{ Object f = {lambda}; }}");
    let diags = run_check(
        &source,
        CHECK,
        DiagnosticKind::JMixedLambdaParameterTypes,
        target,
    );
    (source, diags)
}

#[test]
fn array_type_parameters_classify_as_explicit() {
    for valid in ["(int[] a, int b) -> a", "(int[] a, String[] b) -> a"] {
        let (_, diags) = mixed_at(valid, TargetVersions::default());
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    for (lambda, expected_list) in [
        ("(int[] a, b) -> a", "(int[] a, b)"),
        ("(a, int[] b) -> a", "(a, int[] b)"),
        ("(int[] a, var b) -> a", "(int[] a, var b)"),
        ("(var a, int[] b) -> a", "(var a, int[] b)"),
    ] {
        let (source, diags) = mixed_at(lambda, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{lambda}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_list,
            "{lambda}"
        );
    }

    let (_, rel9) = mixed_at("(int[] a, var b) -> a", at_release(9));
    assert!(rel9.is_empty(), "rel9: {rel9:?}");
}

#[test]
fn all_six_ordered_mixed_parameter_style_pairs_report_param_list() {
    for (lambda, expected_list) in [
        ("(a, int b) -> a", "(a, int b)"),
        ("(int a, b) -> a", "(int a, b)"),
        ("(int a, var b) -> a", "(int a, var b)"),
        ("(var a, int b) -> a", "(var a, int b)"),
        ("(a, var b) -> a", "(a, var b)"),
        ("(var a, b) -> a", "(var a, b)"),
    ] {
        let (source, diags) = mixed_at(lambda, at_release(21));
        assert_eq!(diags.len(), 1, "{lambda}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_list,
            "{lambda}"
        );
    }
}

#[test]
fn release_9_and_10_boundary_changes_var_parameter_classification() {
    for (lambda, rel9_expected, rel10_expected) in [
        ("(var x, y) -> x", 1, 1),
        ("(var x, int y) -> x", 0, 1),
        ("(int x, var y) -> x", 0, 1),
        ("(var x, var y) -> x", 0, 0),
    ] {
        let (src9, diags9) = mixed_at(lambda, at_release(9));
        assert_eq!(diags9.len(), rel9_expected, "{lambda} at 9: {diags9:?}");
        if rel9_expected == 1 {
            let list = lambda.split(" ->").next().expect("param list");
            assert_eq!(slice(&src9, diags9[0].range).trim(), list, "{lambda} at 9");
        }

        let (src10, diags10) = mixed_at(lambda, at_release(10));
        assert_eq!(diags10.len(), rel10_expected, "{lambda} at 10: {diags10:?}");
        if rel10_expected == 1 {
            let list = lambda.split(" ->").next().expect("param list");
            assert_eq!(
                slice(&src10, diags10[0].range).trim(),
                list,
                "{lambda} at 10"
            );
        }
    }
}

#[test]
fn parameterized_var_classifies_as_explicit_even_at_modern_releases() {
    let (_, same_explicit) = mixed_at("(var<String> a, String b) -> a", at_release(21));
    assert!(same_explicit.is_empty(), "{same_explicit:?}");

    for (lambda, expected_list) in [
        ("(var<String> a, var b) -> a", "(var<String> a, var b)"),
        ("(var a, var<String> b) -> a", "(var a, var<String> b)"),
        ("(var<String> a, b) -> a", "(var<String> a, b)"),
    ] {
        let (source, diags) = mixed_at(lambda, at_release(21));
        assert_eq!(diags.len(), 1, "{lambda}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_list,
            "{lambda}"
        );
    }

    let (_, rel9) = mixed_at("(var<String> a, var b) -> a", at_release(9));
    assert!(rel9.is_empty(), "rel9: {rel9:?}");
}

#[test]
fn three_or_more_parameters_detect_late_mismatch_and_emit_once() {
    for (lambda, expected_list) in [
        ("(int a, int b, c) -> a", "(int a, int b, c)"),
        ("(int a, b, var c) -> a", "(int a, b, var c)"),
        (
            "(var a, var b, String c, d) -> a",
            "(var a, var b, String c, d)",
        ),
    ] {
        let (source, diags) = mixed_at(lambda, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{lambda}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_list,
            "{lambda}"
        );
    }
}

#[test]
fn single_parameter_zero_parameter_and_annotated_or_final_forms() {
    for valid in [
        "() -> 1",
        "x -> x",
        "(x) -> x",
        "(int x) -> x",
        "(var x) -> x",
        "(@A int a, final String b) -> a",
        "(@A var a, final var b) -> a",
    ] {
        let (_, diags) = mixed_at(valid, TargetVersions::default());
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }

    for (lambda, expected_list) in [
        ("(final int a, var b) -> a", "(final int a, var b)"),
        ("(@A var a, int b) -> a", "(@A var a, int b)"),
        ("(@A int a, b) -> a", "(@A int a, b)"),
    ] {
        let (source, diags) = mixed_at(lambda, TargetVersions::default());
        assert_eq!(diags.len(), 1, "{lambda}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_list,
            "{lambda}"
        );
    }
}

#[test]
fn direct_visit_ignores_unrelated_kinds_and_checks_lambda_with_default_context() {
    let source = "class A { Object f = (var a, int b) -> a; }";
    let root = parse_root(source);

    let class_decl = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class declaration");
    assert!(
        direct_visit(
            &class_decl,
            &root,
            CHECK,
            DiagnosticKind::JMixedLambdaParameterTypes,
        )
        .is_empty()
    );

    let lambda = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::LAMBDA_EXPR)
        .expect("lambda expression");
    let diags = direct_visit(
        &lambda,
        &root,
        CHECK,
        DiagnosticKind::JMixedLambdaParameterTypes,
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(source, diags[0].range).trim(), "(var a, int b)");
}
