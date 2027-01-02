// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_core::TargetVersions;
use vlie_diagnostics::{DiagnosticKind, JavacStage};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, direct_visit, offset_of, parse_root, preview_at, raw, run_check, run_on_root, slice,
};

const DECL_CHECK: &str = "TypeDeclInStatementPosition";
const VOID_CHECK: &str = "VoidNotAllowedHere";

#[test]
fn local_variable_declarations_rejected_in_all_six_control_flow_statement_bodies() {
    for (source, expected_span, reported_needle) in [
        (
            "class A { void m(boolean c) { if (c) int x = 1; } }",
            "int x = 1;",
            "x = 1",
        ),
        (
            "class A { void m(boolean c) { if (c) {} else int x = 1; } }",
            "int x = 1;",
            "x = 1",
        ),
        (
            "class A { void m(boolean c) { while (c) int x = 1; } }",
            "int x = 1;",
            "x = 1",
        ),
        (
            "class A { void m(boolean c) { do int x = 1; while (c); } }",
            "int x = 1;",
            "x = 1",
        ),
        (
            "class A { void m() { for (int i = 0; i < 1; i++) int x = 1; } }",
            "int x = 1;",
            "x = 1",
        ),
        (
            "class A { void m(int[] xs) { for (int i : xs) int x = i; } }",
            "int x = i;",
            "x = i",
        ),
        (
            "class A { void m() { L: int x = 1; } }",
            "int x = 1;",
            "x = 1",
        ),
    ] {
        let diags = run_check(
            source,
            DECL_CHECK,
            DiagnosticKind::JVariableNotAllowed,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(
            slice(source, diags[0].range).trim(),
            expected_span,
            "{source}"
        );
        assert_eq!(
            diags[0].reported_at(),
            offset_of(source, reported_needle),
            "{source}"
        );
    }
}

#[test]
fn local_variable_without_type_and_bodyless_for_header_are_suppressed() {
    for source in [
        "class A { void m(boolean c) { if (c) @A; } }",
        "class A { void m() { for (int i = 0; ; ) } }",
        "class A { void m() { for (int i = 0; ;",
    ] {
        let diags = run_check(
            source,
            DECL_CHECK,
            DiagnosticKind::JVariableNotAllowed,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{source}: {diags:?}");
    }

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::IF_STMT));
    builder.token(raw(SyntaxKind::IF_KW), "if");
    builder.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    builder.start_node(raw(SyntaxKind::ERROR));
    builder.token(raw(SyntaxKind::AT), "@");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    assert!(
        run_on_root(
            &root,
            DECL_CHECK,
            DiagnosticKind::JVariableNotAllowed,
            TargetVersions::default(),
        )
        .is_empty()
    );
}

#[test]
fn local_variable_reported_position_handles_multi_declarator_and_missing_name_fallbacks() {
    let multi = "class A { void m(boolean c) { if (c) int a = 1, b = 2; } }";
    let diags = run_check(
        multi,
        DECL_CHECK,
        DiagnosticKind::JVariableNotAllowed,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(multi, diags[0].range).trim(), "int a = 1, b = 2;");
    assert_eq!(diags[0].reported_at(), offset_of(multi, "a = 1"));

    let mut missing_name = GreenNodeBuilder::new();
    missing_name.start_node(raw(SyntaxKind::IF_STMT));
    missing_name.token(raw(SyntaxKind::IF_KW), "if");
    missing_name.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    missing_name.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    missing_name.token(raw(SyntaxKind::INT_KW), "int");
    missing_name.finish_node();
    missing_name.token(raw(SyntaxKind::WHITESPACE), " ");
    missing_name.start_node(raw(SyntaxKind::DECLARATOR));
    missing_name.token(raw(SyntaxKind::EQ), "=");
    missing_name.token(raw(SyntaxKind::INT_LITERAL), "1");
    missing_name.finish_node();
    missing_name.token(raw(SyntaxKind::SEMICOLON), ";");
    missing_name.finish_node();
    missing_name.finish_node();
    let missing_name_root = SyntaxNode::new_root(missing_name.finish());
    let text = missing_name_root.text().to_string();
    let diags = run_on_root(
        &missing_name_root,
        DECL_CHECK,
        DiagnosticKind::JVariableNotAllowed,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].reported_at(), offset_of(&text, "="));

    let mut missing_decl_then_tok = GreenNodeBuilder::new();
    missing_decl_then_tok.start_node(raw(SyntaxKind::SOURCE_FILE));
    missing_decl_then_tok.start_node(raw(SyntaxKind::IF_STMT));
    missing_decl_then_tok.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    missing_decl_then_tok.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    missing_decl_then_tok.token(raw(SyntaxKind::INT_KW), "int");
    missing_decl_then_tok.finish_node();
    missing_decl_then_tok.finish_node();
    missing_decl_then_tok.finish_node();
    missing_decl_then_tok.token(raw(SyntaxKind::WHITESPACE), " ");
    missing_decl_then_tok.token(raw(SyntaxKind::SEMICOLON), ";");
    missing_decl_then_tok.finish_node();
    let tok_root = SyntaxNode::new_root(missing_decl_then_tok.finish());
    let tok_text = tok_root.text().to_string();
    let diags = run_on_root(
        &tok_root,
        DECL_CHECK,
        DiagnosticKind::JVariableNotAllowed,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].reported_at(), offset_of(&tok_text, ";"));

    let mut missing_decl_eof = GreenNodeBuilder::new();
    missing_decl_eof.start_node(raw(SyntaxKind::IF_STMT));
    missing_decl_eof.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    missing_decl_eof.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    missing_decl_eof.token(raw(SyntaxKind::INT_KW), "int");
    missing_decl_eof.finish_node();
    missing_decl_eof.finish_node();
    missing_decl_eof.token(raw(SyntaxKind::WHITESPACE), " ");
    missing_decl_eof.finish_node();
    let eof_root = SyntaxNode::new_root(missing_decl_eof.finish());
    let diags = run_on_root(
        &eof_root,
        DECL_CHECK,
        DiagnosticKind::JVariableNotAllowed,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].reported_at(), eof_root.text_range().end());
}

