// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_diagnostics::{DiagnosticKind, JavacStage};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, direct_visit, end_of, offset_of, parse_root, raw, run_check, run_check_all,
    run_on_root, slice,
};

const CHECK: &str = "Var";
const ARRAY: DiagnosticKind = DiagnosticKind::JVarWithArrayNotation;
const MULTI: DiagnosticKind = DiagnosticKind::JVarWithMultipleDeclarators;
const NO_INIT: DiagnosticKind = DiagnosticKind::JVarWithoutInitializer;
const SEMI: DiagnosticKind = DiagnosticKind::JExpectedSemicolon;

#[test]
fn java_9_vs_10_release_boundary_gates_all_four_var_diagnostics() {
    for (source, code) in [
        ("class A { void m() { var[] x = null; } }", ARRAY),
        ("class A { void m() { var x[] = null; } }", ARRAY),
        ("class A { Object f = (var x[]) -> x; }", ARRAY),
        (
            "class A { void m(int[][] xs) { for (var x[] : xs) {} } }",
            ARRAY,
        ),
        ("class A { void m() { var x = 1, y = 2; } }", MULTI),
        ("class A { void m() { var x; } }", NO_INIT),
        ("class A { void m() { var x = 1, y = 2 } }", SEMI),
        ("class A { void m() { var x[] = null } }", SEMI),
    ] {
        let below = run_check(source, CHECK, code, at_release(9));
        let at_ten = run_check(source, CHECK, code, at_release(10));
        assert!(below.is_empty(), "Java 9 {source}: {below:?}");
        assert_eq!(at_ten.len(), 1, "Java 10 {source}: {at_ten:?}");
    }
}

#[test]
fn foreach_var_with_brackets_regression_and_valid_foreach() {
    let after_name = "class A { void m(int[][] xs) { for (var x[] : xs) {} } }";
    let root = parse_root(after_name);
    let for_each = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::FOR_EACH_STMT)
        .expect("for-each stmt");
    let diags = run_on_root(&root, CHECK, ARRAY, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, ARRAY);
    assert_eq!(diags[0].range, for_each.text_range());
    assert_eq!(
        slice(after_name, diags[0].range).trim(),
        "for (var x[] : xs) {}"
    );

    let on_type = "class A { void m(int[][] xs) { for (var[] x : xs) {} } }";
    let root = parse_root(on_type);
    let array_type = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ARRAY_TYPE)
        .last()
        .expect("array type");
    let diags = run_on_root(&root, CHECK, ARRAY, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, ARRAY);
    assert_eq!(diags[0].range, array_type.text_range());
    assert_eq!(slice(on_type, diags[0].range).trim(), "var[]");

    let valid = "class A { void m(int[] xs) { for (var x : xs) {} } }";
    assert!(run_check_all(valid, CHECK, ARRAY, at_release(10)).is_empty());
}

#[test]
fn var_array_notation_exact_ranges_and_annotated_bracket_distinctions() {
    let type_brackets = "class A { void m() { var[] x = null; } }";
    let root = parse_root(type_brackets);
    let array_ty = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::ARRAY_TYPE)
        .expect("array type");
    let diags = run_on_root(&root, CHECK, ARRAY, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].range, array_ty.text_range());
    assert_eq!(slice(type_brackets, diags[0].range).trim(), "var[]");

    let lambda_brackets = "class A { Object f = (var x[]) -> x; }";
    let root = parse_root(lambda_brackets);
    let param = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::PARAM)
        .expect("lambda param");
    let diags = run_on_root(&root, CHECK, ARRAY, at_release(11));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].range, param.text_range());
    assert_eq!(slice(lambda_brackets, diags[0].range).trim(), "var x[]");

    let name_brackets = "class A { void m() { var x[] = null; } }";
    let root = parse_root(name_brackets);
    let local_decl = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::LOCAL_VAR_DECL)
        .expect("local var decl");
    let diags = run_on_root(&root, CHECK, ARRAY, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].range, local_decl.text_range());
    assert_eq!(
        slice(name_brackets, diags[0].range).trim(),
        "var x[] = null;"
    );

    for annotated_ok in [
        "class A { Object f = (var @TA [] a) -> a; }",
        "class A { void m() { var @TA [] x = null; } }",
        "class A { void m() { var x @TA [] = null; } }",
        "class A { void m() { var [] x @TA [] = null; } }",
    ] {
        let diags = run_check(annotated_ok, CHECK, ARRAY, at_release(11));
        assert!(diags.is_empty(), "{annotated_ok}: {diags:?}");
    }

    let uninit_annotated = "class A { void m() { var @TA [] x; } }";
    let diags = run_check_all(uninit_annotated, CHECK, NO_INIT, at_release(11));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, NO_INIT);
    assert_eq!(slice(uninit_annotated, diags[0].range).trim(), "x");

    for unannotated_outer in [
        "class A { void m() { var [] @TA [] x = null; } }",
        "class A { void m() { var x [] @TA [] = null; } }",
    ] {
        let diags = run_check(unannotated_outer, CHECK, ARRAY, at_release(11));
        assert_eq!(diags.len(), 1, "{unannotated_outer}: {diags:?}");
    }
}

