// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public lowering decisions on recovery CSTs, including trees the parser
//! normally wraps with an error child.

use rowan::{GreenNode, GreenToken, NodeOrToken};
use vlie_hir_lower_java::lower_detached_java_expression;
use vlie_hir_model::lower::LoweringCtx;
use vlie_hir_model::{BinaryOp, Expr, ExprId, Literal, LiteralKind, Pat, Stmt, UnaryOp};
use vlie_item_tree::{PrimitiveType, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;
use vlie_syntax_kind::SyntaxKind::*;

use crate::synthetic_lowering::{
    lower_expression, lower_statement, lower_statement_expr, raw, with_ctx,
};

type Element = NodeOrToken<GreenNode, GreenToken>;

fn tok(kind: SyntaxKind, text: &str) -> Element {
    NodeOrToken::Token(GreenToken::new(raw(kind), text))
}

fn node(
    kind: SyntaxKind,
    children: impl IntoIterator<Item = Element, IntoIter: ExactSizeIterator>,
) -> Element {
    NodeOrToken::Node(GreenNode::new(raw(kind), children))
}

fn root(
    kind: SyntaxKind,
    children: impl IntoIterator<Item = Element, IntoIter: ExactSizeIterator>,
) -> SyntaxNode {
    SyntaxNode::new_root(GreenNode::new(raw(kind), children))
}

fn literal(value: &str) -> Element {
    node(LITERAL_EXPR, [tok(INT_LITERAL, value)])
}

fn name(text: &str) -> Element {
    node(NAME_REF, [tok(IDENT, text)])
}

fn assert_missing<'db>(ctx: &LoweringCtx<'db>, id: ExprId<'db>, owner: &SyntaxNode) {
    assert!(matches!(ctx.exprs[id], Expr::Missing));
    let ptr = ctx.source_map.expr_map_back[id]
        .as_ref()
        .expect("mapped recovery expression");
    assert_eq!(ptr.kind, owner.kind());
    assert_eq!(ptr.range, owner.text_range());
}

#[test]
fn operator_with_no_operands_keeps_both_recovery_slots() {
    let syntax = root(BINARY_EXPR, [tok(PLUS, "+")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Add,
        } = ctx.exprs[id]
        else {
            panic!("recognized operator");
        };
        assert_ne!(lhs, rhs);
        assert_missing(ctx, lhs, &syntax);
        assert_missing(ctx, rhs, &syntax);
        assert_eq!(
            ctx.source_map
                .expr_map
                .get(ctx.source_map.expr_map_back[lhs].as_ref().unwrap()),
            Some(&id)
        );
    });
}

#[test]
fn unary_and_postfix_with_no_operand_keep_operator_and_recovery_span() {
    for (syntax, expected) in [
        (root(UNARY_EXPR, [tok(PLUS_PLUS, "++")]), 0),
        (root(UNARY_EXPR, [tok(MINUS_MINUS, "--")]), 1),
        (root(UNARY_EXPR, [tok(BANG, "!")]), 2),
        (root(POSTFIX_EXPR, [tok(PLUS_PLUS, "++")]), 3),
        (root(POSTFIX_EXPR, [tok(MINUS_MINUS, "--")]), 4),
    ] {
        with_ctx(|ctx| {
            let id = lower_expression(ctx, &syntax);
            let (kind, operand) = match ctx.exprs[id] {
                Expr::PreIncrement { target } => (0, target),
                Expr::PreDecrement { target } => (1, target),
                Expr::UnaryOp {
                    expr,
                    op: UnaryOp::Not,
                } => (2, expr),
                Expr::PostIncrement { target } => (3, target),
                Expr::PostDecrement { target } => (4, target),
                _ => panic!("operator preserved"),
            };
            assert_eq!(kind, expected);
            assert_missing(ctx, operand, &syntax);
        });
    }
}

