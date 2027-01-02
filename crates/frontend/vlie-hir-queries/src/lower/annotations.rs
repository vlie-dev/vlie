// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation element-value lowering across both Java and Kotlin.

pub use vlie_hir_lower_java::lower_on_java;
pub use vlie_hir_lower_kotlin::lower_on_kotlin;
pub use vlie_hir_model::lower::annotations::*;

use vlie_parse_queries::SyntaxNode;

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
        values
            .extend(vlie_hir_lower_kotlin::lower_kotlin::driver::run_annotation_args(ctx, kt_args));
    }
    if !java_exprs.is_empty() {
        values
            .extend(vlie_hir_lower_java::lower_java::driver::run_annotation_exprs(ctx, java_exprs));
    }
    values
}