#[test]
fn multiple_declarators_checked_at_and_three_plus_declarator_behavior() {
    let two = "class A { void m() { var x = 1, y = 2; return; } }";
    let diags = run_check_all(two, CHECK, MULTI, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, MULTI);
    assert_eq!(slice(two, diags[0].range).trim(), "var");
    assert_eq!(diags[0].checked_at(), Some(offset_of(two, "; return")));

    let three_init = "class A { void m() { var x = 1, y = 2, z = 3; } }";
    let diags = run_check_all(three_init, CHECK, MULTI, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, MULTI);
    assert_eq!(slice(three_init, diags[0].range).trim(), "var");
    assert_eq!(diags[0].checked_at(), Some(offset_of(three_init, ", z")));

    let three_uninit = "class A { void m() { var x, y, z; } }";
    let diags = run_check_all(three_uninit, CHECK, MULTI, at_release(10));
    let summary: Vec<_> = diags
        .iter()
        .map(|d| (d.kind, slice(three_uninit, d.range).trim()))
        .collect();
    assert_eq!(
        summary,
        [
            (MULTI, "var"),
            (NO_INIT, "x"),
            (NO_INIT, "y"),
            (NO_INIT, "z"),
        ],
        "{diags:?}"
    );
    assert_eq!(diags[0].checked_at(), Some(offset_of(three_uninit, ", z")));
}

#[test]
fn missing_declarators_around_commas_emit_expected_anchors_and_checked_at() {
    let leading_missing = "class A { void m() { final var , y = 2; } }";
    let diags = run_check_all(leading_missing, CHECK, MULTI, at_release(10));
    let summary: Vec<_> = diags
        .iter()
        .map(|d| (d.kind, slice(leading_missing, d.range).trim()))
        .collect();
    assert_eq!(summary, [(MULTI, "var"), (NO_INIT, ",")], "{diags:?}");
    assert_eq!(diags[0].checked_at(), Some(offset_of(leading_missing, ";")));

    let middle_missing = "class A { void m() { var x = 1, , y = 2; } }";
    let diags = run_check_all(middle_missing, CHECK, MULTI, at_release(10));
    let summary: Vec<_> = diags
        .iter()
        .map(|d| (d.kind, slice(middle_missing, d.range).trim()))
        .collect();
    assert_eq!(summary, [(MULTI, "var"), (NO_INIT, ",")], "{diags:?}");
    assert_eq!(
        diags[0].checked_at(),
        Some(offset_of(middle_missing, ", y"))
    );
    assert_eq!(diags[1].range.start(), offset_of(middle_missing, ", y"));

    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    builder.start_node(raw(SyntaxKind::VAR_TYPE));
    builder.token(raw(SyntaxKind::IDENT), "var");
    builder.finish_node();
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.token(raw(SyntaxKind::COMMA), ",");
    builder.token(raw(SyntaxKind::WHITESPACE), " ");
    builder.start_node(raw(SyntaxKind::DECLARATOR));
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "y");
    builder.finish_node();
    builder.token(raw(SyntaxKind::EQ), "=");
    builder.token(raw(SyntaxKind::INT_LITERAL), "2");
    builder.finish_node();
    builder.token(raw(SyntaxKind::SEMICOLON), ";");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let text = root.text().to_string();
    let diags = run_on_root(&root, CHECK, MULTI, at_release(10));
    let summary: Vec<_> = diags
        .iter()
        .map(|d| (d.kind, slice(&text, d.range).trim()))
        .collect();
    assert_eq!(summary, [(MULTI, "var"), (NO_INIT, ",")], "{diags:?}");
}