#[test]
fn nested_empty_parentheses_record_outer_parenthesized_range() {
    let syntax = root(
        PAREN_EXPR,
        [
            tok(L_PAREN, "("),
            node(PAREN_EXPR, [tok(L_PAREN, "("), tok(R_PAREN, ")")]),
            tok(R_PAREN, ")"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        assert_missing(ctx, id, &syntax.first_child().unwrap());
        assert_eq!(ctx.source_map.parenthesized[&id], syntax.text_range());
    });
}

#[test]
fn recovery_assignment_keeps_separate_target_and_value_slots() {
    let syntax = root(ASSIGN_EXPR, [tok(STAR_EQ, "*=")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::CompoundAssign {
            target,
            value,
            op: BinaryOp::Mul,
        } = ctx.exprs[id]
        else {
            panic!("compound assignment");
        };
        assert_ne!(target, value);
        assert_missing(ctx, target, &syntax);
        assert_missing(ctx, value, &syntax);
    });
}

#[test]
fn entirely_missing_ternary_operands_keep_three_distinct_slots() {
    let syntax = root(TERNARY_EXPR, [tok(QUESTION, "?"), tok(COLON, ":")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::If {
            condition,
            then_branch,
            else_branch: Some(other),
        } = ctx.exprs[id]
        else {
            panic!("conditional expression");
        };
        assert_ne!(condition, then_branch);
        assert_ne!(condition, other);
        assert_ne!(then_branch, other);
        for operand in [condition, then_branch, other] {
            assert_missing(ctx, operand, &syntax);
        }
        assert_eq!(
            ctx.source_map
                .expr_map
                .get(ctx.source_map.expr_map_back[other].as_ref().unwrap()),
            Some(&id)
        );
    });
}

#[test]
fn missing_cast_operand_and_target_have_distinct_recovery_representations() {
    let syntax = root(CAST_EXPR, [tok(L_PAREN, "("), tok(R_PAREN, ")")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::Cast {
            expr,
            target_type: TypeRef::Error,
            safe: false,
        } = ctx.exprs[id]
        else {
            panic!("cast with error type");
        };
        assert_missing(ctx, expr, &syntax);
    });
}

#[test]
fn missing_instanceof_operand_is_mapped_and_type_is_recovered() {
    let syntax = root(INSTANCEOF_EXPR, [tok(INSTANCEOF_KW, "instanceof")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::TypeCheck {
            expr,
            target_type: TypeRef::Error,
            binding: None,
            pattern: None,
            ..
        } = ctx.exprs[id]
        else {
            panic!("instanceof recovery");
        };
        assert_missing(ctx, expr, &syntax);
    });
}

#[test]
fn empty_if_and_loop_statements_keep_recovery_children() {
    for (kind, token, text) in [
        (IF_STMT, IF_KW, "if"),
        (WHILE_STMT, WHILE_KW, "while"),
        (DO_WHILE_STMT, DO_KW, "do"),
    ] {
        let syntax = root(kind, [tok(token, text)]);
        with_ctx(|ctx| {
            let id = lower_statement_expr(ctx, &syntax);
            let missing: Vec<_> = ctx
                .exprs
                .iter()
                .filter_map(|(id, expr)| matches!(expr, Expr::Missing).then_some(id))
                .collect();
            assert_eq!(missing.len(), 2);
            for id in missing {
                assert_missing(ctx, id, &syntax);
            }
            match kind {
                IF_STMT => assert!(matches!(
                    ctx.exprs[id],
                    Expr::If {
                        else_branch: None,
                        ..
                    }
                )),
                WHILE_STMT => assert!(matches!(ctx.exprs[id], Expr::Loop { step: None, .. })),
                DO_WHILE_STMT => assert!(matches!(ctx.exprs[id], Expr::Loop { step: Some(_), .. })),
                _ => unreachable!(),
            }
        });
    }
}

#[test]
fn malformed_empty_for_is_one_mapped_missing_expression() {
    let syntax = root(
        FOR_STMT,
        [tok(FOR_KW, "for"), tok(L_PAREN, "("), tok(R_PAREN, ")")],
    );
    with_ctx(|ctx| {
        let expr = lower_statement_expr(ctx, &syntax);
        assert_missing(ctx, expr, &syntax);
        assert_eq!(
            ctx.exprs
                .iter()
                .filter(|(_, e)| matches!(e, Expr::Missing))
                .count(),
            1
        );
    });
}

#[test]
fn absent_throw_and_assert_values_stay_at_the_statement_span() {
    let throw = root(THROW_STMT, [tok(THROW_KW, "throw")]);
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &throw);
        let Expr::Throw(value) = ctx.exprs[id] else {
            panic!("throw expression");
        };
        assert_missing(ctx, value, &throw);
    });
    let assertion = root(ASSERT_STMT, [tok(ASSERT_KW, "assert")]);
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &assertion);
        let Expr::Assert {
            condition,
            message: None,
        } = ctx.exprs[id]
        else {
            panic!("assert expression");
        };
        assert_missing(ctx, condition, &assertion);
    });
}

#[test]
fn absent_synchronized_lock_and_body_are_both_recovered() {
    let syntax = root(SYNCHRONIZED_STMT, [tok(SYNCHRONIZED_KW, "synchronized")]);
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        let Expr::Synchronized { lock, body } = ctx.exprs[id] else {
            panic!("synchronized expression");
        };
        assert_ne!(lock, body);
        assert_missing(ctx, lock, &syntax);
        assert_missing(ctx, body, &syntax);
    });
}

#[test]
fn empty_try_keeps_recovery_body_and_no_fake_clauses() {
    let syntax = root(TRY_STMT, [tok(TRY_KW, "try")]);
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        let Expr::Try {
            body,
            ref catches,
            finally: None,
            resource: None,
        } = ctx.exprs[id]
        else {
            panic!("try expression");
        };
        assert!(catches.is_empty());
        assert_missing(ctx, body, &syntax);
    });
}

