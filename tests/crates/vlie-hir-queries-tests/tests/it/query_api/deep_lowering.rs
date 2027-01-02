// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for left-associative operator spines and deep synthetic
//! CST lowering on a default-sized stack (`REQ-9889`).

use vlie_parse_queries::SyntaxNode;
use vlie_runtime::depth;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{
    left_chain, outer_binary_with_operator_less_lhs, right_chain, with_ctx,
};
use vlie_hir_model::lower::LoweringCtx;
use vlie_hir_queries::{BinaryOp, Expr, ExprId, Literal, LiteralKind};

type Lower = for<'a> fn(&mut LoweringCtx<'a>, &SyntaxNode) -> ExprId<'a>;

/// Operand counts either side of the recursion limit (`MAX_DEPTH = 2_000`),
/// and one well past it.
const OPERANDS: [usize; 3] = [2_000, 2_001, 5_000];

#[test]
fn long_java_left_associative_chain_lowers_in_full() {
    for operands in OPERANDS {
        let node = left_chain(SyntaxKind::BINARY_EXPR, SyntaxKind::LITERAL_EXPR, operands);
        check_chain(&node, operands, lower_java_body_expression);
    }
}

#[test]
fn long_kotlin_left_associative_chain_lowers_in_full() {
    for operands in OPERANDS {
        let node = left_chain(
            SyntaxKind::KT_BINARY_EXPR,
            SyntaxKind::KT_LITERAL_EXPR,
            operands,
        );
        check_chain(&node, operands, lower_kotlin_body_expression);
    }
}

/// A right-nested chain lowers on an explicit heap stack, so chains at and
/// well past `MAX_DEPTH` lower in full on a 2 MiB default-size stack with
/// zero lowering diagnostics and no `Expr::Missing` (`REQ-9889`).
#[test]
fn long_right_nested_chain_lowers_in_full_on_default_stack() {
    let cases: [(SyntaxKind, SyntaxKind, Lower); 2] = [
        (
            SyntaxKind::BINARY_EXPR,
            SyntaxKind::LITERAL_EXPR,
            lower_java_body_expression,
        ),
        (
            SyntaxKind::KT_BINARY_EXPR,
            SyntaxKind::KT_LITERAL_EXPR,
            lower_kotlin_body_expression,
        ),
    ];
    let limit = depth::MAX_DEPTH as usize;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            for (binary, literal, lower) in cases {
                for operands in [limit, limit + 1, limit * 2] {
                    let node = right_chain(binary, literal, operands);
                    with_ctx(|ctx| {
                        lower(ctx, &node);
                        assert!(
                            ctx.source_map.diagnostics.is_empty(),
                            "{operands} operands: {:?}",
                            ctx.source_map.diagnostics
                        );
                        assert!(
                            !ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)),
                            "{operands} operands: unexpected Missing"
                        );
                        // Java enters through a method block, which adds one expression.
                        let wrapper = usize::from(binary == SyntaxKind::BINARY_EXPR);
                        assert_eq!(ctx.exprs.len(), 2 * operands - 1 + wrapper);
                    });
                }
            }
        })
        .expect("spawn the lowering thread")
        .join()
        .expect("the lowering completed");
}

