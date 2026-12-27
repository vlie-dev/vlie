// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers for lowering hand-built green trees: an expression whose
//! operator token is absent, which no source file can produce, and operator
//! chains of any length or nesting.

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

/// A left-associative `1 + 1 + ... + 1` of `operands` literals, shaped as the
/// parser produces it: each `binary` node's first child is the chain so far.
pub(crate) fn left_chain(binary: SyntaxKind, literal: SyntaxKind, operands: usize) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    let literal = |builder: &mut GreenNodeBuilder<'_>| {
        builder.start_node(raw(literal));
        builder.token(raw(SyntaxKind::INT_LITERAL), "1");
        builder.finish_node();
    };
    for _ in 1..operands {
        builder.start_node(raw(binary));
    }
    literal(&mut builder);
    for _ in 1..operands {
        builder.token(raw(SyntaxKind::PLUS), "+");
        literal(&mut builder);
        builder.finish_node();
    }
    SyntaxNode::new_root(builder.finish())
}

/// A right-nested `1 + (1 + (... + 1))` of `operands` literals: each
/// `binary` node's second child is the rest of the chain, so every operand
/// nests one level deeper than the one before it.
pub(crate) fn right_chain(binary: SyntaxKind, literal: SyntaxKind, operands: usize) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    let literal = |builder: &mut GreenNodeBuilder<'_>| {
        builder.start_node(raw(literal));
        builder.token(raw(SyntaxKind::INT_LITERAL), "1");
        builder.finish_node();
    };
    for _ in 1..operands {
        builder.start_node(raw(binary));
        literal(&mut builder);
        builder.token(raw(SyntaxKind::PLUS), "+");
    }
    literal(&mut builder);
    for _ in 1..operands {
        builder.finish_node();
    }
    SyntaxNode::new_root(builder.finish())
}

/// An outer `binary` node with a recognized `+` operator whose left child is
/// an operator-less `binary` node carrying two literal children and whose
/// right child is one literal.
pub(crate) fn outer_binary_with_operator_less_lhs(
    binary: SyntaxKind,
    literal: SyntaxKind,
) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    let emit_lit = |builder: &mut GreenNodeBuilder<'_>, text: &str| {
        builder.start_node(raw(literal));
        builder.token(raw(SyntaxKind::INT_LITERAL), text);
        builder.finish_node();
    };
    builder.start_node(raw(binary));
    builder.start_node(raw(binary));
    emit_lit(&mut builder, "1");
    emit_lit(&mut builder, "2");
    builder.finish_node();
    builder.token(raw(SyntaxKind::PLUS), "+");
    emit_lit(&mut builder, "3");
    builder.finish_node();
    SyntaxNode::new_root(builder.finish())
}
