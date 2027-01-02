// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{direct_visit, offset_of, parse_root, raw, run_check, run_on_root, slice};

const CHECK: &str = "JEmptyIfBody";

#[test]
fn empty_if_body_reports_exact_semicolon_range() {
    for source in [
        "class A { void m(boolean a) { if (a); } }",
        "class A { void m(boolean a) { if (a)   ; } }",
    ] {
        let diags = run_check(
            source,
            CHECK,
            DiagnosticKind::EmptyIfBody,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), ";", "{source}");
        assert_eq!(diags[0].range.start(), offset_of(source, ";"), "{source}");
    }
}

#[test]
fn else_if_with_empty_body_and_nested_if_report_inner_semicolon() {
    for source in [
        "class A { void m(boolean a, boolean b) { if (a) {} else if (b); } }",
        "class A { void m(boolean a, boolean b) { if (a) if (b); } }",
    ] {
        let diags = run_check(
            source,
            CHECK,
            DiagnosticKind::EmptyIfBody,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range), ";", "{source}");
        assert_eq!(diags[0].range.start(), offset_of(source, ";"), "{source}");
    }
}

#[test]
fn else_clauses_blocks_labels_and_loops_are_not_flagged() {
    for source in [
        "class A { void m(boolean a) { if (a); else ; } }",
        "class A { void m(boolean a) { if (a); else {} } }",
        "class A { void m(boolean a, boolean b) { if (a) {} else if (b); else {} } }",
        "class A { void m(boolean a, boolean b) { if (a) if (b); else {} } }",
        "class A { void m(boolean a) { if (a) { ; } } }",
        "class A { void m(boolean a) { if (a) L: ; } }",
        "class A { void m(boolean a) { while (a); } }",
        "class A { void m() { for (;;); } }",
        "class A { void m(boolean a) { do ; while (a); } }",
    ] {
        let diags = run_check(
            source,
            CHECK,
            DiagnosticKind::EmptyIfBody,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }
}

#[test]
fn recovered_if_without_then_branch_and_synthetic_empty_without_semicolon_are_ignored() {
    let parsed_missing = "class A { void m(boolean a) { if (a) } }";
    let diags = run_check(
        parsed_missing,
        CHECK,
        DiagnosticKind::EmptyIfBody,
        TargetVersions::default(),
    );
    assert!(diags.is_empty(), "{diags:?}");

    let mut no_then = GreenNodeBuilder::new();
    no_then.start_node(raw(SyntaxKind::IF_STMT));
    no_then.token(raw(SyntaxKind::IF_KW), "if");
    no_then.token(raw(SyntaxKind::L_PAREN), "(");
    no_then.start_node(raw(SyntaxKind::NAME_EXPR));
    no_then.token(raw(SyntaxKind::IDENT), "a");
    no_then.finish_node();
    no_then.token(raw(SyntaxKind::R_PAREN), ")");
    no_then.finish_node();
    let no_then_root = SyntaxNode::new_root(no_then.finish());
    assert!(
        run_on_root(
            &no_then_root,
            CHECK,
            DiagnosticKind::EmptyIfBody,
            TargetVersions::default(),
        )
        .is_empty()
    );

    let mut no_semi = GreenNodeBuilder::new();
    no_semi.start_node(raw(SyntaxKind::IF_STMT));
    no_semi.token(raw(SyntaxKind::IF_KW), "if");
    no_semi.token(raw(SyntaxKind::L_PAREN), "(");
    no_semi.start_node(raw(SyntaxKind::NAME_EXPR));
    no_semi.token(raw(SyntaxKind::IDENT), "a");
    no_semi.finish_node();
    no_semi.token(raw(SyntaxKind::R_PAREN), ")");
    no_semi.start_node(raw(SyntaxKind::EMPTY_STMT));
    no_semi.token(raw(SyntaxKind::WHITESPACE), " ");
    no_semi.finish_node();
    no_semi.finish_node();
    let no_semi_root = SyntaxNode::new_root(no_semi.finish());
    assert!(
        run_on_root(
            &no_semi_root,
            CHECK,
            DiagnosticKind::EmptyIfBody,
            TargetVersions::default(),
        )
        .is_empty()
    );
}

#[test]
fn direct_visit_on_unrelated_kinds_is_noop() {
    let source = "class A { void m(boolean a) { while (a); if (a); } }";
    let root = parse_root(source);
    for kind in [
        SyntaxKind::WHILE_STMT,
        SyntaxKind::EMPTY_STMT,
        SyntaxKind::BLOCK,
    ] {
        let node = root
            .descendants()
            .find(|n| n.kind() == kind)
            .expect("node kind present");
        let diags = direct_visit(&node, &root, CHECK, DiagnosticKind::EmptyIfBody);
        assert!(diags.is_empty(), "{kind:?}: {diags:?}");
    }
}