/// `node` lowers to a left-leaning `BinaryOp` spine of `operands - 1` nodes
/// over `operands` literals, allocated in source order, each mapped to its
/// syntax node, with no `Missing` and no lowering diagnostic.
fn check_chain(node: &SyntaxNode, operands: usize, lower: Lower) {
    with_ctx(|ctx| {
        let root = lower(ctx, node);
        assert!(ctx.source_map.diagnostics.is_empty(), "{operands} operands");
        assert!(
            !ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)),
            "{operands} operands"
        );
        let wrapper = usize::from(node.kind() == SyntaxKind::BINARY_EXPR);
        assert_eq!(ctx.exprs.len(), 2 * operands - 1 + wrapper);
        let mut spine = Vec::new();
        let mut cur = root;
        while let Expr::BinaryOp { lhs, rhs, op } = &ctx.exprs[cur] {
            assert_eq!(*op, BinaryOp::Add);
            assert!(matches!(ctx.exprs[*rhs], Expr::Literal(_)));
            spine.push(cur);
            cur = *lhs;
        }
        assert_eq!(spine.len(), operands - 1);
        assert!(matches!(
            ctx.exprs[cur],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        // Left to right: the innermost operand first, then each right
        // operand before the node that joins it.
        let mut order = vec![cur];
        for &id in spine.iter().rev() {
            let Expr::BinaryOp { rhs, .. } = ctx.exprs[id] else {
                unreachable!("the spine holds binary nodes");
            };
            order.extend([rhs, id]);
        }
        assert!(order.windows(2).all(|w| w[0] < w[1]), "allocation order");
        // Each node keeps its own source pointer.
        let mut syntax = Some(node.clone());
        for &id in &spine {
            let link = syntax.take().expect("a syntax node per binary node");
            let ptr = ctx.source_map.expr_map_back[id]
                .as_ref()
                .expect("a binary node carries a CstPtr");
            assert_eq!(ptr.range, link.text_range());
            assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&id));
            syntax = link.first_child();
        }
    });
}

/// An interior spine link without a recognized operator ends the spine and
/// lowers as an ordinary operand to `Expr::Missing`, without leaking its
/// own operands into the arena, while the enclosing binary expression keeps
/// its operator, right operand, and source pointers.
#[test]
fn interior_operator_less_spine_node_lowers_to_missing_operand() {
    let cases: [(SyntaxKind, SyntaxKind, Lower); 2] = [
        (
            SyntaxKind::BINARY_EXPR,
            SyntaxKind::LITERAL_EXPR,
            lower_java_body_expression,
        ),
        (
            SyntaxKind::KT_BINARY_EXPR,
            SyntaxKind::KT_LITERAL_EXPR,
            lower_kotlin_body_expression,
        ),
    ];
    for (binary, literal, lower) in cases {
        let outer = outer_binary_with_operator_less_lhs(binary, literal);
        let inner = outer.first_child().expect("inner operator-less binary");
        with_ctx(|ctx| {
            let root = lower(ctx, &outer);
            assert!(ctx.source_map.diagnostics.is_empty(), "{binary:?}");
            assert_eq!(
                ctx.exprs.len(),
                3 + usize::from(binary == SyntaxKind::BINARY_EXPR),
                "{binary:?} should allocate only inner Missing, outer rhs, outer BinaryOp, and the Java block wrapper"
            );
            let Expr::BinaryOp { lhs, rhs, op } = ctx.exprs[root] else {
                panic!("{binary:?} outer did not lower to BinaryOp");
            };
            assert_eq!(op, BinaryOp::Add);
            assert!(matches!(ctx.exprs[lhs], Expr::Missing), "{binary:?}");
            assert!(
                matches!(
                    ctx.exprs[rhs],
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(3)
                    })
                ),
                "{binary:?}"
            );
            let inner_ptr = ctx.source_map.expr_map_back[lhs]
                .as_ref()
                .expect("inner Missing carries a CstPtr");
            assert_eq!(inner_ptr.range, inner.text_range());
            assert_eq!(ctx.source_map.expr_map.get(inner_ptr), Some(&lhs));
            let outer_ptr = ctx.source_map.expr_map_back[root]
                .as_ref()
                .expect("outer BinaryOp carries a CstPtr");
            assert_eq!(outer_ptr.range, outer.text_range());
            assert_eq!(ctx.source_map.expr_map.get(outer_ptr), Some(&root));
        });
    }
}

