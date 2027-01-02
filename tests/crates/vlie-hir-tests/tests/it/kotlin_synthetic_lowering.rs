// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression unit tests for Kotlin HIR lowering covering generated-depth
//! stack safety and synthetic CST recovery shapes that no source fixture can
//! directly construct (`REQ-9420`).

use rowan::GreenNodeBuilder;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_runtime::depth;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;

use crate::synthetic_lowering::{raw, with_ctx};
use vlie_hir_lower_kotlin::class_init::{class_init_parts, supertype_by_delegate};
use vlie_hir_lower_kotlin::lower_kotlin::driver::{run_block, run_stmt_or_expr};
use vlie_hir_lower_kotlin::lower_kotlin::expr::lower_expr as run_expr;
use vlie_hir_lower_kotlin::lower_kotlin::{lower_function_body, lower_script_statements, members};
use vlie_hir_model::{Expr, FunctionLoc, Literal, LiteralKind, Pat, ScopeKind, Stmt};

#[test]
fn deeply_nested_local_fun_with_context_params_does_not_overflow_stack() {
    let nest = depth::MAX_DEPTH as usize + 100;
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let mut b = GreenNodeBuilder::new();
            for _ in 0..nest {
                b.start_node(raw(SyntaxKind::KT_FUN_DECL));
                b.start_node(raw(SyntaxKind::KT_CONTEXT_RECEIVER_LIST));
                b.start_node(raw(SyntaxKind::KT_PARAM));
                b.start_node(raw(SyntaxKind::KT_NAME));
                b.token(raw(SyntaxKind::IDENT), "c");
                b.finish_node();
                b.token(raw(SyntaxKind::COLON), ":");
                b.start_node(raw(SyntaxKind::KT_USER_TYPE));
                b.start_node(raw(SyntaxKind::KT_NAME_REF));
                b.token(raw(SyntaxKind::IDENT), "A");
                b.finish_node();
                b.finish_node();
                // Malformed default on context parameter must not recurse or
                // pollute `param_defaults`.
                b.token(raw(SyntaxKind::EQ), "=");
                b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
                b.token(raw(SyntaxKind::INT_LITERAL), "1");
                b.finish_node();
                b.finish_node(); // KT_PARAM
                b.finish_node(); // KT_CONTEXT_RECEIVER_LIST
                b.token(raw(SyntaxKind::KT_FUN_KW), "fun");
                b.start_node(raw(SyntaxKind::KT_NAME));
                b.token(raw(SyntaxKind::IDENT), "g");
                b.finish_node();
                b.start_node(raw(SyntaxKind::KT_PARAM_LIST));
                b.token(raw(SyntaxKind::L_PAREN), "(");
                b.token(raw(SyntaxKind::R_PAREN), ")");
                b.finish_node();
                b.start_node(raw(SyntaxKind::KT_BLOCK));
                b.token(raw(SyntaxKind::L_BRACE), "{");
            }
            b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
            b.token(raw(SyntaxKind::INT_LITERAL), "42");
            b.finish_node();
            for _ in 0..nest {
                b.token(raw(SyntaxKind::R_BRACE), "}");
                b.finish_node(); // KT_BLOCK
                b.finish_node(); // KT_FUN_DECL
            }
            let node = SyntaxNode::new_root(b.finish());
            with_ctx(|ctx| {
                let _ = run_stmt_or_expr(ctx, &node);
                assert!(ctx.param_defaults.is_empty());
            });
        })
        .expect("spawn nested context-param lowering thread")
        .join()
        .expect("deeply nested context-param local fun lowered without overflow");
}

