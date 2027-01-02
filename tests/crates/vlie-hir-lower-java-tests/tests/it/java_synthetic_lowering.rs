// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression unit tests for Java HIR lowering and Java syntax sites covering
//! synthetic CST recovery shapes that no source fixture can directly construct
//! (`REQ-9420`).

use rowan::GreenNodeBuilder;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{
    lower_expression, lower_statement, lower_statement_expr, raw, with_ctx,
};
use vlie_hir_lower_java::lower_detached_java_expression;
use vlie_hir_model::{Expr, FunctionLoc, Literal, LiteralKind, Pat, Stmt};

#[test]
fn annotated_flat_twr_synthetic_cst_skips_annotation_child() {
    // Synthetic flat TWR `LOCAL_VAR_DECL` (without `DECLARATOR`) carrying a
    // direct `ANNOTATION` child before the initializer literal.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::TRY_STMT));
    b.token(raw(SyntaxKind::TRY_KW), "try");
    b.start_node(raw(SyntaxKind::RESOURCE_LIST));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "R");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::IDENT), "r");
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "7");
    b.finish_node();
    b.finish_node(); // LOCAL_VAR_DECL
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // RESOURCE_LIST
    b.start_node(raw(SyntaxKind::BLOCK));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node();
    b.finish_node(); // TRY_STMT
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = lower_statement(ctx, &node);
        let init = ctx
            .stmts
            .iter()
            .find_map(|(_, stmt)| match stmt {
                Stmt::Let {
                    initializer: Some(init),
                    type_ref: Some(_),
                    ..
                } => Some(*init),
                _ => None,
            })
            .expect("flat TWR resource declaration");
        assert!(
            matches!(
                ctx.exprs[init],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(7)
                })
            ),
            "annotation child must be skipped in flat TWR initializer search"
        );
    });
}

#[test]
fn annotated_record_pattern_preserves_type() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::INSTANCEOF_EXPR));
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "o");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::INSTANCEOF_KW), "instanceof");
    b.start_node(raw(SyntaxKind::RECORD_PATTERN));
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "R");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::TYPE_PATTERN));
    b.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    b.token(raw(SyntaxKind::INT_KW), "int");
    b.finish_node();
    b.start_node(raw(SyntaxKind::NAME));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // RECORD_PATTERN
    b.finish_node(); // INSTANCEOF_EXPR
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let root = lower_expression(ctx, &node);
        let Expr::TypeCheck {
            ref target_type,
            pattern: Some(pat),
            ..
        } = ctx.exprs[root]
        else {
            panic!("expected Expr::TypeCheck with record pattern");
        };
        assert!(
            matches!(target_type.unannotated(), TypeRef::Named { name, .. } if name.as_str() == "R"),
            "unexpected target_type: {target_type:?}"
        );
        let Pat::Destructure {
            type_ref: Some(ref pat_type),
            ..
        } = ctx.pats[pat]
        else {
            panic!("expected Pat::Destructure");
        };
        assert!(
            matches!(pat_type.unannotated(), TypeRef::Named { name, .. } if name.as_str() == "R"),
            "unexpected pat_type: {pat_type:?}"
        );
    });
}

#[test]
fn malformed_for_without_body_keeps_update_in_step() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::FOR_STMT));
    b.token(raw(SyntaxKind::FOR_KW), "for");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    b.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    b.token(raw(SyntaxKind::INT_KW), "int");
    b.finish_node();
    b.start_node(raw(SyntaxKind::DECLARATOR));
    b.start_node(raw(SyntaxKind::NAME));
    b.token(raw(SyntaxKind::IDENT), "i");
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "0");
    b.finish_node();
    b.finish_node();
    b.finish_node(); // LOCAL_VAR_DECL
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.start_node(raw(SyntaxKind::BINARY_EXPR));
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "i");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::LT), "<");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "10");
    b.finish_node();
    b.finish_node(); // BINARY_EXPR
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.start_node(raw(SyntaxKind::POSTFIX_EXPR));
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "i");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::PLUS_PLUS), "++");
    b.finish_node(); // POSTFIX_EXPR
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node(); // FOR_STMT (no body node after `)`)
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let _ = lower_statement(ctx, &node);
        let (loop_body, step) = ctx
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::Loop { body, step, .. } => Some((*body, *step)),
                _ => None,
            })
            .expect("expected Expr::Loop");
        let step_block = step.expect("i++ must be lowered as loop step, not loop body");
        let Expr::Block {
            stmts: ref step_stmts,
            ..
        } = ctx.exprs[step_block]
        else {
            panic!("expected step block");
        };
        assert_eq!(step_stmts.len(), 1);
        let Stmt::Expr(update_expr) = ctx.stmts[step_stmts[0]] else {
            panic!("expected update expr stmt");
        };
        assert!(matches!(ctx.exprs[update_expr], Expr::PostIncrement { .. }));
        assert!(ctx.for_update_exprs.contains(&update_expr));
        let Expr::Block {
            stmts: ref body_stmts,
            ..
        } = ctx.exprs[loop_body]
        else {
            panic!("expected loop body block");
        };
        let Stmt::Expr(missing_body) = ctx.stmts[*body_stmts.last().unwrap()] else {
            panic!("expected trailing body stmt");
        };
        assert!(matches!(ctx.exprs[missing_body], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[missing_body]
            .as_ref()
            .expect("a missing for body carries the recovery span");
        assert_eq!(ptr.kind, SyntaxKind::FOR_STMT);
        assert_eq!(ptr.range, node.text_range());
        assert_ne!(ctx.source_map.expr_map.get(ptr), Some(&missing_body));
    });
}