/// Build a Java block containing a synthetic `WHILE_STMT` chain nested
/// `depth` levels deep ending in `return 42;`.
fn synthetic_java_nested_while(depth: usize) -> SyntaxNode {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::VlieLang;
    let mut b = GreenNodeBuilder::new();
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::BLOCK));
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
    for _ in 0..depth {
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::WHILE_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::WHILE_KW), "while");
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
        b.token(VlieLang::kind_to_raw(SyntaxKind::BOOL_LITERAL), "true");
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
    }
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::RETURN_STMT));
    b.token(VlieLang::kind_to_raw(SyntaxKind::RETURN_KW), "return");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
    b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
    b.finish_node();
    b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
    b.finish_node();
    for _ in 0..depth {
        b.finish_node();
    }
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    SyntaxNode::new_root(b.finish())
}

/// Build a synthetic Kotlin `KT_WHILE_STMT` chain nested `depth` levels
/// deep ending in `42`.
fn synthetic_kotlin_nested_while(depth: usize) -> SyntaxNode {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::VlieLang;
    let mut b = GreenNodeBuilder::new();
    for _ in 0..depth {
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_WHILE_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::KT_WHILE_KW), "while");
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LITERAL_EXPR));
        b.token(VlieLang::kind_to_raw(SyntaxKind::KT_TRUE_KW), "true");
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
    }
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
    b.finish_node();
    for _ in 0..depth {
        b.finish_node();
    }
    SyntaxNode::new_root(b.finish())
}

/// Build a Java block containing a synthetic `IF_STMT` whose condition is
/// `o instanceof R(R(...(int leaf)...))` nested `depth` levels deep and
/// whose then-branch is `return leaf;`.
fn synthetic_java_nested_record_pattern_if(depth: usize) -> SyntaxNode {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::VlieLang;
    let mut b = GreenNodeBuilder::new();
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::BLOCK));
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::IF_STMT));
    b.token(VlieLang::kind_to_raw(SyntaxKind::IF_KW), "if");
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::INSTANCEOF_EXPR));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_EXPR));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
    b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "o");
    b.finish_node();
    b.finish_node();
    b.token(
        VlieLang::kind_to_raw(SyntaxKind::INSTANCEOF_KW),
        "instanceof",
    );
    for _ in 0..depth {
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::RECORD_PATTERN));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::CLASS_TYPE));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "R");
        b.finish_node();
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
    }
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::TYPE_PATTERN));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::PRIMITIVE_TYPE));
    b.token(VlieLang::kind_to_raw(SyntaxKind::INT_KW), "int");
    b.finish_node();
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME));
    b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "leaf");
    b.finish_node();
    b.finish_node();
    for _ in 0..depth {
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        b.finish_node();
    }
    b.finish_node(); // INSTANCEOF_EXPR
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::RETURN_STMT));
    b.token(VlieLang::kind_to_raw(SyntaxKind::RETURN_KW), "return");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_EXPR));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
    b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "leaf");
    b.finish_node();
    b.finish_node();
    b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
    b.finish_node(); // RETURN_STMT
    b.finish_node(); // IF_STMT
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    SyntaxNode::new_root(b.finish())
}

/// Build a Java block containing a colon `SWITCH_STMT` with `cases`
/// non-empty groups.
fn synthetic_java_colon_switch(cases: usize) -> SyntaxNode {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::VlieLang;
    let mut b = GreenNodeBuilder::new();
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::BLOCK));
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::SWITCH_STMT));
    b.token(VlieLang::kind_to_raw(SyntaxKind::SWITCH_KW), "switch");
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_EXPR));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
    b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::SWITCH_BODY));
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
    for i in 0..cases {
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::SWITCH_CASE));
        b.token(VlieLang::kind_to_raw(SyntaxKind::CASE_KW), "case");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
        b.token(
            VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL),
            &i.to_string(),
        );
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::COLON), ":");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::EMPTY_STMT));
        b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
        b.finish_node();
        b.finish_node();
    }
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node();
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    SyntaxNode::new_root(b.finish())
}

