// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recovered loop, class initialization and member declaration regions.

use crate::synthetic_lowering::{lower_block_body, lower_expression_body, raw, with_ctx};
use rowan::GreenNodeBuilder;
use vlie_hir_lower_kotlin::class_init_parts;
use vlie_hir_lower_kotlin::lower_kotlin::members;
use vlie_hir_model::{Expr, Stmt};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_runtime::depth;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn supertype_initializer_handles_malformed_by_with_args_and_missing_supertype() {
    // Malformed class:
    //   1. `Base(1) by d` (both args and delegate)
    //   2. `(2)` (missing supertype with args)
    //   3. `by <ERROR>` (missing supertype and missing delegate expression with ERROR child)
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_CLASS_DECL));
    b.token(raw(SyntaxKind::KT_CLASS_KW), "class");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "C");
    b.finish_node();
    b.token(raw(SyntaxKind::COLON), ":");
    b.start_node(raw(SyntaxKind::KT_SUPER_TYPE_LIST));
    // Specifier 1: Base(1) by d
    b.start_node(raw(SyntaxKind::KT_DELEGATION_SPECIFIER));
    b.start_node(raw(SyntaxKind::KT_USER_TYPE));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Base");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG));
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.token(raw(SyntaxKind::IDENT), "by");
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "d");
    b.finish_node();
    b.finish_node();
    b.finish_node();
    // Specifier 2: (2) with no supertype
    b.start_node(raw(SyntaxKind::KT_DELEGATION_SPECIFIER));
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG));
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "2");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    // Specifier 3: <ERROR> by (no node after `by`, ERROR before `by`)
    b.start_node(raw(SyntaxKind::KT_DELEGATION_SPECIFIER));
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "bad");
    b.finish_node();
    b.token(raw(SyntaxKind::IDENT), "by");
    b.finish_node();
    b.finish_node(); // KT_SUPER_TYPE_LIST
    b.finish_node(); // KT_CLASS_DECL
    let class_node = SyntaxNode::new_root(b.finish());

    let parts = class_init_parts(&class_node);
    assert_eq!(parts.len(), 3);

    with_ctx(|ctx| {
        let init = members::lower_class_init(ctx, &class_node).expect("class init block");
        let Expr::Block { ref stmts, .. } = ctx.exprs[init] else {
            panic!("expected block");
        };
        // Specifier 1 -> 2 stmts (Call + Let), Specifier 2 -> 1 stmt (Call), Specifier 3 -> 1 stmt (Let).
        assert_eq!(stmts.len(), 4);
        assert_eq!(ctx.constructor_delegations.len(), 2);
        assert_eq!(ctx.constructor_delegations[1].1, TypeRef::Error);
        assert!(
            matches!(ctx.stmts[stmts[0]], Stmt::Expr(first) if first == ctx.constructor_delegations[0].0)
        );
        let Stmt::Let {
            type_ref: Some(ref ty),
            initializer: Some(delegate),
            ..
        } = ctx.stmts[stmts[1]]
        else {
            panic!("expected first specifier to store its delegate");
        };
        assert!(matches!(ty, TypeRef::Named { name, .. } if name.as_str() == "Base"));
        assert!(matches!(&ctx.exprs[delegate], Expr::Path(path) if path.segments[0] == "d"));
        assert!(
            matches!(ctx.stmts[stmts[2]], Stmt::Expr(second) if second == ctx.constructor_delegations[1].0)
        );

        // Specifier 3's Missing initializer must prefer the ERROR child over specifier.
        let Stmt::Let {
            type_ref: Some(ref ty),
            initializer: Some(missing),
            ..
        } = ctx.stmts[stmts[3]]
        else {
            panic!("expected Stmt::Let for specifier 3");
        };
        assert_eq!(*ty, TypeRef::Error);
        assert!(matches!(ctx.exprs[missing], Expr::Missing));
        let ptr = ctx.source_map.expr_source(missing).and_then(Option::as_ref);
        assert_eq!(ptr.map(|p| p.kind()), Some(SyntaxKind::ERROR));
    });
}