#[test]
fn missing_lambda_body_keeps_lambda_parameter_and_recovery_pointer() {
    let syntax = root(
        LAMBDA_EXPR,
        [
            node(PARAM_LIST, [node(PARAM, [node(NAME, [tok(IDENT, "x")])])]),
            tok(ARROW, "->"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::Lambda {
            ref params, body, ..
        } = ctx.exprs[id]
        else {
            panic!("lambda");
        };
        let [pat] = params.as_ref() else {
            panic!("one lambda parameter");
        };
        assert!(
            matches!(ctx.pats[*pat], Pat::Bind { binding, .. } if ctx.bindings[binding].name == "x")
        );
        assert_missing(ctx, body, &syntax);
    });
}

#[test]
fn method_reference_without_qualifier_preserves_its_method_name() {
    let syntax = root(METHOD_REF_EXPR, [tok(COLON_COLON, "::"), name("run")]);
    let case = crate::common::JavaCase::new("class A { void f() {} }");
    // The name after `::` is never the qualifier, even in a recovery tree.
    let lowered = lower_detached_java_expression(case.db.db(), case.ctx().func, &syntax);
    let id = lowered.body.body.body_expr.expect("method reference");
    assert!(
        matches!(&lowered.body.body.exprs[id], Expr::MethodRef { method_name, receiver: None, type_ref: None, .. } if method_name == "run")
    );
    assert!(
        lowered
            .sites
            .java()
            .method_ref(&id)
            .unwrap()
            .qualifier
            .is_none()
    );
}

#[test]
fn method_reference_primitive_name_encoding_preserves_all_primitive_array_types() {
    for (kind, text, primitive) in [
        (BOOLEAN_KW, "boolean", PrimitiveType::Boolean),
        (BYTE_KW, "byte", PrimitiveType::Byte),
        (SHORT_KW, "short", PrimitiveType::Short),
        (INT_KW, "int", PrimitiveType::Int),
        (LONG_KW, "long", PrimitiveType::Long),
        (FLOAT_KW, "float", PrimitiveType::Float),
        (DOUBLE_KW, "double", PrimitiveType::Double),
        (CHAR_KW, "char", PrimitiveType::Char),
        (VOID_KW, "void", PrimitiveType::Void),
    ] {
        let syntax = root(
            METHOD_REF_EXPR,
            [
                node(
                    NAME_EXPR,
                    [tok(kind, text), tok(L_BRACKET, "["), tok(R_BRACKET, "]")],
                ),
                tok(COLON_COLON, "::"),
                tok(NEW_KW, "new"),
            ],
        );
        with_ctx(|ctx| {
            let id = lower_expression(ctx, &syntax);
            let Expr::MethodRef {
                receiver: None,
                type_ref: Some(TypeRef::Array { ref element, .. }),
                ..
            } = ctx.exprs[id]
            else {
                panic!("primitive array method reference");
            };
            assert_eq!(**element, TypeRef::Primitive(primitive));
        });
    }
}

#[test]
fn wrapped_qualified_type_as_name_keeps_each_selection() {
    let syntax = root(
        NAME_EXPR,
        [node(
            CLASS_TYPE,
            [
                name("a"),
                tok(DOT, "."),
                name("b"),
                tok(DOT, "."),
                name("c"),
            ],
        )],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::FieldAccess { receiver, ref name } = ctx.exprs[id] else {
            panic!("outer selection");
        };
        assert_eq!(name, "c");
        let Expr::FieldAccess {
            receiver: leaf,
            ref name,
        } = ctx.exprs[receiver]
        else {
            panic!("inner selection");
        };
        assert_eq!(name, "b");
        assert!(matches!(&ctx.exprs[leaf], Expr::Path(p) if p.segments.as_ref() == ["a"]));
        assert_eq!(usize::from(ctx.source_map.selection_sites[&id].start()), 3);
        assert_eq!(
            usize::from(ctx.source_map.selection_sites[&receiver].start()),
            1
        );
    });
}

#[test]
fn recovered_type_arguments_encoded_as_names_keep_their_types() {
    let syntax = root(
        CALL_EXPR,
        [
            node(
                TYPE_ARG_LIST,
                [
                    node(TYPE_ARG, [name("First")]),
                    name("Second"),
                    node(PRIMITIVE_TYPE, [tok(INT_KW, "int")]),
                ],
            ),
            name("m"),
            node(ARG_LIST, [literal("9")]),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::Call {
            ref method_name,
            receiver: None,
            ref type_args,
            ref args,
            ..
        } = ctx.exprs[id]
        else {
            panic!("unqualified generic call");
        };
        assert_eq!(method_name, "m");
        let [
            TypeRef::Named { name: first, .. },
            TypeRef::Named { name: second, .. },
            TypeRef::Primitive(PrimitiveType::Int),
        ] = type_args.as_ref()
        else {
            panic!("three type arguments");
        };
        assert_eq!(first.as_str(), "First");
        assert_eq!(second.as_str(), "Second");
        assert!(matches!(
            ctx.exprs[args[0]],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(9)
            })
        ));
    });
}