#[test]
fn when_val_wildcard_destructuring_balances_scope_stack() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_WHEN_EXPR));
    b.token(raw(SyntaxKind::KT_WHEN_KW), "when");
    b.start_node(raw(SyntaxKind::KT_WHEN_SUBJECT));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_PROPERTY_DECL));
    b.token(raw(SyntaxKind::KT_VAL_KW), "val");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_DECL));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_COMPONENT));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "_");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // KT_DESTRUCTURING_DECL
    b.finish_node(); // KT_PROPERTY_DECL
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // KT_WHEN_SUBJECT
    b.start_node(raw(SyntaxKind::KT_WHEN_ENTRY));
    b.token(raw(SyntaxKind::KT_ELSE_KW), "else");
    b.token(raw(SyntaxKind::ARROW), "->");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node(); // KT_WHEN_ENTRY
    b.finish_node(); // KT_WHEN_EXPR
    b.start_node(raw(SyntaxKind::KT_PROPERTY_DECL));
    b.token(raw(SyntaxKind::KT_VAL_KW), "val");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "after");
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "2");
    b.finish_node();
    b.finish_node(); // KT_PROPERTY_DECL
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // KT_BLOCK
    let node = SyntaxNode::new_root(b.finish());

    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin("fun f() {}");
    let func = FunctionLoc::of_member(
        db.db(),
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut ctx = vlie_hir_model::lower::LoweringCtx::new(db.db(), func);
    let root = run_block(&mut ctx, &node);
    let lowered = ctx.finish(Box::new([]), Some(root));
    let after_stmt = lowered
        .body
        .stmts
        .iter()
        .find_map(|(id, stmt)| match stmt {
            Stmt::Let { pat, .. } => match lowered.body.pats[*pat] {
                Pat::Bind { binding, .. } if lowered.body.bindings[binding].name == "after" => {
                    Some(id)
                }
                _ => None,
            },
            _ => None,
        })
        .expect("`val after` statement");
    let scope = lowered.scopes.stmt_scopes[&after_stmt];
    let inside_when = lowered
        .scopes
        .enclosing(scope)
        .any(|(_, data)| data.kind == ScopeKind::When);
    assert!(
        !inside_when,
        "`when (val (_))` must pop both its subject and when scopes"
    );
}

#[test]
fn do_while_in_expression_position_lowers_to_loop() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_DO_WHILE_STMT));
    b.token(raw(SyntaxKind::KT_DO_KW), "do");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.token(raw(SyntaxKind::KT_WHILE_KW), "while");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::KT_FALSE_KW), "false");
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let expr = run_expr(ctx, &node);
        assert!(
            matches!(ctx.exprs[expr], Expr::Loop { .. }),
            "KT_DO_WHILE_STMT in expression position must lower to Expr::Loop"
        );
    });
}

#[test]
fn malformed_for_param_default_does_not_pollute_param_defaults() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FOR_STMT));
    b.token(raw(SyntaxKind::KT_FOR_KW), "for");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_PARAM));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.token(raw(SyntaxKind::COLON), ":");
    b.start_node(raw(SyntaxKind::KT_USER_TYPE));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Int");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node(); // KT_PARAM
    b.token(raw(SyntaxKind::KT_IN_KW), "in");
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "xs");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node(); // KT_FOR_STMT
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = run_stmt_or_expr(ctx, &node);
        assert!(
            ctx.param_defaults.is_empty(),
            "malformed for-loop parameter default must not enter Body::param_defaults"
        );
    });
}

#[test]
fn malformed_when_entry_without_else_lowers_to_missing_pat() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_WHEN_EXPR));
    b.token(raw(SyntaxKind::KT_WHEN_KW), "when");
    b.start_node(raw(SyntaxKind::KT_WHEN_SUBJECT));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_WHEN_ENTRY));
    b.token(raw(SyntaxKind::ARROW), "->");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.finish_node(); // KT_WHEN_ENTRY
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // KT_WHEN_EXPR
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let root = run_stmt_or_expr(ctx, &node);
        let Expr::Match { ref arms, .. } = ctx.exprs[root] else {
            panic!("expected Expr::Match");
        };
        assert_eq!(arms.len(), 1);
        assert!(
            matches!(ctx.pats[arms[0].pat], Pat::Missing),
            "malformed `-> 1` when entry must lower to Pat::Missing, not Pat::Wild"
        );
        assert!(matches!(
            ctx.source_map.pat_map_back.get(arms[0].pat),
            Some(Some(_))
        ));
    });
}

