// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused recovery checks with CSTs whose missing children are explicit.

use crate::synthetic_lowering::lower_expression_body;
use rowan::GreenNodeBuilder;
use vlie_hir_model::{BinaryOp, ClassRefTarget, Expr, Literal, LiteralKind, Pat};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{raw, with_ctx};

fn tree(kind: SyntaxKind, contents: impl FnOnce(&mut GreenNodeBuilder<'_>)) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(kind));
    contents(&mut builder);
    builder.finish_node();
    SyntaxNode::new_root(builder.finish())
}

fn name(builder: &mut GreenNodeBuilder<'_>, text: &str) {
    builder.start_node(raw(SyntaxKind::KT_NAME_EXPR));
    builder.start_node(raw(SyntaxKind::KT_NAME_REF));
    builder.token(raw(SyntaxKind::IDENT), text);
    builder.finish_node();
    builder.finish_node();
}

fn literal(builder: &mut GreenNodeBuilder<'_>, value: &str) {
    builder.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
    builder.token(raw(SyntaxKind::INT_LITERAL), value);
    builder.finish_node();
}

#[test]
fn empty_parentheses_are_a_pointered_stand_in() {
    let node = tree(SyntaxKind::KT_PAREN_EXPR, |builder| {
        builder.token(raw(SyntaxKind::L_PAREN), "(");
        builder.token(raw(SyntaxKind::R_PAREN), ")");
    });
    with_ctx(|ctx| {
        let missing = lower_expression_body(ctx, &node);
        assert!(matches!(ctx.exprs[missing], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[missing].as_ref().unwrap();
        assert_eq!(ptr.kind(), SyntaxKind::KT_PAREN_EXPR);
        assert_eq!(ptr.range, node.text_range());
        assert_eq!(ctx.source_map.expr_map.get(ptr), None);
    });
}

#[test]
fn recognized_binary_operator_retains_two_absent_operands() {
    let node = tree(SyntaxKind::KT_BINARY_EXPR, |builder| {
        builder.token(raw(SyntaxKind::PLUS), "+");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Add,
        } = ctx.exprs[root]
        else {
            panic!("expected binary operator");
        };
        assert_ne!(lhs, rhs);
        for operand in [lhs, rhs] {
            assert!(matches!(ctx.exprs[operand], Expr::Missing));
            let ptr = ctx.source_map.expr_map_back[operand].as_ref().unwrap();
            assert_eq!(ptr.range, node.text_range());
            assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
        }
    });
}

#[test]
fn binary_operator_keeps_existing_operand_when_rhs_is_absent() {
    let node = tree(SyntaxKind::KT_BINARY_EXPR, |builder| {
        literal(builder, "7");
        builder.token(raw(SyntaxKind::MINUS), "-");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Sub,
        } = ctx.exprs[root]
        else {
            panic!("expected binary operator");
        };
        assert!(matches!(
            ctx.exprs[lhs],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(7)
            })
        ));
        assert!(matches!(ctx.exprs[rhs], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[rhs].as_ref().unwrap();
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn missing_index_does_not_replace_base() {
    let node = tree(SyntaxKind::KT_INDEX_EXPR, |builder| {
        name(builder, "array");
        builder.token(raw(SyntaxKind::L_BRACKET), "[");
        builder.token(raw(SyntaxKind::R_BRACKET), "]");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::Index { base, index } = ctx.exprs[root] else {
            panic!("expected index")
        };
        assert!(matches!(&ctx.exprs[base], Expr::Path(path) if path.segments[0] == "array"));
        assert!(matches!(ctx.exprs[index], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[index].as_ref().unwrap();
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn field_access_without_receiver_retains_its_name() {
    let node = tree(SyntaxKind::KT_DOT_EXPR, |builder| {
        builder.token(raw(SyntaxKind::DOT), ".");
        builder.token(raw(SyntaxKind::IDENT), "selection");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::FieldAccess { receiver, name } = &ctx.exprs[root] else {
            panic!("expected selection");
        };
        assert_eq!(name.as_str(), "selection");
        assert!(matches!(ctx.exprs[*receiver], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[*receiver].as_ref().unwrap();
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn call_without_callee_uses_a_pointered_missing_receiver() {
    let node = tree(SyntaxKind::KT_CALL_EXPR, |_| {});
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } = &ctx.exprs[root]
        else {
            panic!("expected call");
        };
        assert_eq!(method_name.as_str(), "invoke");
        assert!(args.is_empty());
        assert!(matches!(ctx.exprs[*receiver], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[*receiver].as_ref().unwrap();
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn malformed_named_argument_keeps_name_and_missing_value() {
    let node = tree(SyntaxKind::KT_CALL_EXPR, |builder| {
        name(builder, "target");
        builder.start_node(raw(SyntaxKind::KT_VALUE_ARG_LIST));
        builder.token(raw(SyntaxKind::L_PAREN), "(");
        builder.start_node(raw(SyntaxKind::KT_VALUE_ARG));
        builder.start_node(raw(SyntaxKind::KT_NAME_REF));
        builder.token(raw(SyntaxKind::IDENT), "named");
        builder.finish_node();
        builder.token(raw(SyntaxKind::EQ), "=");
        builder.finish_node();
        builder.token(raw(SyntaxKind::R_PAREN), ")");
        builder.finish_node();
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::Call {
            args,
            arg_names,
            method_name,
            ..
        } = &ctx.exprs[root]
        else {
            panic!("expected call");
        };
        assert_eq!(method_name.as_str(), "target");
        assert_eq!(arg_names.len(), 1);
        assert_eq!(arg_names[0].as_deref(), Some("named"));
        let [missing] = &**args else {
            panic!("expected one argument")
        };
        assert!(matches!(ctx.exprs[*missing], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[*missing].as_ref().unwrap();
        assert_eq!(ptr.kind(), SyntaxKind::KT_VALUE_ARG);
        assert_eq!(ctx.source_map.expr_map.get(ptr), None);
    });
}

#[test]
fn empty_annotated_trailing_candidate_is_not_a_lambda_argument() {
    let node = tree(SyntaxKind::KT_CALL_EXPR, |builder| {
        name(builder, "target");
        builder.start_node(raw(SyntaxKind::KT_ANNOTATED_EXPR));
        builder.finish_node();
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        assert!(
            matches!(&ctx.exprs[root], Expr::Call { method_name, args, .. }
            if method_name == "target" && args.is_empty())
        );
        assert!(!ctx.source_map.has_trailing_lambda(&root));
    });
}

#[test]
fn lambda_without_block_prefers_error_node_to_absent_body() {
    for with_error in [false, true] {
        let node = tree(SyntaxKind::KT_LAMBDA_EXPR, |builder| {
            builder.token(raw(SyntaxKind::L_BRACE), "{");
            builder.start_node(raw(SyntaxKind::KT_LAMBDA_PARAM_LIST));
            builder.start_node(raw(SyntaxKind::KT_LAMBDA_PARAM));
            builder.token(raw(SyntaxKind::IDENT), "x");
            builder.finish_node();
            builder.finish_node();
            builder.token(raw(SyntaxKind::ARROW), "->");
            if with_error {
                builder.start_node(raw(SyntaxKind::ERROR));
                builder.token(raw(SyntaxKind::IDENT), "bad");
                builder.finish_node();
            }
        });
        with_ctx(|ctx| {
            let before = ctx.scope_depth();
            let root = lower_expression_body(ctx, &node);
            assert_eq!(ctx.scope_depth(), before);
            let Expr::Lambda { params, body, .. } = &ctx.exprs[root] else {
                panic!("expected lambda")
            };
            assert_eq!(params.len(), 1);
            assert!(matches!(ctx.pats[params[0]], Pat::Bind { .. }));
            assert!(matches!(ctx.exprs[*body], Expr::Missing));
            let ptr = ctx.source_map.expr_map_back[*body].as_ref().unwrap();
            if with_error {
                assert_eq!(ptr.kind(), SyntaxKind::ERROR);
                assert_eq!(ctx.source_map.expr_map.get(ptr), Some(body));
            } else {
                assert_eq!(ptr.kind(), SyntaxKind::KT_LAMBDA_EXPR);
                assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
            }
        });
    }
}

#[test]
fn malformed_if_without_then_branch_gets_an_empty_block() {
    let node = tree(SyntaxKind::KT_IF_EXPR, |builder| {
        builder.token(raw(SyntaxKind::KT_IF_KW), "if");
        name(builder, "condition");
        builder.token(raw(SyntaxKind::SEMICOLON), ";");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::If {
            condition,
            then_branch,
            else_branch: None,
        } = ctx.exprs[root]
        else {
            panic!("expected if");
        };
        assert!(matches!(&ctx.exprs[condition], Expr::Path(p) if p.segments[0] == "condition"));
        assert!(
            matches!(&ctx.exprs[then_branch], Expr::Block { stmts, tail: None, .. } if stmts.is_empty())
        );
        assert!(ctx.source_map.expr_map_back[then_branch].is_none());
    });
}

#[test]
fn try_without_body_and_catch_without_block_preserve_recovery_regions() {
    let node = tree(SyntaxKind::KT_TRY_EXPR, |builder| {
        builder.token(raw(SyntaxKind::KT_TRY_KW), "try");
        builder.start_node(raw(SyntaxKind::KT_CATCH_CLAUSE));
        builder.token(raw(SyntaxKind::IDENT), "catch");
        builder.finish_node();
    });
    with_ctx(|ctx| {
        let before = ctx.scope_depth();
        let root = lower_expression_body(ctx, &node);
        assert_eq!(ctx.scope_depth(), before);
        let Expr::Try {
            body,
            catches,
            finally: None,
            ..
        } = &ctx.exprs[root]
        else {
            panic!("expected try");
        };
        assert!(matches!(ctx.exprs[*body], Expr::Missing));
        let [catch] = &**catches else {
            panic!("expected one catch")
        };
        assert!(catch.exception_types.is_empty());
        assert!(
            matches!(&ctx.exprs[catch.body], Expr::Block { stmts, tail: None, .. } if stmts.is_empty())
        );
        assert_eq!(
            ctx.source_map.expr_map_back[catch.body]
                .as_ref()
                .unwrap()
                .kind(),
            SyntaxKind::KT_CATCH_CLAUSE
        );
    });
}

#[test]
fn empty_labeled_expression_has_no_body_and_restores_label_stack() {
    let node = tree(SyntaxKind::KT_LABELED_EXPR, |builder| {
        builder.start_node(raw(SyntaxKind::KT_NAME));
        builder.token(raw(SyntaxKind::IDENT), "label");
        builder.finish_node();
        builder.token(raw(SyntaxKind::AT), "@");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        assert!(matches!(ctx.exprs[root], Expr::Missing));
        assert!(ctx.named_labels.is_empty());
        assert!(ctx.pending_label.is_none());
        assert_eq!(ctx.labels.iter().count(), 1);
        assert_eq!(ctx.labels.iter().next().unwrap().1.name.as_str(), "label");
    });
}

#[test]
fn absent_class_reference_operand_is_an_expression_stand_in() {
    let node = tree(SyntaxKind::KT_CALLABLE_REF, |builder| {
        builder.token(raw(SyntaxKind::COLON_COLON), "::");
        builder.token(raw(SyntaxKind::KT_CLASS_KW), "class");
    });
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::ClassRef(ClassRefTarget::Expr(inner)) = ctx.exprs[root] else {
            panic!("expected class reference");
        };
        assert!(matches!(ctx.exprs[inner], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[inner].as_ref().unwrap();
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&root));
    });
}

#[test]
fn explicit_type_operand_of_class_ref_and_method_ref_is_not_an_expression() {
    for class_ref in [false, true] {
        let node = tree(SyntaxKind::KT_CALLABLE_REF, |builder| {
            builder.start_node(raw(SyntaxKind::KT_USER_TYPE));
            builder.token(raw(SyntaxKind::IDENT), "Receiver");
            builder.finish_node();
            builder.token(raw(SyntaxKind::COLON_COLON), "::");
            if class_ref {
                builder.token(raw(SyntaxKind::KT_CLASS_KW), "class");
            } else {
                builder.start_node(raw(SyntaxKind::KT_NAME_REF));
                builder.token(raw(SyntaxKind::IDENT), "method");
                builder.finish_node();
            }
        });
        with_ctx(|ctx| {
            let root = lower_expression_body(ctx, &node);
            if class_ref {
                assert!(
                    matches!(&ctx.exprs[root], Expr::ClassRef(ClassRefTarget::Type(TypeRef::Named { name, .. })) if name.as_str() == "Receiver")
                );
            } else {
                assert!(
                    matches!(&ctx.exprs[root], Expr::MethodRef { receiver: None, type_ref: Some(TypeRef::Named { name, .. }), method_name, .. }
                    if name.as_str() == "Receiver" && method_name == "method")
                );
            }
            assert_eq!(ctx.exprs.len(), 1);
        });
    }
}

#[test]
fn empty_literal_node_recovers_missing_instead_of_null() {
    let empty = tree(SyntaxKind::KT_LITERAL_EXPR, |_| {});
    let null = tree(SyntaxKind::KT_LITERAL_EXPR, |builder| {
        builder.token(raw(SyntaxKind::KT_NULL_KW), "null");
    });
    with_ctx(|ctx| {
        let missing = lower_expression_body(ctx, &empty);
        assert!(matches!(ctx.exprs[missing], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[missing].as_ref().unwrap();
        assert_eq!(ptr.kind(), SyntaxKind::KT_LITERAL_EXPR);
        assert_eq!(ptr.range, empty.text_range());
        assert_eq!(ctx.source_map.expr_map.get(ptr), Some(&missing));
        let literal = lower_expression_body(ctx, &null);
        assert!(matches!(
            ctx.exprs[literal],
            Expr::Literal(Literal {
                kind: LiteralKind::Null
            })
        ));
    });
}

#[test]
fn recovered_labeled_property_retains_its_initializer_or_missing_value() {
    for (source, has_value) in [
        ("fun f() = here@ val x: Int = 7", true),
        ("fun f() = here@ val x: Int", false),
    ] {
        let function = crate::synthetic_lowering::syntax(source, SyntaxKind::KT_FUN_DECL);
        with_ctx(|ctx| {
            let before = ctx.scope_depth();
            let (_, root) =
                vlie_hir_lower_kotlin::lower_kotlin_member(ctx, &function, true, None, || None);
            let root = root.expect("recovered expression body");
            assert_eq!(ctx.scope_depth(), before);
            assert!(ctx.bindings.is_empty());
            assert!(ctx.named_labels.is_empty());
            assert!(ctx.pending_label.is_none());
            assert_eq!(ctx.labels.iter().next().unwrap().1.name.as_str(), "here");
            if has_value {
                assert!(matches!(
                    ctx.exprs[root],
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(7)
                    })
                ));
            } else {
                assert!(matches!(ctx.exprs[root], Expr::Missing));
                let ptr = ctx.source_map.expr_map_back[root]
                    .as_ref()
                    .expect("missing initializer pointer");
                assert_eq!(ptr.kind(), SyntaxKind::KT_LABELED_EXPR);
                assert_eq!(ctx.source_map.expr_map.get(ptr), None);
            }
        });
    }
}

#[test]
fn when_entry_without_body_keeps_following_arm_and_missing_pointer() {
    let node = tree(SyntaxKind::KT_WHEN_EXPR, |builder| {
        builder.token(raw(SyntaxKind::KT_WHEN_KW), "when");
        builder.token(raw(SyntaxKind::L_BRACE), "{");
        builder.start_node(raw(SyntaxKind::KT_WHEN_ENTRY));
        builder.start_node(raw(SyntaxKind::KT_WHEN_CONDITION));
        builder.start_node(raw(SyntaxKind::KT_LITERAL_EXPR));
        builder.token(raw(SyntaxKind::KT_TRUE_KW), "true");
        builder.finish_node();
        builder.finish_node();
        builder.token(raw(SyntaxKind::ARROW), "->");
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::KT_WHEN_ENTRY));
        builder.token(raw(SyntaxKind::KT_ELSE_KW), "else");
        builder.token(raw(SyntaxKind::ARROW), "->");
        literal(builder, "7");
        builder.finish_node();
        builder.token(raw(SyntaxKind::R_BRACE), "}");
    });
    with_ctx(|ctx| {
        let before = ctx.scope_depth();
        let root = lower_expression_body(ctx, &node);
        assert_eq!(ctx.scope_depth(), before);
        let Expr::Match { arms, .. } = &ctx.exprs[root] else {
            panic!("expected when match")
        };
        let [first, second] = &**arms else {
            panic!("two arms")
        };
        assert!(
            matches!(ctx.pats[first.pat], Pat::Literal(value) if matches!(ctx.exprs[value], Expr::Literal(Literal { kind: LiteralKind::Bool(true) })))
        );
        assert!(matches!(ctx.exprs[first.body], Expr::Missing));
        let ptr = ctx.source_map.expr_map_back[first.body]
            .as_ref()
            .expect("missing arm body pointer");
        assert_eq!(ptr.kind(), SyntaxKind::KT_WHEN_ENTRY);
        assert_eq!(ctx.source_map.expr_map.get(ptr), None);
        assert_eq!(ctx.pats[second.pat], Pat::Wild);
        assert!(matches!(
            ctx.exprs[second.body],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(7)
            })
        ));
    });
}