#[test]
fn flat_local_without_initializer_has_a_let_without_value() {
    let syntax = root(
        LOCAL_VAR_DECL,
        [
            node(PRIMITIVE_TYPE, [tok(INT_KW, "int")]),
            node(NAME, [tok(IDENT, "x")]),
        ],
    );
    with_ctx(|ctx| {
        let block = lower_statement(ctx, &syntax);
        let Expr::Block { ref stmts, .. } = ctx.exprs[block] else {
            panic!("method body");
        };
        let [stmt] = stmts.as_ref() else {
            panic!("one declaration");
        };
        assert!(matches!(
            ctx.stmts[*stmt],
            Stmt::Let {
                initializer: None,
                ..
            }
        ));
    });
}

#[test]
fn recovered_member_selection_distinguishes_missing_receiver_and_missing_name() {
    let missing_receiver = root(FIELD_ACCESS_EXPR, [tok(DOT, "."), tok(IDENT, "field")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &missing_receiver);
        let Expr::FieldAccess { receiver, ref name } = ctx.exprs[id] else {
            panic!("field access");
        };
        assert_eq!(name, "field");
        assert_missing(ctx, receiver, &missing_receiver);
    });
    let missing_name = root(
        FIELD_ACCESS_EXPR,
        [node(NAME_EXPR, [name("base")]), tok(DOT, ".")],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &missing_name);
        let Expr::FieldAccess { receiver, ref name } = ctx.exprs[id] else {
            panic!("field access");
        };
        assert_eq!(name, vlie_hir_model::MISSING_NAME);
        assert!(matches!(&ctx.exprs[receiver], Expr::Path(p) if p.segments.as_ref() == ["base"]));
    });
}

#[test]
fn recovered_call_with_dot_but_no_receiver_keeps_its_name() {
    let syntax = root(CALL_EXPR, [tok(DOT, "."), tok(IDENT, "m")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::Call {
            receiver: Some(receiver),
            ref method_name,
            ref args,
            ..
        } = ctx.exprs[id]
        else {
            panic!("call with recovered receiver");
        };
        assert_eq!(method_name, "m");
        assert!(args.is_empty());
        assert_missing(ctx, receiver, &syntax);
    });
}

#[test]
fn method_reference_without_qualifier_preserves_explicit_type_arguments() {
    let syntax = root(
        METHOD_REF_EXPR,
        [
            tok(COLON_COLON, "::"),
            node(
                TYPE_ARG_LIST,
                [
                    tok(LT, "<"),
                    node(TYPE_ARG, [node(CLASS_TYPE, [name("String")])]),
                    tok(GT, ">"),
                ],
            ),
            name("run"),
        ],
    );
    let case = crate::common::JavaCase::new("class A { void f() {} }");
    let lowered = lower_detached_java_expression(case.db.db(), case.ctx().func, &syntax);
    let id = lowered.body.body.body_expr.expect("method reference");
    let Expr::MethodRef {
        receiver: None,
        type_ref: None,
        ref type_args,
        ref method_name,
    } = lowered.body.body.exprs[id]
    else {
        panic!("method reference with no qualifier");
    };
    assert_eq!(method_name, "run");
    assert!(
        matches!(type_args.as_ref(), [TypeRef::Named { name, .. }] if name.as_str() == "String")
    );
    let sites = lowered.sites.java();
    let reference = sites.method_ref(&id).unwrap();
    assert!(reference.qualifier.is_none());
    assert!(reference.method_type_args);
    assert_eq!(sites.explicit_type_arguments(&id).unwrap().len(), 1);
}

#[test]
fn empty_switch_keeps_missing_selector_and_zero_arms() {
    let syntax = root(SWITCH_STMT, [tok(SWITCH_KW, "switch")]);
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        let Expr::Match {
            scrutinee,
            ref arms,
            is_expression: false,
        } = ctx.exprs[id]
        else {
            panic!("switch statement");
        };
        assert!(arms.is_empty());
        assert_missing(ctx, scrutinee, &syntax);
    });
}

