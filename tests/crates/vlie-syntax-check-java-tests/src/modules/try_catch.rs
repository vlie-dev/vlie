// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    direct_visit, end_of, offset_of, parse_root, raw, run_check, run_on_root, slice,
};

const TRY_CHECK: &str = "TryWithoutCatchFinally";
const RESOURCE_CHECK: &str = "InvalidTryResourceExpression";

#[test]
fn try_without_catch_finally_reports_exact_try_range_and_accepts_valid_clauses() {
    for (source, expected_span) in [
        ("class A { void m() { try {} } }", "try {}"),
        (
            "class A { void m() { try { int x = 1; } } }",
            "try { int x = 1; }",
        ),
    ] {
        let diags = run_check(
            source,
            TRY_CHECK,
            DiagnosticKind::JTryWithoutCatchFinally,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
        assert!(diags[0].range.start() <= offset_of(source, expected_span));
        assert_eq!(diags[0].range.end(), end_of(source, expected_span));
    }

    for valid in [
        "class A { void m() { try {} catch (Exception e) {} finally {} } }",
        "class A { void m() { try {} finally {} } }",
        "class A { void m() { try {} catch (Exception e) {} } }",
        "class A { void m() { try () {} } }",
        "class A { void m() { try (r) {} } }",
        "class A { void m() { try (R r = new R()) {} } }",
    ] {
        let diags = run_check(
            valid,
            TRY_CHECK,
            DiagnosticKind::JTryWithoutCatchFinally,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn try_resource_accepts_declarations_this_and_field_accesses() {
    for resource in [
        "this",
        "A.this",
        "super.r",
        "a.b",
        "this.r",
        "(c ? v : w).wrapper.field",
        "R r = new R()",
        "final var r = open()",
    ] {
        let source = format!("class A {{ void m() {{ try ({resource}) {{}} }} }}");
        let diags = run_check(
            &source,
            RESOURCE_CHECK,
            DiagnosticKind::InvalidTryResourceExpression,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn try_resource_rejects_non_variable_expressions_with_exact_ranges() {
    for (resource, expected_span) in [
        ("(r)", "(r)"),
        ("((r))", "((r))"),
        ("r = s", "r = s"),
        ("a[0]", "a[0]"),
        ("new R()", "new R()"),
        ("open()", "open()"),
    ] {
        let source = format!("class A {{ void m() {{ try ({resource}) {{}} }} }}");
        let diags = run_check(
            &source,
            RESOURCE_CHECK,
            DiagnosticKind::InvalidTryResourceExpression,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(&source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }
}

#[test]
fn try_resource_handles_super_expr_and_error_child_suppression() {
    let mut super_builder = GreenNodeBuilder::new();
    super_builder.start_node(raw(SyntaxKind::RESOURCE_LIST));
    super_builder.token(raw(SyntaxKind::L_PAREN), "(");
    super_builder.start_node(raw(SyntaxKind::SUPER_EXPR));
    super_builder.token(raw(SyntaxKind::SUPER_KW), "super");
    super_builder.finish_node();
    super_builder.token(raw(SyntaxKind::R_PAREN), ")");
    super_builder.finish_node();
    let super_root = SyntaxNode::new_root(super_builder.finish());
    let super_text = super_root.text().to_string();
    let diags = run_on_root(
        &super_root,
        RESOURCE_CHECK,
        DiagnosticKind::InvalidTryResourceExpression,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(&super_text, diags[0].range), "super");

    let eof_super = "class A { void m() { try (super";
    let diags = run_check(
        eof_super,
        RESOURCE_CHECK,
        DiagnosticKind::InvalidTryResourceExpression,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(eof_super, diags[0].range), "super");

    for recovered_error in [
        "class A { void m() { try () {} } }",
        "class A { void m() { try (super) {} } }",
    ] {
        let diags = run_check(
            recovered_error,
            RESOURCE_CHECK,
            DiagnosticKind::InvalidTryResourceExpression,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{recovered_error}: {diags:?}");
    }

    let mut error_builder = GreenNodeBuilder::new();
    error_builder.start_node(raw(SyntaxKind::RESOURCE_LIST));
    error_builder.token(raw(SyntaxKind::L_PAREN), "(");
    error_builder.start_node(raw(SyntaxKind::ERROR));
    error_builder.token(raw(SyntaxKind::QUESTION), "?");
    error_builder.finish_node();
    error_builder.token(raw(SyntaxKind::R_PAREN), ")");
    error_builder.finish_node();
    let error_root = SyntaxNode::new_root(error_builder.finish());
    assert!(
        run_on_root(
            &error_root,
            RESOURCE_CHECK,
            DiagnosticKind::InvalidTryResourceExpression,
            TargetVersions::default(),
        )
        .is_empty()
    );
}

#[test]
fn multiple_resources_in_one_list_report_only_invalid_entries() {
    let source = "class A { void m() { try (r; new R(); s; open()) {} } }";
    let diags = run_check(
        source,
        RESOURCE_CHECK,
        DiagnosticKind::InvalidTryResourceExpression,
        TargetVersions::default(),
    );
    let spans: Vec<&str> = diags
        .iter()
        .map(|d| slice(source, d.range).trim())
        .collect();
    assert_eq!(spans, ["new R()", "open()"], "{diags:?}");

    let mixed = "class A { void m() { try (R a = new R(); this; a[0]; super.r; (s); r = t) {} } }";
    let diags = run_check(
        mixed,
        RESOURCE_CHECK,
        DiagnosticKind::InvalidTryResourceExpression,
        TargetVersions::default(),
    );
    let spans: Vec<&str> = diags.iter().map(|d| slice(mixed, d.range).trim()).collect();
    assert_eq!(spans, ["a[0]", "(s)", "r = t"], "{diags:?}");
}

#[test]
fn try_catch_checks_direct_visit_ignores_unrelated_kinds() {
    let source = "class A { void m() { try (r) {} catch (Exception e) {} finally {} } }";
    let root = parse_root(source);

    for kind in [
        SyntaxKind::BLOCK,
        SyntaxKind::CATCH_CLAUSE,
        SyntaxKind::FINALLY_CLAUSE,
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("node kind present");
        assert!(
            direct_visit(
                &node,
                &root,
                TRY_CHECK,
                DiagnosticKind::JTryWithoutCatchFinally
            )
            .is_empty(),
            "{kind:?}"
        );
    }

    for kind in [SyntaxKind::TRY_STMT, SyntaxKind::BLOCK] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("node kind present");
        assert!(
            direct_visit(
                &node,
                &root,
                RESOURCE_CHECK,
                DiagnosticKind::InvalidTryResourceExpression,
            )
            .is_empty(),
            "{kind:?}"
        );
    }
}