#[test]
fn fun_decl_error_body_only_triggers_in_body_position_of_non_header_only_fun() {
    // 1. Header-only `abstract fun f() <ERROR>` must return `None`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FUN_DECL));
    b.start_node(raw(SyntaxKind::KT_MODIFIER_LIST));
    b.token(raw(SyntaxKind::IDENT), "abstract");
    b.finish_node();
    b.token(raw(SyntaxKind::KT_FUN_KW), "fun");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "f");
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_PARAM_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "bad");
    b.finish_node();
    b.finish_node();
    let abstract_fun = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        assert_eq!(lower_function_body(ctx, &abstract_fun, false), None);
    });

    // 2. Interface member `interface I { fun f() <ERROR> }` must return `None`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_CLASS_DECL));
    b.token(raw(SyntaxKind::KT_INTERFACE_KW), "interface");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "I");
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_CLASS_BODY));
    b.start_node(raw(SyntaxKind::KT_FUN_DECL));
    b.token(raw(SyntaxKind::KT_FUN_KW), "fun");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "f");
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_PARAM_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "bad");
    b.finish_node();
    b.finish_node();
    b.finish_node();
    b.finish_node();
    let iface = SyntaxNode::new_root(b.finish());
    let iface_fun = iface
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_FUN_DECL)
        .expect("interface fun");
    with_ctx(|ctx| {
        assert_eq!(lower_function_body(ctx, &iface_fun, false), None);
    });

    // 3. Header error BEFORE parameter list must return `None`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FUN_DECL));
    b.token(raw(SyntaxKind::KT_FUN_KW), "fun");
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "bad");
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_PARAM_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    let header_err_fun = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        assert_eq!(lower_function_body(ctx, &header_err_fun, false), None);
    });

    // 4. Concrete fun with ERROR in body position after return type returns Some(Missing) mapped to ERROR.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_FUN_DECL));
    b.token(raw(SyntaxKind::KT_FUN_KW), "fun");
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "f");
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_PARAM_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.token(raw(SyntaxKind::COLON), ":");
    b.start_node(raw(SyntaxKind::KT_USER_TYPE));
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Int");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "bad");
    b.finish_node();
    b.finish_node();
    let body_err_fun = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        let id = lower_function_body(ctx, &body_err_fun, false).expect("body-position ERROR");
        assert!(matches!(ctx.exprs[id], Expr::Missing));
        let ptr = ctx.source_map.expr_source(id).and_then(Option::as_ref);
        assert_eq!(ptr.map(|p| p.kind()), Some(SyntaxKind::ERROR));
    });
}

#[test]
fn script_statements_lower_destructuring_annotations_blocks_and_errors() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_SOURCE_FILE));
    // Annotated destructuring decl
    b.start_node(raw(SyntaxKind::KT_PROPERTY_DECL));
    b.start_node(raw(SyntaxKind::KT_ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::KT_NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Ann");
    b.finish_node();
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_VALUE_ARG));
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "7");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node(); // KT_ANNOTATION
    b.token(raw(SyntaxKind::KT_VAL_KW), "val");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_DECL));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_COMPONENT));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "a");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node(); // KT_PROPERTY_DECL
    // Top-level KT_BLOCK
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    // Top-level ERROR
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "oops");
    b.finish_node();
    b.finish_node(); // KT_SOURCE_FILE
    let root = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let before = ctx.scope_depth();
        let body = lower_script_statements(ctx, &root);
        assert_eq!(ctx.scope_depth(), before, "script scopes must balance");
        assert!(
            ctx.annotation_values.iter().any(|&id| matches!(
                ctx.exprs[id],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(7)
                })
            )),
            "destructuring annotation value must be lowered"
        );
        let Expr::Block { ref stmts, .. } = ctx.exprs[body] else {
            panic!("expected script root block");
        };
        assert!(
            stmts.iter().any(|&s| matches!(
                ctx.stmts[s],
                Stmt::Expr(e) if matches!(ctx.exprs[e], Expr::Block { .. })
            )),
            "top-level KT_BLOCK must be lowered"
        );
        assert!(
            stmts.iter().any(|&s| matches!(
                ctx.stmts[s],
                Stmt::Expr(e) if matches!(ctx.exprs[e], Expr::Missing)
            )),
            "top-level ERROR must be lowered"
        );
    });
}