#[test]
fn type_declarations_rejected_under_all_six_control_flow_parents() {
    let parents = [
        ("if (c) ", ""),
        ("while (c) ", ""),
        ("do ", " while (c);"),
        ("for (;;) ", ""),
        ("for (int i : xs) ", ""),
        ("L: ", ""),
    ];
    let decls = [
        ("class B {}", "class B"),
        ("interface I {}", "interface I"),
        ("enum E {}", "enum E"),
        ("record R() {}", "record R"),
    ];
    for (prefix, suffix) in parents {
        for (decl, keyword_needle) in decls {
            let source =
                format!("class A {{ void m(boolean c, int[] xs) {{ {prefix}{decl}{suffix} }} }}");
            let diags = run_check(
                &source,
                DECL_CHECK,
                DiagnosticKind::JStatementNotExpected,
                at_release(21),
            );
            assert_eq!(diags.len(), 1, "{source}: {diags:?}");
            assert_eq!(slice(&source, diags[0].range).trim(), decl, "{source}");
            assert_eq!(
                diags[0].reported_at(),
                offset_of(&source, keyword_needle),
                "{source}"
            );
        }
    }
}

#[test]
fn enum_and_record_statement_position_checks_respect_feature_gates() {
    let enum_src = "class A { void m(boolean c) { if (c) enum E {} } }";
    for (target, expected) in [
        (at_release(14), 0),
        (preview_at(15, false), 0),
        (preview_at(15, true), 1),
        (at_release(16), 1),
    ] {
        let diags = run_check(
            enum_src,
            DECL_CHECK,
            DiagnosticKind::JStatementNotExpected,
            target,
        );
        assert_eq!(diags.len(), expected, "enum at {target:?}: {diags:?}");
    }

    let record_src = "class A { void m(boolean c) { if (c) record R() {} } }";
    for (target, expected) in [
        (at_release(13), 0),
        (preview_at(15, false), 0),
        (preview_at(15, true), 1),
        (at_release(16), 1),
    ] {
        let diags = run_check(
            record_src,
            DECL_CHECK,
            DiagnosticKind::JStatementNotExpected,
            target,
        );
        assert_eq!(diags.len(), expected, "record at {target:?}: {diags:?}");
    }
}

#[test]
fn type_declaration_reported_at_uses_keyword_or_falls_back_to_node_start() {
    let modified = "class A { void m(boolean c) { if (c) final class B {} } }";
    let diags = run_check(
        modified,
        DECL_CHECK,
        DiagnosticKind::JStatementNotExpected,
        at_release(21),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(modified, diags[0].range).trim(), "final class B {}");
    assert_eq!(diags[0].reported_at(), offset_of(modified, "class B"));

    let mut no_kw = GreenNodeBuilder::new();
    no_kw.start_node(raw(SyntaxKind::IF_STMT));
    no_kw.token(raw(SyntaxKind::IF_KW), "if");
    no_kw.start_node(raw(SyntaxKind::CLASS_DECL));
    no_kw.start_node(raw(SyntaxKind::NAME));
    no_kw.token(raw(SyntaxKind::IDENT), "B");
    no_kw.finish_node();
    no_kw.finish_node();
    no_kw.finish_node();
    let root = SyntaxNode::new_root(no_kw.finish());
    let diags = run_on_root(
        &root,
        DECL_CHECK,
        DiagnosticKind::JStatementNotExpected,
        at_release(21),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].reported_at(), diags[0].range.start());
}

