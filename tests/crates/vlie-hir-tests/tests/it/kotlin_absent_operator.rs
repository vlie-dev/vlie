// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin expressions whose operator token is absent lower to
//! `Expr::Missing`, and an absent `for` parameter to a pointered
//! `Pat::Missing`.

use vlie_syntax_kind::SyntaxKind;

use vlie_hir_lower_kotlin::lower_kotlin::expr::lower_expr;
use vlie_hir_lower_kotlin::lower_kotlin::driver::run_stmt_or_expr as lower_stmt_or_expr;
use vlie_hir_model::Pat;
use crate::synthetic_lowering::{assert_lowers_to_lone_missing, operator_less, with_ctx};

#[test]
fn expression_without_an_operator_lowers_to_missing() {
    for (kind, operands) in [
        (SyntaxKind::KT_BINARY_EXPR, 2),
        (SyntaxKind::KT_UNARY_EXPR, 1),
        (SyntaxKind::KT_POSTFIX_EXPR, 1),
        (SyntaxKind::KT_IN_EXPR, 2),
    ] {
        let node = operator_less(kind, SyntaxKind::KT_LITERAL_EXPR, operands);
        with_ctx(|ctx| assert_lowers_to_lone_missing(ctx, &node, lower_expr));
    }
}

/// A `for` whose parameter is absent binds a `Pat::Missing` mapped to the
/// loop's node, in the pattern map back only.
#[test]
fn for_without_a_parameter_binds_a_pointered_missing_pattern() {
    let node = operator_less(SyntaxKind::KT_FOR_STMT, SyntaxKind::KT_LITERAL_EXPR, 1);
    with_ctx(|ctx| {
        lower_stmt_or_expr(ctx, &node);
        let (id, _) = ctx
            .pats
            .iter()
            .find(|(_, p)| matches!(p, Pat::Missing))
            .expect("the absent loop parameter lowers to Pat::Missing");
        let ptr = ctx.source_map.pat_map_back[id]
            .as_ref()
            .expect("Pat::Missing carries a CstPtr");
        assert_eq!(ptr.kind, SyntaxKind::KT_FOR_STMT);
        assert_eq!(ctx.source_map.pat_map.get(ptr), None);
    });
}