/// Build a synthetic Java `BLOCK` with a local variable carrying `depth`
/// nested `@A(@A(...(42)...))` annotations.
fn synthetic_java_nested_annotation_local(depth: usize) -> SyntaxNode {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::VlieLang;
    let mut b = GreenNodeBuilder::new();
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::BLOCK));
    b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::LOCAL_VAR_DECL));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::MODIFIER_LIST));
    for _ in 0..depth {
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::ANNOTATION));
        b.token(VlieLang::kind_to_raw(SyntaxKind::AT), "@");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME_REF));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "A");
        b.finish_node();
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::ANNOTATION_ELEM));
    }
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::LITERAL_EXPR));
    b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
    b.finish_node();
    for _ in 0..depth {
        b.finish_node(); // ANNOTATION_ELEM
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        b.finish_node(); // ANNOTATION
    }
    b.finish_node(); // MODIFIER_LIST
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::PRIMITIVE_TYPE));
    b.token(VlieLang::kind_to_raw(SyntaxKind::INT_KW), "int");
    b.finish_node();
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::DECLARATOR));
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::NAME));
    b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "v");
    b.finish_node();
    b.finish_node();
    b.token(VlieLang::kind_to_raw(SyntaxKind::SEMICOLON), ";");
    b.finish_node(); // LOCAL_VAR_DECL
    b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // BLOCK
    SyntaxNode::new_root(b.finish())
}

/// Build a synthetic Kotlin `KT_BLOCK` containing nested annotated local
/// properties whose annotation values are themselves `KT_BLOCK`s nested
/// `depth` levels deep.
fn synthetic_kotlin_nested_annotation_blocks(depth: usize) -> SyntaxNode {
    use rowan::GreenNodeBuilder;
    use vlie_parse_queries::VlieLang;
    let mut b = GreenNodeBuilder::new();
    for _ in 0..depth {
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_BLOCK));
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_BRACE), "{");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_PROPERTY_DECL));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_MODIFIER_LIST));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_ANNOTATION));
        b.token(VlieLang::kind_to_raw(SyntaxKind::AT), "@");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_ANNOTATION_ENTRY));
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_NAME_REF));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "A");
        b.finish_node();
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_VALUE_ARG_LIST));
        b.token(VlieLang::kind_to_raw(SyntaxKind::L_PAREN), "(");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_VALUE_ARG));
    }
    b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(VlieLang::kind_to_raw(SyntaxKind::INT_LITERAL), "42");
    b.finish_node();
    for _ in 0..depth {
        b.finish_node(); // KT_VALUE_ARG
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_PAREN), ")");
        b.finish_node(); // KT_VALUE_ARG_LIST
        b.finish_node(); // KT_ANNOTATION_ENTRY
        b.finish_node(); // KT_ANNOTATION
        b.finish_node(); // KT_MODIFIER_LIST
        b.token(VlieLang::kind_to_raw(SyntaxKind::KT_VAL_KW), "val");
        b.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_NAME));
        b.token(VlieLang::kind_to_raw(SyntaxKind::IDENT), "v");
        b.finish_node();
        b.finish_node(); // KT_PROPERTY_DECL
        b.token(VlieLang::kind_to_raw(SyntaxKind::R_BRACE), "}");
        b.finish_node(); // KT_BLOCK
    }
    SyntaxNode::new_root(b.finish())
}

/// Embed a synthetic expression in the Kotlin member lowerer's expression body.
fn lower_kotlin_body_expression<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let stub = rowan::GreenNode::new(
        crate::synthetic_lowering::raw(SyntaxKind::EXPRESSION_BODY_STUB),
        [rowan::NodeOrToken::Node(node.green().to_owned())],
    );
    let declaration = SyntaxNode::new_root(rowan::GreenNode::new(
        crate::synthetic_lowering::raw(SyntaxKind::KT_FUN_DECL),
        [rowan::NodeOrToken::Node(stub)],
    ));
    vlie_hir_lower_kotlin::lower_kotlin_member(ctx, &declaration, true, None, || None)
        .1
        .expect("expression body")
}

