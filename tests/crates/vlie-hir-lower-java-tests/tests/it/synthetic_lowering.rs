// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers for lowering hand-built green trees: an expression whose
//! operator token is absent, which no source file can produce, and operator
//! chains of any length or nesting.

use rowan::{GreenNode, GreenNodeBuilder, NodeOrToken};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use vlie_hir_model::lower::LoweringCtx;
use vlie_hir_model::{Expr, ExprId, FunctionLoc, ItemLoc, Stmt};

pub fn raw(kind: SyntaxKind) -> rowan::SyntaxKind {
    rowan::SyntaxKind(kind as u16)
}

/// A node of `kind` whose children are `operands` literal expressions of
/// `literal` kind, and which carries no operator token.
pub fn operator_less(kind: SyntaxKind, literal: SyntaxKind, operands: usize) -> SyntaxNode {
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

pub fn with_ctx(check: impl for<'db> FnOnce(&mut LoweringCtx<'db>)) {
    let mut db = TestDb::new();
    let (_, file) = db.add_java("class A { void f() {} }");
    let func = FunctionLoc::of_member(&*db, file, ItemLoc::top_level(0), 0);
    let mut ctx = LoweringCtx::new(&*db, func);
    check(&mut ctx);
}

/// Lower one synthetic statement through the ordinary method body entry.
/// The enclosing method and block add no text, so the statement's original
/// recovery ranges stay at the same offsets.
pub fn lower_statement<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let block = GreenNode::new(
        raw(SyntaxKind::BLOCK),
        [NodeOrToken::Node(node.green().to_owned())],
    );
    let method = SyntaxNode::new_root(GreenNode::new(
        raw(SyntaxKind::METHOD_DECL),
        [NodeOrToken::Node(block)],
    ));
    vlie_hir_lower_java::lower_function_body(ctx, &method).expect("synthetic method body")
}

/// The expression of a synthetic method body's sole expression statement.
pub fn lower_statement_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let root = lower_statement(ctx, node);
    let Expr::Block { stmts, .. } = &ctx.exprs[root] else {
        panic!("synthetic method block");
    };
    let [stmt] = stmts.as_ref() else {
        panic!("one synthetic statement");
    };
    let Stmt::Expr(expr) = ctx.stmts[*stmt] else {
        panic!("expression statement");
    };
    expr
}

/// Lower a hand-built expression in a method's expression statement. The
/// enclosing statement adds no source text, preserving the original ranges.
pub fn lower_expression<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let statement = SyntaxNode::new_root(GreenNode::new(
        raw(SyntaxKind::EXPR_STMT),
        [NodeOrToken::Node(node.green().to_owned())],
    ));
    lower_statement_expr(ctx, &statement)
}
