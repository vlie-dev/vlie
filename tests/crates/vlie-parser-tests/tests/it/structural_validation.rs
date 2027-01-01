// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_syntax::{parser::SyntaxNode, structural::validate_cst};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn strict_check_cst_detects_composite_trivia() {
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(rowan::SyntaxKind(SyntaxKind::CLASS_DECL as u16));
    builder.start_node(rowan::SyntaxKind(SyntaxKind::WHITESPACE as u16));
    builder.token(rowan::SyntaxKind(SyntaxKind::WHITESPACE as u16), " ");
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let violations = validate_cst(&root);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("HIER trivia kind WHITESPACE"));
}
