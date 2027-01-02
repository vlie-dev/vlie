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
