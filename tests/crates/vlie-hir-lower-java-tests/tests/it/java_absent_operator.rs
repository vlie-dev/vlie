// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java expressions whose operator token is absent lower to `Expr::Missing`.

use vlie_syntax_kind::SyntaxKind;

use crate::common::JavaCase;
use crate::synthetic_lowering::operator_less;
use vlie_hir_lower_java::lower_detached_java_expression;
use vlie_hir_model::Expr;

#[test]
fn expression_without_an_operator_lowers_to_missing() {
    let case = JavaCase::new("class A { void f() {} }");
    for (kind, operands) in [
        (SyntaxKind::BINARY_EXPR, 2),
        (SyntaxKind::UNARY_EXPR, 1),
        (SyntaxKind::POSTFIX_EXPR, 1),
    ] {
        let node = operator_less(kind, SyntaxKind::LITERAL_EXPR, operands);
        let lowered = lower_detached_java_expression(case.db.db(), case.ctx().func, &node);
        let body = &lowered.body;
        let id = body.body.body_expr.expect("recovered expression");
        assert!(matches!(body.body.exprs[id], Expr::Missing), "{kind:?}");
        assert_eq!(body.body.exprs.len(), 1, "{kind:?} left an operand");
        let ptr = body.source_map.expr_map_back[id]
            .as_ref()
            .expect("Missing carries a CstPtr");
        assert_eq!(ptr.kind, node.kind());
        assert_eq!(ptr.range, node.text_range());
        assert_eq!(body.source_map.expr_map.get(ptr), Some(&id));
    }
}