#[test]
fn malformed_empty_case_lowers_to_missing_pattern() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::SWITCH_STMT));
    b.token(raw(SyntaxKind::SWITCH_KW), "switch");
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "x");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.start_node(raw(SyntaxKind::SWITCH_BODY));
    b.token(raw(SyntaxKind::L_BRACE), "{");
    b.start_node(raw(SyntaxKind::SWITCH_CASE));
    b.token(raw(SyntaxKind::CASE_KW), "case");
    b.token(raw(SyntaxKind::COLON), ":");
    b.start_node(raw(SyntaxKind::BREAK_STMT));
    b.token(raw(SyntaxKind::BREAK_KW), "break");
    b.token(raw(SyntaxKind::SEMICOLON), ";");
    b.finish_node();
    b.finish_node(); // SWITCH_CASE
    b.token(raw(SyntaxKind::R_BRACE), "}");
    b.finish_node(); // SWITCH_BODY
    b.finish_node(); // SWITCH_STMT
    let node = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let root = lower_statement_expr(ctx, &node);
        let Expr::Match { ref arms, .. } = ctx.exprs[root] else {
            panic!("expected Expr::Match");
        };
        assert_eq!(arms.len(), 1);
        assert!(
            matches!(ctx.pats[arms[0].pat], Pat::Missing),
            "malformed empty `case :` must lower to Pat::Missing, not Pat::Wild"
        );
        assert!(
            matches!(ctx.source_map.pat_map_back.get(arms[0].pat), Some(Some(_))),
            "Pat::Missing must carry a CstPtr"
        );
    });
}

#[test]
fn annotated_method_ref_qualifier_site_skips_annotation() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::METHOD_REF_EXPR));
    b.start_node(raw(SyntaxKind::ANNOTATION));
    b.token(raw(SyntaxKind::AT), "@");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "A");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Foo");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::COLON_COLON), "::");
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "bar");
    b.finish_node();
    b.finish_node();
    let root = SyntaxNode::new_root(b.finish());
    let foo_range = root
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .expect("CLASS_TYPE qualifier")
        .text_range();

    let mut db = TestDb::new();
    let (_, file_id) = db.add_java("class C { void f() {} }");
    let func = FunctionLoc::of_member(
        db.db(),
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let lowered = lower_detached_java_expression(db.db(), func, &root);
    let id = lowered.body.body.body_expr.expect("method reference");
    let sites = lowered.sites.java();
    let qual = sites
        .method_refs
        .get(&id)
        .and_then(|site| site.qualifier)
        .expect("qualifier site");
    assert_eq!(qual.range_in_body(), foo_range);
}

#[test]
fn missing_method_ref_name_lowers_to_missing_name_and_preserves_new() {
    // 1. `Foo::` with no trailing identifier lowers to `MISSING_NAME`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::METHOD_REF_EXPR));
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Foo");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::COLON_COLON), "::");
    b.finish_node();
    let missing_ref = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let id = lower_expression(ctx, &missing_ref);
        let Expr::MethodRef {
            ref method_name, ..
        } = ctx.exprs[id]
        else {
            panic!("expected Expr::MethodRef");
        };
        assert_eq!(method_name.as_str(), vlie_hir_model::MISSING_NAME);
    });

    // 2. `Foo::new` preserves `"new"` as `method_name`.
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::METHOD_REF_EXPR));
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "Foo");
    b.finish_node();
    b.finish_node();
    b.token(raw(SyntaxKind::COLON_COLON), "::");
    b.token(raw(SyntaxKind::NEW_KW), "new");
    b.finish_node();
    let ctor_ref = SyntaxNode::new_root(b.finish());

    with_ctx(|ctx| {
        let id = lower_expression(ctx, &ctor_ref);
        let Expr::MethodRef {
            ref method_name, ..
        } = ctx.exprs[id]
        else {
            panic!("expected Expr::MethodRef");
        };
        assert_eq!(method_name.as_str(), "new");
    });
}

