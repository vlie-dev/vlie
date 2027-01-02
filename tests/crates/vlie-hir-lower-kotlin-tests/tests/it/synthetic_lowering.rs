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
use vlie_hir_model::{Expr, ExprId, FunctionLoc, ItemLoc};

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
    let (_, file) = db.add_kotlin("fun f() {}");
    let func = FunctionLoc::of_member(&*db, file, ItemLoc::top_level(0), 0);
    let mut ctx = LoweringCtx::new(&*db, func);
    check(&mut ctx);
}

/// Lower an already-built expression under a synthetic function declaration.
/// The stub wrapper adds no text, so recovery-node source ranges are preserved.
pub fn lower_expression_body<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let stub = GreenNode::new(
        raw(SyntaxKind::EXPRESSION_BODY_STUB),
        [NodeOrToken::Node(node.green().to_owned())],
    );
    let declaration = SyntaxNode::new_root(GreenNode::new(
        raw(SyntaxKind::KT_FUN_DECL),
        [NodeOrToken::Node(stub)],
    ));
    vlie_hir_lower_kotlin::lower_kotlin_member(ctx, &declaration, true, None, || None)
        .1
        .expect("expression body")
}

/// Lower a built block as the block body of a synthetic function declaration.
pub fn lower_block_body<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let declaration = SyntaxNode::new_root(GreenNode::new(
        raw(SyntaxKind::KT_FUN_DECL),
        [NodeOrToken::Node(node.green().to_owned())],
    ));
    vlie_hir_lower_kotlin::lower_kotlin_member(ctx, &declaration, false, None, || None)
        .1
        .expect("block body")
}

/// The expression lowers to one `Missing` mapped to `node`, with no operand
/// lowered into the arena and no default operator substituted.
pub fn assert_lowers_to_lone_missing(
    ctx: &mut LoweringCtx<'_>,
    node: &SyntaxNode,
    lower: for<'a> fn(&mut LoweringCtx<'a>, &SyntaxNode) -> ExprId<'a>,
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

/// Parse a minimal Kotlin declaration or expression and find the node under
/// test. Lowering receives a CST directly, without running any body query.
pub fn syntax(src: &str, kind: SyntaxKind) -> SyntaxNode {
    use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin};
    parse_kotlin(src, ParseMode::Full)
        .tree()
        .syntax()
        .descendants()
        .find(|node| node.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {src}"))
}

/// Lower a function declaration in its own empty arena. The test can inspect
/// the complete returned HIR and its source locations.
pub fn with_function(
    src: &str,
    expression_body: bool,
    check: impl for<'db> FnOnce(&vlie_hir_model::BodyWithSourceMap<'db>, &SyntaxNode),
) {
    use vlie_hir_lower_kotlin::lower_kotlin_member;
    let node = syntax(src, SyntaxKind::KT_FUN_DECL);
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(src);
    let func = FunctionLoc::of_member(&*db, file, ItemLoc::top_level(0), 0);
    let mut ctx = LoweringCtx::new(&*db, func);
    let (params, root) = lower_kotlin_member(&mut ctx, &node, expression_body, None, || None);
    let body = ctx.finish(params, root);
    check(&body, &node);
}

/// Lower just the given expression inside a function so that the original
/// CST still records whether the expression's value is used.
pub fn with_expression(
    src: &str,
    check: impl for<'db> FnOnce(&vlie_hir_model::BodyWithSourceMap<'db>, ExprId<'db>),
) {
    with_function(&format!("fun sample() = {src}"), true, |result, _| {
        let root = result.body.body_expr.expect("expression body");
        check(result, root);
    });
}
