// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::GreenNodeBuilder;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_hir_model::lower::annotations::collect_java_exprs;
use vlie_hir_queries::lower_annotation_values;
use crate::synthetic_lowering::{raw, with_ctx};
use vlie_hir_model::{Expr, Stmt};

#[test]
fn malformed_java_annotation_keeps_error_node_and_skips_statement_child() {
    // Synthetic CST: `@A(<ERROR>, return 1;)` containing both an `ERROR`
    // child and a `RETURN_STMT` child inside `ANNOTATION_ELEM`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::ANNOTATION_ELEM));
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::COMMA), ",");
    b.finish_node();
    b.start_node(raw(SyntaxKind::RETURN_STMT));
    b.token(raw(SyntaxKind::RETURN_KW), "return");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.finish_node();
    b.finish_node(); // ANNOTATION_ELEM
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // ANNOTATION
    let annotation = SyntaxNode::new_root(b.finish());

    let collected = collect_java_exprs(std::slice::from_ref(&annotation), &[]);
    assert_eq!(
        collected.len(),
        1,
        "must keep ERROR element value and skip RETURN_STMT"
    );
    assert_eq!(collected[0].kind(), SyntaxKind::ERROR);

    with_ctx(|ctx| {
        let block = lower_annotation_values(ctx, std::slice::from_ref(&annotation), &[])
            .expect("ERROR annotation value must lower to a block");
        let Expr::Block { ref stmts, .. } = ctx.exprs[block] else {
            panic!("expected block");
        };
        assert_eq!(stmts.len(), 1);
        let Stmt::Expr(expr) = ctx.stmts[stmts[0]] else {
            panic!("expected expr stmt");
        };
        assert!(matches!(ctx.exprs[expr], Expr::Missing));
        let kind = ctx
            .source_map
            .expr_source(expr)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.kind());
        assert_eq!(kind, Some(SyntaxKind::ERROR));
    });
}