/// The recovered flat declaration carries the same name and declarator
/// dimensions a normal `DECLARATOR` contains, directly under the local.
fn flat_local_with_name_and_dimensions(b: &mut GreenNodeBuilder<'_>) {
    b.start_node(raw(SyntaxKind::LOCAL_VAR_DECL));
    b.start_node(raw(SyntaxKind::CLASS_TYPE));
    b.start_node(raw(SyntaxKind::NAME_REF));
    b.token(raw(SyntaxKind::IDENT), "R");
    b.finish_node();
    b.finish_node();
    b.start_node(raw(SyntaxKind::NAME));
    b.token(raw(SyntaxKind::IDENT), "r");
    b.finish_node();
    b.start_node(raw(SyntaxKind::DIMENSIONS));
    b.token(raw(SyntaxKind::L_BRACKET), "[");
    b.token(raw(SyntaxKind::R_BRACKET), "]");
    b.finish_node();
    b.token(raw(SyntaxKind::EQ), "=");
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::NULL_LITERAL), "null");
    b.finish_node();
    b.finish_node();
}

#[test]
fn recovered_local_name_and_dimensions_do_not_replace_initializer() {
    for resource in [false, true] {
        let mut b = GreenNodeBuilder::new();
        if resource {
            b.start_node(raw(SyntaxKind::TRY_STMT));
            b.token(raw(SyntaxKind::TRY_KW), "try");
            b.start_node(raw(SyntaxKind::RESOURCE_LIST));
            b.token(raw(SyntaxKind::L_PAREN), "(");
        }
        flat_local_with_name_and_dimensions(&mut b);
        if resource {
            b.token(raw(SyntaxKind::R_PAREN), ")");
            b.finish_node();
            b.start_node(raw(SyntaxKind::BLOCK));
            b.token(raw(SyntaxKind::L_BRACE), "{");
            b.token(raw(SyntaxKind::R_BRACE), "}");
            b.finish_node();
            b.finish_node();
        }
        let node = SyntaxNode::new_root(b.finish());
        with_ctx(|ctx| {
            lower_statement(ctx, &node);
            let (pat, initializer) = ctx
                .stmts
                .iter()
                .find_map(|(_, stmt)| match stmt {
                    Stmt::Let {
                        pat,
                        initializer: Some(init),
                        ..
                    } => Some((*pat, *init)),
                    _ => None,
                })
                .expect("declaration with initializer");
            assert!(
                matches!(
                    ctx.exprs[initializer],
                    Expr::Literal(Literal {
                        kind: LiteralKind::Null
                    })
                ),
                "the initializer must follow '=' (resource={resource})"
            );
            let Pat::Bind { binding, .. } = ctx.pats[pat] else {
                panic!("declaration binding");
            };
            assert_eq!(ctx.bindings[binding].name, "r");
        });
    }
}

#[test]
fn binary_operator_with_missing_rhs_has_a_backward_only_recovery_pointer() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::BINARY_EXPR));
    b.start_node(raw(SyntaxKind::LITERAL_EXPR));
    b.token(raw(SyntaxKind::INT_LITERAL), "1");
    b.finish_node();
    b.token(raw(SyntaxKind::PLUS), "+");
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        let root = lower_expression(ctx, &node);
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: vlie_hir_model::BinaryOp::Add,
        } = ctx.exprs[root]
        else {
            panic!("recognized operator retained");
        };
        assert!(matches!(
            ctx.exprs[lhs],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(ctx.exprs[rhs], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[rhs].as_ref().unwrap();
        assert_eq!(ptr.range, node.text_range());
        assert_eq!(ptr.kind, SyntaxKind::BINARY_EXPR);
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn empty_parentheses_are_a_source_mapped_missing_expression() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::PAREN_EXPR));
    b.token(raw(SyntaxKind::L_PAREN), "(");
    b.token(raw(SyntaxKind::R_PAREN), ")");
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        let root = lower_expression(ctx, &node);
        assert!(matches!(ctx.exprs[root], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[root].as_ref().unwrap();
        assert_eq!(ptr.range, node.text_range());
        assert_eq!(ptr.kind, SyntaxKind::PAREN_EXPR);
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn malformed_name_selects_missing_with_its_error_child_pointer() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::NAME_EXPR));
    b.start_node(raw(SyntaxKind::ERROR));
    b.token(raw(SyntaxKind::RETURN_KW), "return");
    b.finish_node();
    b.finish_node();
    let node = SyntaxNode::new_root(b.finish());
    with_ctx(|ctx| {
        let root = lower_expression(ctx, &node);
        assert!(matches!(ctx.exprs[root], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[root].as_ref().unwrap();
        assert_eq!(ptr.kind, SyntaxKind::ERROR);
        assert_eq!(ptr.range, node.first_child().unwrap().text_range());
    });
}