#[test]
fn destructured_lambda_records_brace_and_maps_missing_block_error() {
    // 1. Destructured lambda with KT_BLOCK carrying L_BRACE records block_braces.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_LAMBDA_EXPR));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_LAMBDA_PARAM_LIST));
    b.start_node(raw(SyntaxKind::KT_LAMBDA_PARAM));
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_DECL));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_COMPONENT));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "a");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::ARROW), "->");
    b.start_node(raw(SyntaxKind::KT_BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    let braced = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        let lam = run_expr(ctx, &braced);
        let Expr::Lambda { body, .. } = ctx.exprs[lam] else {
            panic!("expected Lambda");
        };
        assert!(
            ctx.source_map.block_braces.contains_key(&body),
            "destructured lambda body block must record its brace offset"
        );
    });

    // 2. Destructured lambda missing KT_BLOCK with an ERROR child maps tail to ERROR.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::KT_LAMBDA_EXPR));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::KT_LAMBDA_PARAM_LIST));
    b.start_node(raw(SyntaxKind::KT_LAMBDA_PARAM));
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_DECL));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::KT_DESTRUCTURING_COMPONENT));
    b.start_node(raw(SyntaxKind::KT_NAME));
    b.token(raw(SyntaxKind::IDENT), "a");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::ARROW), "->");
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::IDENT), "bad");
    b.finish_node();
    b.finish_node();
    let missing_blk = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        let lam = run_expr(ctx, &missing_blk);
        let Expr::Lambda { body, .. } = ctx.exprs[lam] else {
            panic!("expected Lambda");
        };
        let Expr::Block {
            tail: Some(tail), ..
        } = ctx.exprs[body]
        else {
            panic!("expected Block with tail");
        };
        assert!(matches!(ctx.exprs[tail], Expr::Missing));
        let ptr = ctx.source_map.expr_source(tail).and_then(Option::as_ref);
        assert_eq!(ptr.map(|p| p.kind()), Some(SyntaxKind::ERROR));
    });
}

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
    assert!(matches!(supertype_by_delegate(&parts[0]), Some(Some(_))));
    assert!(supertype_by_delegate(&parts[1]).is_none());
    assert!(matches!(supertype_by_delegate(&parts[2]), Some(None)));

    with_ctx(|ctx| {
        let init = members::lower_class_init(ctx, &class_node).expect("class init block");
        let Expr::Block { ref stmts, .. } = ctx.exprs[init] else {
            panic!("expected block");
        };
        // Specifier 1 -> 2 stmts (Call + Let), Specifier 2 -> 1 stmt (Call), Specifier 3 -> 1 stmt (Let).
        assert_eq!(stmts.len(), 4);
        assert_eq!(ctx.constructor_delegations.len(), 2);
        assert_eq!(ctx.constructor_delegations[1].1, TypeRef::Error);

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
        let id = run_expr(ctx, &node);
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
        let _ = run_stmt_or_expr(ctx, &node);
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
        let id = run_stmt_or_expr(ctx, &node);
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
        let _ = run_stmt_or_expr(ctx, &node);
        assert!(
            ctx.exprs.iter().any(|(_, expr)| {
                matches!(expr, Expr::Call { method_name, .. } if method_name == "body")
            }),
            "malformed `for {{ body() }}` without parens must still lower its body call"
        );
    });
}