#[test]
fn recovered_resource_without_initializer_and_body_keeps_declaration_and_close() {
    let syntax = root(
        TRY_STMT,
        [
            tok(TRY_KW, "try"),
            node(
                RESOURCE_LIST,
                [node(
                    LOCAL_VAR_DECL,
                    [
                        node(CLASS_TYPE, [name("R")]),
                        node(DECLARATOR, [node(NAME, [tok(IDENT, "r")])]),
                    ],
                )],
            ),
        ],
    );
    with_ctx(|ctx| {
        lower_statement(ctx, &syntax);
        let (pat, initializer) = ctx
            .stmts
            .iter()
            .find_map(|(_, stmt)| match stmt {
                Stmt::Let {
                    pat, initializer, ..
                } => Some((*pat, *initializer)),
                _ => None,
            })
            .expect("resource declaration");
        assert!(initializer.is_none());
        let Pat::Bind { binding, .. } = ctx.pats[pat] else {
            panic!("resource binding");
        };
        assert_eq!(ctx.bindings[binding].name, "r");
        let guarded = ctx
            .exprs
            .iter()
            .find_map(|(_, expr)| match expr {
                Expr::Try {
                    resource: Some(resource),
                    body,
                    finally: Some(_),
                    ..
                } if *resource == binding => Some(*body),
                _ => None,
            })
            .expect("guarded resource body");
        assert_missing(ctx, guarded, &syntax);
        assert!(ctx.source_map.resource_close_targets().any(
            |target| matches!(target, vlie_hir_model::ResourceClose::Declared(b) if *b == binding)
        ));
    });
}

#[test]
fn recovered_catch_without_block_keeps_the_binding_and_missing_clause_body() {
    let syntax = root(
        TRY_STMT,
        [
            tok(TRY_KW, "try"),
            node(BLOCK, [tok(L_BRACE, "{"), tok(R_BRACE, "}")]),
            node(
                CATCH_CLAUSE,
                [
                    tok(CATCH_KW, "catch"),
                    node(CLASS_TYPE, [name("Err")]),
                    node(NAME, [tok(IDENT, "e")]),
                ],
            ),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        let Expr::Try { ref catches, .. } = ctx.exprs[id] else {
            panic!("try expression");
        };
        let [catch] = catches.as_ref() else {
            panic!("one catch clause");
        };
        assert_eq!(ctx.bindings[catch.binding].name, "e");
        let clause = syntax
            .children()
            .find(|node| node.kind() == CATCH_CLAUSE)
            .unwrap();
        assert_missing(ctx, catch.body, &clause);
    });
}

#[test]
fn recovered_expression_statement_without_child_is_a_mapped_missing_expression() {
    let syntax = root(EXPR_STMT, [tok(SEMICOLON, ";")]);
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        assert_missing(ctx, id, &syntax);
    });
}

#[test]
fn recovered_labeled_statement_without_body_keeps_label_and_missing_child() {
    let syntax = root(
        LABELED_STMT,
        [node(NAME, [tok(IDENT, "label")]), tok(COLON, ":")],
    );
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        let Expr::Block {
            label: Some(label),
            ref stmts,
            ..
        } = ctx.exprs[id]
        else {
            panic!("labeled recovered block");
        };
        assert_eq!(ctx.labels[label].name, "label");
        let [stmt] = stmts.as_ref() else {
            panic!("one statement");
        };
        let Stmt::Expr(child) = ctx.stmts[*stmt] else {
            panic!("recovered expression statement");
        };
        assert_missing(ctx, child, &syntax);
    });
}

#[test]
fn recovered_enhanced_for_with_absent_source_and_body_keeps_iteration_shape() {
    let syntax = root(
        FOR_EACH_STMT,
        [
            tok(FOR_KW, "for"),
            tok(L_PAREN, "("),
            node(PRIMITIVE_TYPE, [tok(INT_KW, "int")]),
            tok(COLON, ":"),
            tok(R_PAREN, ")"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        assert!(matches!(ctx.exprs[id], Expr::Block { .. }));
        let missing: Vec<_> = ctx
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::Missing).then_some(id))
            .collect();
        assert_eq!(missing.len(), 2);
        for id in missing {
            assert_missing(ctx, id, &syntax);
        }
        assert_eq!(
            ctx.exprs
                .iter()
                .filter(|(_, e)| matches!(e, Expr::ForEach { .. }))
                .count(),
            2
        );
        assert!(!ctx.exprs.iter().any(|(_, e)| matches!(
            e,
            Expr::ForEach {
                op: vlie_hir_model::ForEachOp::Start,
                ..
            }
        )));
    });
}

#[test]
fn malformed_enum_constant_without_name_or_arguments_reports_at_constant() {
    let syntax = root(
        ENUM_CONSTANT,
        [node(CLASS_BODY, [tok(L_BRACE, "{"), tok(R_BRACE, "}")])],
    );
    with_ctx(|ctx| {
        let id = vlie_hir_lower_java::lower_enum_constant(ctx, &syntax, "E");
        let Expr::NewAnonymous {
            ref args,
            ref base_type,
            ..
        } = ctx.exprs[id]
        else {
            panic!("enum constant creation");
        };
        assert!(args.is_empty());
        assert!(matches!(base_type, TypeRef::Named { name, .. } if name.as_str() == "E"));
        let ptr = ctx.source_map.expr_map_back[id].as_ref().unwrap();
        assert_eq!(ptr.kind, ENUM_CONSTANT);
        assert_eq!(ptr.range, syntax.text_range());
        assert!(!ctx.source_map.invocation_sites.contains_key(&id));
    });
}