#[test]
fn void_not_allowed_covers_all_invalid_positions_and_stages() {
    for source in [
        "class A { Object m() { return (void) null; } }",
        "class A { void m(void x) {} }",
        "record R(void x) {}",
        "class A { boolean m(Object o) { return o instanceof void y; } }",
    ] {
        let diags = run_check(
            source,
            VOID_CHECK,
            DiagnosticKind::JVoidNotAllowedHere,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{source}: {diags:?}");
        assert_eq!(slice(source, diags[0].range).trim(), "void", "{source}");
        assert_eq!(
            diags[0].javac_stage(),
            Some(JavacStage::Attribution),
            "{source}"
        );
    }

    for parent_kind in [SyntaxKind::LOCAL_VAR_DECL, SyntaxKind::FIELD_DECL] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(parent_kind));
        builder.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
        builder.token(raw(SyntaxKind::VOID_KW), "void");
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let text = root.text().to_string();
        let diags = run_on_root(
            &root,
            VOID_CHECK,
            DiagnosticKind::JVoidNotAllowedHere,
            TargetVersions::default(),
        );
        assert_eq!(diags.len(), 1, "{parent_kind:?}: {diags:?}");
        assert_eq!(slice(&text, diags[0].range), "void");
        assert_eq!(diags[0].javac_stage(), Some(JavacStage::Attribution));
    }

    for valid in [
        "class A { void m() {} }",
        "class A { Object c = void.class; int x = 1; }",
    ] {
        let diags = run_check(
            valid,
            VOID_CHECK,
            DiagnosticKind::JVoidNotAllowedHere,
            TargetVersions::default(),
        );
        assert!(diags.is_empty(), "{valid}: {diags:?}");
    }
}

#[test]
fn void_array_reports_syntax_stage_at_void_bracket_and_falls_back_when_bracket_missing() {
    let plain_array = "class A { void m(void[] x) {} }";
    let diags = run_check(
        plain_array,
        VOID_CHECK,
        DiagnosticKind::JVoidNotAllowedHere,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(plain_array, diags[0].range), "[");
    assert_eq!(diags[0].range.start(), offset_of(plain_array, "["));
    assert_eq!(diags[0].javac_stage(), Some(JavacStage::Syntax));

    let annotated = "class A { void m(void @A(int[].class) [] x) {} }";
    let diags = run_check(
        annotated,
        VOID_CHECK,
        DiagnosticKind::JVoidNotAllowedHere,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(annotated, diags[0].range), "[");
    assert_eq!(
        usize::from(diags[0].range.start()),
        annotated.rfind('[').expect("void array bracket")
    );
    assert_eq!(diags[0].javac_stage(), Some(JavacStage::Syntax));

    let mut direct_bracket = GreenNodeBuilder::new();
    direct_bracket.start_node(raw(SyntaxKind::ARRAY_TYPE));
    direct_bracket.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    direct_bracket.token(raw(SyntaxKind::VOID_KW), "void");
    direct_bracket.finish_node();
    direct_bracket.token(raw(SyntaxKind::L_BRACKET), "[");
    direct_bracket.token(raw(SyntaxKind::R_BRACKET), "]");
    direct_bracket.finish_node();
    let direct_root = SyntaxNode::new_root(direct_bracket.finish());
    let direct_text = direct_root.text().to_string();
    let diags = run_on_root(
        &direct_root,
        VOID_CHECK,
        DiagnosticKind::JVoidNotAllowedHere,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(&direct_text, diags[0].range), "[");
    assert_eq!(diags[0].javac_stage(), Some(JavacStage::Syntax));

    let mut no_bracket = GreenNodeBuilder::new();
    no_bracket.start_node(raw(SyntaxKind::ARRAY_TYPE));
    no_bracket.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    no_bracket.token(raw(SyntaxKind::VOID_KW), "void");
    no_bracket.finish_node();
    no_bracket.finish_node();
    let no_bracket_root = SyntaxNode::new_root(no_bracket.finish());
    let no_bracket_text = no_bracket_root.text().to_string();
    let diags = run_on_root(
        &no_bracket_root,
        VOID_CHECK,
        DiagnosticKind::JVoidNotAllowedHere,
        TargetVersions::default(),
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(slice(&no_bracket_text, diags[0].range), "void");
    assert_eq!(diags[0].javac_stage(), Some(JavacStage::Attribution));
}

#[test]
fn statement_checks_direct_visit_ignores_unrelated_kinds() {
    let source = "class A { void m() { int x = 1; } }";
    let root = parse_root(source);
    let block = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::BLOCK)
        .expect("block");
    assert!(
        direct_visit(
            &block,
            &root,
            DECL_CHECK,
            DiagnosticKind::JStatementNotExpected,
        )
        .is_empty()
    );
    assert!(
        direct_visit(
            &block,
            &root,
            VOID_CHECK,
            DiagnosticKind::JVoidNotAllowedHere
        )
        .is_empty()
    );
}
