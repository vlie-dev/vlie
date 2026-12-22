// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers for lowering hand-built green trees that no source file can
//! produce: an expression whose operator token is absent.

use rowan::GreenNodeBuilder;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::TestDb;

use super::LoweringCtx;
use crate::{Expr, FunctionLoc, ItemLoc};

pub(crate) fn raw(kind: SyntaxKind) -> rowan::SyntaxKind {
    rowan::SyntaxKind(kind as u16)
}

/// A node of `kind` whose children are `operands` literal expressions of
/// `literal` kind, and which carries no operator token.
pub(crate) fn operator_less(kind: SyntaxKind, literal: SyntaxKind, operands: usize) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(kind));
    for _ in 0..operands {
        builder.start_node(raw(literal));
        builder.token(raw(SyntaxKind::INT_LITERAL), "1");
        builder.finish_node();
    }
    builder.finish_node();
    SyntaxNode::new_root(builder.finish())
}

pub(crate) fn with_ctx(check: impl for<'db> FnOnce(&mut LoweringCtx<'db>)) {
    let mut db = TestDb::new();
    let (_, file) = db.add_java("class A { void f() {} }");
    let func = FunctionLoc::of_member(&*db, file, ItemLoc::top_level(0), 0);
    let mut ctx = LoweringCtx::new(&*db, func);
    check(&mut ctx);
}

/// The expression lowers to one `Missing` mapped to `node`, with no operand
/// lowered into the arena and no default operator substituted.
pub(crate) fn assert_lowers_to_lone_missing(
    ctx: &mut LoweringCtx<'_>,
    node: &SyntaxNode,
    lower: for<'a> fn(&mut LoweringCtx<'a>, &SyntaxNode) -> crate::ExprId<'a>,
) {
    let id = lower(ctx, node);
    assert!(matches!(ctx.exprs[id], Expr::Missing), "{:?}", node.kind());
    assert_eq!(ctx.exprs.len(), 1, "{:?} left an operand", node.kind());
    let ptr = ctx.source_map.expr_map_back[id]
        .as_ref()
        .expect("Missing carries a CstPtr");
    assert_eq!(ptr.kind, node.kind());
    assert_eq!(ptr.range, node.text_range());
    assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&id));
}
