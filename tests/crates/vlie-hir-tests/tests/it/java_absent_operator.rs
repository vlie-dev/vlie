// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java expressions whose operator token is absent lower to `Expr::Missing`.

use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{assert_lowers_to_lone_missing, operator_less, with_ctx};
use vlie_hir_lower_java::lower_java::expr::lower_expr;

#[test]
fn expression_without_an_operator_lowers_to_missing() {
    for (kind, operands) in [
        (SyntaxKind::BINARY_EXPR, 2),
        (SyntaxKind::UNARY_EXPR, 1),
        (SyntaxKind::POSTFIX_EXPR, 1),
    ] {
        let node = operator_less(kind, SyntaxKind::LITERAL_EXPR, operands);
        with_ctx(|ctx| assert_lowers_to_lone_missing(ctx, &node, lower_expr));
    }
}
