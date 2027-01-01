// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation element-value lowering across both Java and Kotlin.

pub use vlie_hir_def::lower::annotations::*;
pub use vlie_hir_lower_java::lower_on_java;
pub use vlie_hir_lower_kotlin::lower_on_kotlin;

use vlie_parser::SyntaxNode;

use super::LoweringCtx;
use crate::{Expr, ExprId, Stmt};

/// Lower the element values of `annotations` and the element values
/// `defaults` holds, a Java annotation interface element's default after its
/// `default`, into one block of expression statements (ADR-0766), or `None`
/// when they give no value.
pub(super) fn lower_annotation_values<'db>(
    ctx: &mut LoweringCtx<'db>,
    annotations: &[SyntaxNode],
    defaults: &[SyntaxNode],
) -> Option<ExprId<'db>> {
    let values = lower_values(ctx, annotations, defaults);
    if values.is_empty() {
        return None;
    }
    let stmts = values
        .into_iter()
        .map(|value| ctx.alloc_stmt(Stmt::Expr(value), None))
        .collect();
    Some(ctx.alloc_expr(
        Expr::Block {
            stmts,
            tail: None,
            label: None,
        },
        None,
    ))
}

fn lower_values<'db>(
    ctx: &mut LoweringCtx<'db>,
    annotations: &[SyntaxNode],
    defaults: &[SyntaxNode],
) -> Vec<ExprId<'db>> {
    let kt_args = collect_kotlin_args(annotations);
    let java_exprs = collect_java_exprs(annotations, defaults);
    let mut values = Vec::with_capacity(kt_args.len() + java_exprs.len());
    if !kt_args.is_empty() {
        values.extend(
            vlie_hir_lower_kotlin::lower_kotlin::driver::run_annotation_args(ctx, kt_args),
        );
    }
    if !java_exprs.is_empty() {
        values.extend(
            vlie_hir_lower_java::lower_java::driver::run_annotation_exprs(ctx, java_exprs),
        );
    }
    values
}

#[cfg(test)]
mod tests {
    use rowan::GreenNodeBuilder;
    use vlie_parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind;

    use super::{collect_java_exprs, lower_annotation_values};
    use crate::lower::test_support::{raw, with_ctx};
    use crate::{Expr, Stmt};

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
}