/// Embed the synthetic block directly in a member declaration.
fn lower_kotlin_body_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let declaration = SyntaxNode::new_root(rowan::GreenNode::new(
        crate::synthetic_lowering::raw(SyntaxKind::KT_FUN_DECL),
        [rowan::NodeOrToken::Node(node.green().to_owned())],
    ));
    vlie_hir_lower_kotlin::lower_kotlin_member(ctx, &declaration, false, None, || None)
        .1
        .expect("block body")
}

/// Embed a synthetic expression in a Java statement in a method block.
fn lower_java_body_expression<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let statement = rowan::GreenNode::new(
        crate::synthetic_lowering::raw(SyntaxKind::EXPR_STMT),
        [rowan::NodeOrToken::Node(node.green().to_owned())],
    );
    let block = SyntaxNode::new_root(rowan::GreenNode::new(
        crate::synthetic_lowering::raw(SyntaxKind::BLOCK),
        [rowan::NodeOrToken::Node(statement)],
    ));
    let before = ctx.stmts.len();
    let expr = lower_java_single_statement(ctx, &block);
    assert_eq!(ctx.stmts.len(), before + 1);
    expr
}

/// Wrap a synthetic block in the declaration consumed by the Java lowerer.
fn lower_java_method_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let green = rowan::GreenNode::new(
        crate::synthetic_lowering::raw(SyntaxKind::METHOD_DECL),
        [rowan::NodeOrToken::Node(node.green().to_owned())],
    );
    let declaration = SyntaxNode::new_root(green);
    vlie_hir_lower_java::lower_java::lower_function_body(ctx, &declaration).expect("method body")
}

/// Lower the synthetic block through the Java driver's production entry and
/// return its sole statement's expression for the shape assertions below.
fn lower_java_single_statement<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let block = lower_java_method_block(ctx, node);
    let Expr::Block { stmts, .. } = &ctx.exprs[block] else {
        panic!("expected a lowered Java block");
    };
    assert_eq!(stmts.len(), 1);
    let vlie_hir_queries::Stmt::Expr(expr) = ctx.stmts[stmts[0]] else {
        panic!("expected a lowered Java statement expression");
    };
    expr
}