#[test]
fn empty_literal_node_recovers_missing_instead_of_null() {
    let syntax = root(LITERAL_EXPR, []);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        assert_missing(ctx, id, &syntax);
    });
}

#[test]
fn recovered_member_name_after_dot_does_not_replace_missing_receiver() {
    let field = root(FIELD_ACCESS_EXPR, [tok(DOT, "."), name("field")]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &field);
        let Expr::FieldAccess { receiver, ref name } = ctx.exprs[id] else {
            panic!("field access");
        };
        assert_eq!(name, "field");
        assert_missing(ctx, receiver, &field);
    });
    let args = || {
        node(
            ARG_LIST,
            [tok(L_PAREN, "("), literal("3"), tok(R_PAREN, ")")],
        )
    };
    for call in [
        root(CALL_EXPR, [tok(DOT, "."), name("run"), args()]),
        root(
            CALL_EXPR,
            [
                node(FIELD_ACCESS_EXPR, [tok(DOT, "."), name("run")]),
                args(),
            ],
        ),
    ] {
        with_ctx(|ctx| {
            let id = lower_expression(ctx, &call);
            let Expr::Call {
                receiver: Some(receiver),
                ref method_name,
                ref args,
                ..
            } = ctx.exprs[id]
            else {
                panic!("call expression");
            };
            assert_eq!(method_name, "run");
            assert_missing(ctx, receiver, &call);
            assert!(matches!(
                ctx.exprs[args[0]],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(3)
                })
            ));
        });
    }
}

#[test]
fn recovered_call_with_no_callee_does_not_invent_an_invocation_name() {
    let syntax = root(
        CALL_EXPR,
        [node(
            ARG_LIST,
            [tok(L_PAREN, "("), literal("3"), tok(R_PAREN, ")")],
        )],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::Call {
            receiver: None,
            ref method_name,
            ref args,
            ..
        } = ctx.exprs[id]
        else {
            panic!("unqualified recovered call");
        };
        assert_eq!(method_name, vlie_hir_model::MISSING_NAME);
        assert!(matches!(
            ctx.exprs[args[0]],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(3)
            })
        ));
    });
    let non_name = root(
        CALL_EXPR,
        [
            literal("9"),
            node(
                ARG_LIST,
                [tok(L_PAREN, "("), literal("3"), tok(R_PAREN, ")")],
            ),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &non_name);
        let Expr::Call {
            receiver: Some(receiver),
            ref method_name,
            ref args,
            ..
        } = ctx.exprs[id]
        else {
            panic!("recovered call with non-name callee");
        };
        assert_eq!(method_name, vlie_hir_model::MISSING_NAME);
        assert!(matches!(
            ctx.exprs[receiver],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(9)
            })
        ));
        assert!(matches!(
            ctx.exprs[args[0]],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(3)
            })
        ));
    });
}

