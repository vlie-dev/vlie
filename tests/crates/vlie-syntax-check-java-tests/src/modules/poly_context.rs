// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind::{self, *};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, parse_root, raw, run_check_all, run_on_root, slice};

const CHECK: &str = "UnexpectedFunctionalExpression";

fn poly_diagnostics(source: &str) -> Vec<vlie_diagnostics::Diagnostic> {
    run_check_all(source, CHECK, UnexpectedLambda, TargetVersions::default())
}

#[test]
fn unary_postfix_binary_and_instanceof_reject_functional_operands() {
    for (source, expected_kind, expected_span) in [
        (
            "class A { boolean m() { return !(() -> true); } }",
            UnexpectedLambda,
            "(() -> true)",
        ),
        (
            "class A { boolean m() { return !(String::new); } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { void m() { Object x = (() -> 1)++; } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { void m() { Object x = (String::new)--; } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { Object m() { return (() -> 1) + 1; } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { Object m() { return 1 + (String::new); } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { boolean m() { return (() -> 1) instanceof Object; } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { boolean m() { return (String::new) instanceof Object; } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
    ] {
        let diags = poly_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }
}

#[test]
fn field_access_and_array_access_distinguish_receiver_from_index() {
    for (source, expected_kind, expected_span) in [
        (
            "class A { Object m() { return (String::new).field; } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { Object m() { return (() -> 1).field; } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { Object m() { return (() -> 1)[0]; } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { Object m() { return (String::new)[0]; } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
    ] {
        let diags = poly_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }

    for valid_index in [
        "class A { Object m(Object[] a) { return a[() -> 1]; } }",
        "class A { Object m(Object[] a) { return a[(String::new)]; } }",
    ] {
        let diags = poly_diagnostics(valid_index);
        assert!(diags.is_empty(), "{valid_index}: {diags:?}");
    }
}

#[test]
fn parenthesized_functional_expression_reports_outermost_paren_range() {
    for (source, expected_kind, expected_span) in [
        (
            "class A { boolean m() { return !(((() -> true))); } }",
            UnexpectedLambda,
            "(((() -> true)))",
        ),
        (
            "class A { Object m() { return (((String::new))).field; } }",
            UnexpectedMethodReference,
            "(((String::new)))",
        ),
    ] {
        let diags = poly_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }
}

#[test]
fn explicit_type_arg_calls_method_ref_and_new_qualifiers_reject_functional_receivers() {
    for (source, expected_kind, expected_span) in [
        (
            "class A { void m() { (() -> {}).<String>run(); } }",
            UnexpectedLambda,
            "(() -> {})",
        ),
        (
            "class A { void m() { (String::new).<String>toString(); } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { Object m() { return (() -> 1)::toString; } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { Object m() { return (String::new)::toString; } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { Object m() { return (() -> 1).new Inner(); } }",
            UnexpectedLambda,
            "(() -> 1)",
        ),
        (
            "class A { Object m() { return (String::new).new Inner(); } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
    ] {
        let diags = poly_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }
}

#[test]
fn switch_selectors_and_for_each_iterables_reject_functional_expressions() {
    for (source, expected_kind, expected_span) in [
        (
            "class A { void m() { switch (() -> 1) {} } }",
            UnexpectedLambda,
            "() -> 1",
        ),
        (
            "class A { int m() { return switch (() -> 1) { default -> 1; }; } }",
            UnexpectedLambda,
            "() -> 1",
        ),
        (
            "class A { void m() { switch (String::new) {} } }",
            UnexpectedMethodReference,
            "String::new",
        ),
        (
            "class A { int m() { return switch ((String::new)) { default -> 1; }; } }",
            UnexpectedMethodReference,
            "(String::new)",
        ),
        (
            "class A { void m() { for (var x : () -> 1) {} } }",
            UnexpectedLambda,
            "() -> 1",
        ),
        (
            "class A { void m() { for (var x : String::new) {} } }",
            UnexpectedMethodReference,
            "String::new",
        ),
    ] {
        let diags = poly_diagnostics(source);
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(diags[0].kind, expected_kind, "{source}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
    }

    let valid_body = "class A { void m(Iterable<Object> xs) { for (var x : xs) take(() -> 1); } }";
    assert!(poly_diagnostics(valid_body).is_empty(), "{valid_body}");

    let mut synthetic_body = GreenNodeBuilder::new();
    synthetic_body.start_node(raw(SyntaxKind::FOR_EACH_STMT));
    synthetic_body.token(raw(SyntaxKind::FOR_KW), "for");
    synthetic_body.token(raw(SyntaxKind::L_PAREN), "(");
    synthetic_body.start_node(raw(SyntaxKind::NAME_EXPR));
    synthetic_body.token(raw(SyntaxKind::IDENT), "xs");
    synthetic_body.finish_node();
    synthetic_body.token(raw(SyntaxKind::R_PAREN), ")");
    synthetic_body.start_node(raw(SyntaxKind::LAMBDA_EXPR));
    synthetic_body.token(raw(SyntaxKind::ARROW), "->");
    synthetic_body.finish_node();
    synthetic_body.finish_node();
    let root = SyntaxNode::new_root(synthetic_body.finish());
    assert!(run_on_root(&root, CHECK, UnexpectedLambda, TargetVersions::default()).is_empty());
}

#[test]
fn valid_poly_contexts_and_unrelated_direct_visits_emit_nothing() {
    for source in [
        "class A { Object m() { return (Runnable) () -> {}; } }",
        "class A { Object m() { return (java.util.function.Supplier<String>) String::new; } }",
        "class A { void m() { f(() -> 1); f(String::new); } }",
        "class A { Object m() { return () -> 1; } }",
        "class A { Object m() { return String::new; } }",
        "class A { Object m(boolean c) { return c ? () -> 1 : () -> 2; } }",
        "class A { Object m(boolean c) { return c ? String::new : String::new; } }",
        "class A { Runnable[] a = { () -> {}, String::new }; }",
        "class A { void m() { Runnable r; r = () -> {}; r = String::new; } }",
        "class A { Object m() { return new Box(() -> 1); } }",
    ] {
        let diags = poly_diagnostics(source);
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }

    let source = "class A { void m() { f(() -> 1); } }";
    let root = parse_root(source);
    for kind in [
        SyntaxKind::CALL_EXPR,
        SyntaxKind::NAME_EXPR,
        SyntaxKind::BLOCK,
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("node kind present");
        let diags = direct_visit(&node, &root, CHECK, DiagnosticKind::UnexpectedLambda);
        assert!(diags.is_empty(), "{kind:?}: {diags:?}");
    }
}