#[test]
fn rejects_last_declarator_and_missing_semicolon_edge_cases() {
    let array_no_semi = "class A { void m() { var[] x = null } }";
    let diags = run_check(array_no_semi, CHECK, SEMI, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");
    let pt = end_of(array_no_semi, "null");
    assert_eq!(diags[0].range.start(), pt);
    assert_eq!(diags[0].range.end(), pt);
    assert_eq!(diags[0].javac_stage(), Some(JavacStage::Syntax));

    for no_semi_diagnostic in [
        "class A { void m() { var @TA [] x = null } }",
        "class A { void m() { int[] x = null } }",
        "class A { void m() { for (var x = 1, y = 2; ; ) {} } }",
        "class A { void m() { try (var[] x = open()) {} } }",
        "class A { void m() { var x = 1, y = 2",
    ] {
        let diags = run_check(no_semi_diagnostic, CHECK, SEMI, at_release(10));
        assert!(diags.is_empty(), "{no_semi_diagnostic}: {diags:?}");
    }

    let for_multi = "class A { void m() { for (var x = 1, y = 2; ; ) {} } }";
    let diags = run_check(for_multi, CHECK, MULTI, at_release(10));
    assert_eq!(diags.len(), 1, "{diags:?}");

    let incomplete_init = "class A { void m() { var x = ; } }";
    let diags = run_check_all(incomplete_init, CHECK, NO_INIT, at_release(10));
    assert!(diags.is_empty(), "{incomplete_init}: {diags:?}");

    let eof_decl = {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
        builder.start_node(raw(SyntaxKind::VAR_TYPE));
        builder.token(raw(SyntaxKind::IDENT), "var");
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::DECLARATOR));
        builder.start_node(raw(SyntaxKind::NAME));
        builder.token(raw(SyntaxKind::IDENT), "a");
        builder.finish_node();
        builder.token(raw(SyntaxKind::EQ), "=");
        builder.token(raw(SyntaxKind::INT_LITERAL), "1");
        builder.finish_node();
        builder.token(raw(SyntaxKind::COMMA), ",");
        builder.start_node(raw(SyntaxKind::DECLARATOR));
        builder.start_node(raw(SyntaxKind::NAME));
        builder.token(raw(SyntaxKind::IDENT), "b");
        builder.finish_node();
        builder.token(raw(SyntaxKind::EQ), "=");
        builder.token(raw(SyntaxKind::INT_LITERAL), "2");
        builder.finish_node();
        builder.finish_node();
        SyntaxNode::new_root(builder.finish())
    };
    let diags = run_on_root(&eof_decl, CHECK, SEMI, at_release(10));
    assert!(
        diags.iter().all(|d| d.kind != SEMI),
        "EOF local var must not report missing semicolon: {diags:?}"
    );
}

#[test]
fn direct_visit_on_unrelated_kinds_emits_no_var_diagnostics() {
    let source = "class A { int f; void m(int p) {} }";
    let root = parse_root(source);
    for kind in [
        SyntaxKind::FIELD_DECL,
        SyntaxKind::PARAM,
        SyntaxKind::METHOD_DECL,
    ] {
        let node = root.descendants().find(|n| n.kind() == kind).expect("node");
        assert!(
            direct_visit(&node, &root, CHECK, ARRAY).is_empty(),
            "{kind:?}"
        );
    }
}