#[test]
fn recovered_array_creation_ends_sized_dimensions_at_the_first_empty_brackets() {
    let syntax = root(
        NEW_ARRAY_EXPR,
        [
            tok(NEW_KW, "new"),
            node(PRIMITIVE_TYPE, [tok(INT_KW, "int")]),
            tok(L_BRACKET, "["),
            literal("2"),
            tok(R_BRACKET, "]"),
            tok(L_BRACKET, "["),
            tok(R_BRACKET, "]"),
            tok(L_BRACKET, "["),
            literal("3"),
            tok(R_BRACKET, "]"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::ArrayNew {
            ref dimensions,
            initializer: None,
            ref element_type,
        } = ctx.exprs[id]
        else {
            panic!("array creation");
        };
        let [dim] = dimensions.as_ref() else {
            panic!("one written dimension before the empty brackets");
        };
        assert!(matches!(
            ctx.exprs[*dim],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
        assert!(
            matches!(element_type, TypeRef::Array { element, .. } if matches!(element.as_ref(), TypeRef::Array { element, .. } if **element == TypeRef::Primitive(PrimitiveType::Int)))
        );
        assert!(!ctx.exprs.iter().any(|(_, expr)| matches!(
            expr,
            Expr::Literal(Literal {
                kind: LiteralKind::Int(3)
            })
        )));
    });
}

#[test]
fn recovered_unsized_array_with_no_initializer_keeps_element_array_depth() {
    let syntax = root(
        NEW_ARRAY_EXPR,
        [
            tok(NEW_KW, "new"),
            node(PRIMITIVE_TYPE, [tok(INT_KW, "int")]),
            tok(L_BRACKET, "["),
            tok(R_BRACKET, "]"),
            tok(L_BRACKET, "["),
            tok(R_BRACKET, "]"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::ArrayNew {
            ref dimensions,
            initializer: None,
            ref element_type,
        } = ctx.exprs[id]
        else {
            panic!("array creation");
        };
        assert!(dimensions.is_empty());
        assert!(
            matches!(element_type, TypeRef::Array { element, .. } if **element == TypeRef::Primitive(PrimitiveType::Int))
        );
    });
}

#[test]
fn incomplete_explicit_type_argument_entries_keep_later_arguments_and_their_indices() {
    let syntax = root(
        CALL_EXPR,
        [
            node(
                TYPE_ARG_LIST,
                [
                    tok(LT, "<"),
                    node(TYPE_ARG, []),
                    tok(COMMA, ","),
                    node(TYPE_ARG, [node(CLASS_TYPE, [name("String")])]),
                    tok(GT, ">"),
                ],
            ),
            name("run"),
            node(ARG_LIST, [tok(L_PAREN, "("), tok(R_PAREN, ")")]),
        ],
    );
    let case = crate::common::JavaCase::new("class A { void f() {} }");
    let lowered = lower_detached_java_expression(case.db.db(), case.ctx().func, &syntax);
    let id = lowered.body.body.body_expr.expect("generic invocation");
    let Expr::Call { ref type_args, .. } = lowered.body.body.exprs[id] else {
        panic!("generic invocation");
    };
    assert!(
        matches!(type_args.as_ref(), [TypeRef::Named { name, .. }] if name.as_str() == "String")
    );
    let sites = lowered.sites.java();
    let [argument] = sites.explicit_type_arguments(&id).unwrap() else {
        panic!("one recoverable type argument");
    };
    assert_eq!(argument.index, 1);
    assert!(matches!(&argument.type_ref, TypeRef::Named { name, .. } if name.as_str() == "String"));
}

#[test]
fn qualified_name_constructor_reference_keeps_type_qualification() {
    let syntax = root(
        METHOD_REF_EXPR,
        [
            node(
                FIELD_ACCESS_EXPR,
                [
                    node(
                        FIELD_ACCESS_EXPR,
                        [node(NAME_EXPR, [name("a")]), tok(DOT, "."), name("b")],
                    ),
                    tok(DOT, "."),
                    name("C"),
                ],
            ),
            tok(COLON_COLON, "::"),
            tok(NEW_KW, "new"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::MethodRef {
            receiver: None,
            type_ref:
                Some(TypeRef::Named {
                    ref qualifier,
                    ref name,
                    ..
                }),
            ref method_name,
            ..
        } = ctx.exprs[id]
        else {
            panic!("type-qualified constructor reference");
        };
        assert_eq!(method_name, "new");
        assert_eq!(name.as_str(), "C");
        assert_eq!(
            qualifier.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
    });
}

#[test]
fn empty_wrapped_type_name_recovers_missing_instead_of_inventing_a_name() {
    let syntax = root(NAME_EXPR, [node(CLASS_TYPE, [])]);
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        assert_missing(ctx, id, &syntax);
    });
}

#[test]
fn malformed_block_and_if_used_as_expressions_preserve_their_children() {
    let block = root(
        BLOCK,
        [
            tok(L_BRACE, "{"),
            node(EXPR_STMT, [literal("9"), tok(SEMICOLON, ";")]),
            tok(R_BRACE, "}"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &block);
        let Expr::Block { ref stmts, .. } = ctx.exprs[id] else {
            panic!("block expression");
        };
        let [stmt] = stmts.as_ref() else {
            panic!("one expression statement");
        };
        let Stmt::Expr(child) = ctx.stmts[*stmt] else {
            panic!("expression statement");
        };
        assert!(matches!(
            ctx.exprs[child],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(9)
            })
        ));
    });
    let syntax = root(
        IF_STMT,
        [
            tok(IF_KW, "if"),
            literal("1"),
            node(
                RETURN_STMT,
                [tok(RETURN_KW, "return"), literal("2"), tok(SEMICOLON, ";")],
            ),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::If {
            condition,
            then_branch,
            else_branch: None,
        } = ctx.exprs[id]
        else {
            panic!("if expression");
        };
        assert!(matches!(
            ctx.exprs[condition],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        let Expr::Return {
            value: Some(value), ..
        } = ctx.exprs[then_branch]
        else {
            panic!("return branch");
        };
        assert!(matches!(
            ctx.exprs[value],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
    });
}

#[test]
fn recovered_for_ignores_nodes_after_an_extra_header_semicolon() {
    let syntax = root(
        FOR_STMT,
        [
            tok(FOR_KW, "for"),
            tok(L_PAREN, "("),
            tok(SEMICOLON, ";"),
            tok(SEMICOLON, ";"),
            node(
                POSTFIX_EXPR,
                [node(NAME_EXPR, [name("i")]), tok(PLUS_PLUS, "++")],
            ),
            tok(SEMICOLON, ";"),
            literal("99"),
            tok(R_PAREN, ")"),
            node(BLOCK, [tok(L_BRACE, "{"), tok(R_BRACE, "}")]),
        ],
    );
    with_ctx(|ctx| {
        lower_statement(ctx, &syntax);
        let step = ctx
            .exprs
            .iter()
            .find_map(|(_, exp)| match exp {
                Expr::Loop {
                    step: Some(step), ..
                } => Some(*step),
                _ => None,
            })
            .unwrap();
        let Expr::Block { ref stmts, .. } = ctx.exprs[step] else {
            panic!("update block");
        };
        let [stmt] = stmts.as_ref() else {
            panic!("only the update between the second and third semicolons");
        };
        let Stmt::Expr(update) = ctx.stmts[*stmt] else {
            panic!("update expression");
        };
        assert!(matches!(ctx.exprs[update], Expr::PostIncrement { .. }));
        assert!(!ctx.exprs.iter().any(|(_, exp)| matches!(
            exp,
            Expr::Literal(Literal {
                kind: LiteralKind::Int(99)
            })
        )));
    });
}

#[test]
fn recovered_annotated_enhanced_for_without_source_still_lowers_annotation_values() {
    let syntax = root(
        FOR_EACH_STMT,
        [
            tok(FOR_KW, "for"),
            tok(L_PAREN, "("),
            node(
                MODIFIER_LIST,
                [node(
                    ANNOTATION,
                    [
                        tok(AT, "@"),
                        name("A"),
                        tok(L_PAREN, "("),
                        node(ANNOTATION_ELEM, [literal("7")]),
                        tok(R_PAREN, ")"),
                    ],
                )],
            ),
            node(PRIMITIVE_TYPE, [tok(INT_KW, "int")]),
            node(NAME, [tok(IDENT, "x")]),
            tok(COLON, ":"),
            tok(R_PAREN, ")"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_statement_expr(ctx, &syntax);
        assert!(matches!(ctx.exprs[id], Expr::Block { .. }));
        let [annotation] = ctx.annotation_values.as_slice() else {
            panic!("one annotation value");
        };
        assert!(matches!(
            ctx.exprs[*annotation],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(7)
            })
        ));
        assert_eq!(
            ctx.exprs
                .iter()
                .filter(|(_, exp)| matches!(exp, Expr::Missing))
                .count(),
            2
        );
    });
}

#[test]
fn malformed_java_annotation_keeps_error_node_and_skips_statement_child() {
    // Recovery element contains both an error and a statement. Only the
    // error is a recoverable annotation value.
    let declaration = root(
        METHOD_DECL,
        [node(
            MODIFIER_LIST,
            [node(
                ANNOTATION,
                [
                    tok(AT, "@"),
                    name("A"),
                    tok(L_PAREN, "("),
                    node(
                        ANNOTATION_ELEM,
                        [
                            node(ERROR, [tok(COMMA, ",")]),
                            node(
                                RETURN_STMT,
                                [tok(RETURN_KW, "return"), literal("1"), tok(SEMICOLON, ";")],
                            ),
                        ],
                    ),
                    tok(R_PAREN, ")"),
                ],
            )],
        )],
    );
    let error = declaration
        .descendants()
        .find(|node| node.kind() == ERROR)
        .unwrap();
    with_ctx(|ctx| {
        vlie_hir_lower_java::lower_on_java(ctx, &declaration);
        assert_eq!(ctx.annotation_values.len(), 1);
        assert_missing(ctx, ctx.annotation_values[0], &error);
        assert!(ctx.stmts.is_empty());
    });
}

#[test]
fn recovered_constructor_reference_does_not_treat_a_post_dot_name_as_qualifier() {
    let syntax = root(
        METHOD_REF_EXPR,
        [
            node(
                FIELD_ACCESS_EXPR,
                [tok(DOT, "."), node(NAME_EXPR, [name("wrong")]), name("C")],
            ),
            tok(COLON_COLON, "::"),
            tok(NEW_KW, "new"),
        ],
    );
    with_ctx(|ctx| {
        let id = lower_expression(ctx, &syntax);
        let Expr::MethodRef {
            receiver: Some(selection),
            type_ref: None,
            ref method_name,
            ..
        } = ctx.exprs[id]
        else {
            panic!("recovered value qualifier")
        };
        assert_eq!(method_name, "new");
        let Expr::FieldAccess { receiver, .. } = ctx.exprs[selection] else {
            panic!("field access")
        };
        assert!(matches!(ctx.exprs[receiver], Expr::Missing));
    });
}