/// Deep synthetic CSTs past `MAX_DEPTH` for statements, record patterns
/// with introduced bindings, colon switches, and nested annotation values
/// lower in full on a 2 MiB default-size stack (`REQ-9889`).
#[test]
fn deep_synthetic_statements_patterns_annotations_and_switch_lower_on_default_stack() {
    let deep = depth::MAX_DEPTH as usize + 200;
    let kt_ann_depth = 500usize;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            // 1. Java nested statements past MAX_DEPTH.
            let java_while = synthetic_java_nested_while(deep);
            with_ctx(|ctx| {
                let root = lower_java_single_statement(ctx, &java_while);
                assert!(ctx.source_map.diagnostics.is_empty());
                assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                let mut count = 0usize;
                let mut cur = root;
                while let Expr::Loop { body, .. } = ctx.exprs[cur] {
                    count += 1;
                    let Expr::Block {
                        ref stmts, tail, ..
                    } = ctx.exprs[body]
                    else {
                        panic!("expected Expr::Block inside while loop");
                    };
                    cur = tail
                        .or_else(|| {
                            stmts.iter().rev().find_map(|&s| match ctx.stmts[s] {
                                vlie_hir_queries::Stmt::Expr(e) => Some(e),
                                _ => None,
                            })
                        })
                        .expect("while body expression");
                }
                assert_eq!(count, deep);
                assert!(matches!(
                    ctx.exprs[cur],
                    Expr::Return { value: Some(_), .. }
                ));
            });

            // 2. Kotlin nested statements past MAX_DEPTH.
            let kt_while = synthetic_kotlin_nested_while(deep);
            with_ctx(|ctx| {
                let root = lower_kotlin_body_expression(ctx, &kt_while);
                assert!(ctx.source_map.diagnostics.is_empty());
                assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                let mut count = 0usize;
                let mut cur = root;
                while let Expr::Loop { body, .. } = ctx.exprs[cur] {
                    count += 1;
                    let Expr::Block {
                        ref stmts, tail, ..
                    } = ctx.exprs[body]
                    else {
                        panic!("expected Expr::Block inside while loop");
                    };
                    cur = tail
                        .or_else(|| {
                            stmts.iter().rev().find_map(|&s| match ctx.stmts[s] {
                                vlie_hir_queries::Stmt::Expr(e) => Some(e),
                                _ => None,
                            })
                        })
                        .expect("while body expression");
                }
                assert_eq!(count, deep);
                assert!(matches!(
                    ctx.exprs[cur],
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(42)
                    })
                ));
            });

            // 3. Java nested record pattern past MAX_DEPTH with introduced binding.
            let java_pat_if = synthetic_java_nested_record_pattern_if(deep);
            with_ctx(|ctx| {
                let root = lower_java_single_statement(ctx, &java_pat_if);
                assert!(ctx.source_map.diagnostics.is_empty());
                assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                let Expr::If {
                    condition,
                    then_branch,
                    ..
                } = ctx.exprs[root]
                else {
                    panic!("expected Expr::If");
                };
                let Expr::TypeCheck {
                    pattern: Some(mut pat),
                    ..
                } = ctx.exprs[condition]
                else {
                    panic!("expected Expr::TypeCheck with pattern");
                };
                let mut pat_depth = 0usize;
                while let vlie_hir_queries::Pat::Destructure { ref fields, .. } = ctx.pats[pat] {
                    pat_depth += 1;
                    pat = fields[0];
                }
                assert_eq!(pat_depth, deep);
                let leaf_binding = match ctx.pats[pat] {
                    vlie_hir_queries::Pat::TypeTest {
                        binding: Some(b), ..
                    }
                    | vlie_hir_queries::Pat::Bind { binding: b, .. } => b,
                    ref other => panic!("expected leaf pattern binding, got {other:?}"),
                };
                assert_eq!(ctx.bindings[leaf_binding].name, "leaf");
                // `return leaf;` in the `then` branch must preserve the `leaf` reference.
                let Expr::Return {
                    value: Some(ret_val),
                    ..
                } = ctx.exprs[then_branch]
                else {
                    panic!("expected Expr::Return in if then_branch");
                };
                assert!(matches!(
                    &ctx.exprs[ret_val],
                    Expr::Path(p) if p.segments.last().is_some_and(|s| s.as_str() == "leaf")
                ));
            });

            // 4. Java colon switch with MAX_DEPTH + 200 cases (driver/switch.rs regression).
            let java_switch = synthetic_java_colon_switch(deep);
            with_ctx(|ctx| {
                let root = lower_java_single_statement(ctx, &java_switch);
                assert!(ctx.source_map.diagnostics.is_empty());
                assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                let Expr::Match { ref arms, .. } = ctx.exprs[root] else {
                    panic!("expected Expr::Match");
                };
                assert_eq!(arms.len(), deep);
            });

            // 5. Java nested annotations on local var past MAX_DEPTH.
            let java_ann = synthetic_java_nested_annotation_local(deep);
            with_ctx(|ctx| {
                let _ = lower_java_method_block(ctx, &java_ann);
                assert!(ctx.source_map.diagnostics.is_empty());
                assert_eq!(ctx.annotation_values.len(), 1);
                assert!(matches!(
                    ctx.exprs[ctx.annotation_values[0]],
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(42)
                    })
                ));
            });

            // 6. Kotlin nested annotation-block reentry (3,500 CST nodes deep).
            let kt_ann = synthetic_kotlin_nested_annotation_blocks(kt_ann_depth);
            with_ctx(|ctx| {
                let _ = lower_kotlin_body_block(ctx, &kt_ann);
                assert!(ctx.source_map.diagnostics.is_empty());
                assert!(!ctx.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)));
                assert_eq!(ctx.annotation_values.len(), kt_ann_depth);
            });
        })
        .expect("spawn deep synthetic lowering thread")
        .join()
        .expect("deep synthetic lowering completed without stack overflow");
}
