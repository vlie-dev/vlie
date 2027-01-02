// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_hir_java::java::version_gates::parenthesized_selector;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn parenthesized_selector_returns_none_on_reversed_parens() {
    // Recovery no longer creates a switch node for the reversed
    // header. Exercise the helper's malformed-tree path directly.
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::SWITCH_STMT));
    builder.token(raw(SyntaxKind::SWITCH_KW), "switch");
    builder.token(raw(SyntaxKind::R_PAREN), ")");
    builder.token(raw(SyntaxKind::L_PAREN), "(");
    builder.finish_node();
    let malformed = SyntaxNode::new_root(builder.finish());
    assert!(parenthesized_selector(&malformed, malformed.text_range()).is_none());

    let (db, file) = vlie_test_mocks::TestDb::single_java(
        "class A { void f(int x) { switch (x) { default: break; } } }",
    );
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let switch = root
        .descendants()
        .find(|n| matches!(n.kind(), SyntaxKind::SWITCH_STMT | SyntaxKind::SWITCH_EXPR))
        .expect("valid switch node");
    let valid = parenthesized_selector(&root, switch.text_range())
        .expect("valid switch should have parenthesized selector");
    let text = file.content(db.db());
    assert_eq!(
        &text[usize::from(valid.start())..usize::from(valid.end())],
        "(x)"
    );
}

#[test]
fn parenthesized_selector_rejects_ranges_outside_root_or_inside_non_switch_nodes() {
    let (db, file) = vlie_test_mocks::TestDb::single_java("class A { int f(int x) { return x; } }");
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    assert!(parenthesized_selector(&root, root.text_range()).is_none());
    let end = root.text_range().end();
    let outside = rowan::TextRange::new(end, end + rowan::TextSize::from(1));
    assert!(parenthesized_selector(&root, outside).is_none());
}

#[test]
fn parenthesized_selector_finds_switch_expressions_and_rejects_partial_or_unclosed_ranges() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::SWITCH_EXPR));
    builder.token(raw(SyntaxKind::SWITCH_KW), "switch");
    builder.token(raw(SyntaxKind::L_PAREN), "(");
    builder.token(raw(SyntaxKind::IDENT), "x");
    builder.finish_node();
    let unclosed = SyntaxNode::new_root(builder.finish());
    assert!(parenthesized_selector(&unclosed, unclosed.text_range()).is_none());

    let (db, file) = vlie_test_mocks::TestDb::single_java(
        "class A { int f(int x) { return switch (x + 1) { default -> 0; }; } }",
    );
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let switch_expr = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::SWITCH_EXPR)
        .expect("switch expression");
    let found = parenthesized_selector(&root, switch_expr.text_range())
        .expect("switch expression selector");
    assert_eq!(
        &file.content(db.db())[usize::from(found.start())..usize::from(found.end())],
        "(x + 1)"
    );
    let partial = rowan::TextRange::new(
        switch_expr.text_range().start(),
        switch_expr.text_range().start() + rowan::TextSize::from(6),
    );
    assert!(parenthesized_selector(&root, partial).is_none());
}