#[test]
fn missing_callable_ref_name_lowers_to_missing_name() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_CALLABLE_REF));
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Foo");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::COLON_COLON), "::");
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let id = lower_expression_body(ctx, &node);
        let Expr::MethodRef {
            ref method_name, ..
        } = ctx.exprs[id]
        else {
            panic!("expected Expr::MethodRef");
        };
        assert_eq!(method_name.as_str(), vlie_hir_model::MISSING_NAME);
    });
}

#[test]
fn malformed_for_missing_iterable_preserves_body_call() {
    // `for (x in ) { body() }` with missing iterable expression before `)`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FOR_STMT));
    b.token(raw(SyntaxKind::KT_FOR_KW), "for");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_PARAM));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::KT_IN_KW), "in");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_CALL_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "body");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = lower_expression_body(ctx, &node);
        assert!(
            ctx.exprs.iter().any(|(_, expr)| {
                matches!(expr, Expr::Call { method_name, .. } if method_name == "body")
            }),
            "malformed `for (x in )` must still lower its body call"
        );
    });
}

#[test]
fn malformed_do_without_while_preserves_loop_step_and_body() {
    // `do { body() }` without a trailing `while (...)` condition.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_DO_WHILE_STMT));
    b.token(raw(SyntaxKind::KT_DO_KW), "do");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_CALL_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "body");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let id = lower_expression_body(ctx, &node);
        assert!(
            matches!(ctx.exprs[id], Expr::Loop { step: Some(_), .. }),
            "malformed `do` without `while` must lower to Expr::Loop with Some(step)"
        );
        assert!(
            ctx.exprs.iter().any(|(_, expr)| {
                matches!(expr, Expr::Call { method_name, .. } if method_name == "body")
            }),
            "malformed `do` without `while` must preserve its body call"
        );
    });
}

#[test]
fn malformed_for_without_parens_preserves_body_call() {
    // `for { body() }` with no parentheses at all.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FOR_STMT));
    b.token(raw(SyntaxKind::KT_FOR_KW), "for");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_CALL_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "body");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = lower_expression_body(ctx, &node);
        assert!(
            ctx.exprs.iter().any(|(_, expr)| {
                matches!(expr, Expr::Call { method_name, .. } if method_name == "body")
            }),
            "malformed `for {{ body() }}` without parens must still lower its body call"
        );
    });
}

#[test]
fn deeply_nested_member_classes_register_on_default_stack() {
    let count = depth::MAX_DEPTH as usize + 100;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let block = nested_member_class_block(count);
            with_ctx(|ctx| {
                let body = lower_block_body(ctx, &block);
                assert!(matches!(&ctx.exprs[body], Expr::Block { stmts, tail: None, .. } if stmts.is_empty()));
                assert_eq!(ctx.local_classes.len(), count);
                for (index, class) in ctx.local_classes.iter().enumerate() {
                    assert_eq!(class.name.as_str(), format!("C{index}"));
                    assert_eq!(class.parent_local_index, index.checked_sub(1).map(|p| p as u32));
                    assert_eq!(class.parent_anonymous_index, None);
                    assert!(class.methods.is_empty());
                }
            });
        })
        .expect("spawn deep local class lowering thread")
        .join()
        .expect("local class registration completed without stack overflow");
}

fn nested_member_class_block(count: usize) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::KT_BLOCK));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    for index in 0..count {
        builder.start_node(raw(SyntaxKind::KT_CLASS_DECL));
        builder.token(raw(SyntaxKind::KT_CLASS_KW), "class");
        builder.start_node(raw(SyntaxKind::KT_NAME));
        builder.token(raw(SyntaxKind::IDENT), &format!("C{index}"));
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::KT_CLASS_BODY));
        builder.token(raw(SyntaxKind::L_BRACE), "{");
    }
    for _ in 0..count {
        builder.token(raw(SyntaxKind::R_BRACE), "}");
        builder.finish_node();
        builder.finish_node();
    }
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    SyntaxNode::new_root(builder.finish())
}
