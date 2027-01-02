// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression driver, leaf lowering and operator classification.

use crate::synthetic_lowering::lower_expression_body;
use vlie_hir_model::{BinaryOp, ClassRefTarget, Expr, Literal, LiteralKind, UnaryOp};
use vlie_item_tree::TypeRef;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{syntax, with_ctx, with_expression};

#[test]
fn literal_kind_preserves_value_and_suffix() {
    for (source, expected) in [
        ("0x21", LiteralKind::Int(33)),
        ("0b1010L", LiteralKind::Long(10)),
        ("4294967296u", LiteralKind::UInt(4_294_967_296)),
        ("18446744073709551615uL", LiteralKind::ULong(u64::MAX)),
        ("1.25f", LiteralKind::Float(1.25)),
        ("2.5e1", LiteralKind::Double(25.0)),
        ("'\\n'", LiteralKind::Char(10)),
        ("true", LiteralKind::Bool(true)),
        ("false", LiteralKind::Bool(false)),
        ("null", LiteralKind::Null),
    ] {
        with_expression(source, |result, id| {
            assert!(
                matches!(&result.body.exprs[id], Expr::Literal(Literal { kind }) if *kind == expected),
                "{source}"
            );
            assert!(!result.body.overflowing_literals.contains(&id), "{source}");
        });
    }
}

#[test]
fn overflowing_integer_is_marked_in_the_body() {
    for source in ["9223372036854775808", "18446744073709551616uL"] {
        with_expression(source, |result, id| {
            assert!(matches!(result.body.exprs[id], Expr::Literal(_)));
            assert!(result.body.overflowing_literals.contains(&id), "{source}");
        });
    }
}

#[test]
fn binary_operator_keeps_operands_in_source_order() {
    for (operator, expected) in [
        ("+", BinaryOp::Add),
        ("-", BinaryOp::Sub),
        ("*", BinaryOp::Mul),
        ("/", BinaryOp::Div),
        ("%", BinaryOp::Mod),
        ("&&", BinaryOp::And),
        ("||", BinaryOp::Or),
        ("==", BinaryOp::Eq),
        ("===", BinaryOp::RefEq),
        ("!=", BinaryOp::Ne),
        ("!==", BinaryOp::RefNe),
        ("<", BinaryOp::Lt),
        (">", BinaryOp::Gt),
        ("<=", BinaryOp::Le),
        (">=", BinaryOp::Ge),
        ("in", BinaryOp::In),
        ("!in", BinaryOp::NotIn),
    ] {
        with_expression(&format!("left {operator} right"), |result, id| {
            let Expr::BinaryOp { lhs, rhs, op } = result.body.exprs[id] else {
                panic!("expected binary operator {operator}");
            };
            assert_eq!(op, expected);
            assert!(matches!(&result.body.exprs[lhs], Expr::Path(p) if p.segments[0] == "left"));
            assert!(matches!(&result.body.exprs[rhs], Expr::Path(p) if p.segments[0] == "right"));
        });
    }
}

#[test]
fn left_associative_chain_and_parentheses_preserve_tree_shape() {
    with_expression("1 - 2 - 3", |result, root| {
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Sub,
        } = result.body.exprs[root]
        else {
            panic!("expected subtraction");
        };
        assert!(matches!(
            result.body.exprs[rhs],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(3)
            })
        ));
        assert!(matches!(
            result.body.exprs[lhs],
            Expr::BinaryOp {
                op: BinaryOp::Sub,
                ..
            }
        ));
    });
    with_expression("1 - (2 - 3)", |result, root| {
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Sub,
        } = result.body.exprs[root]
        else {
            panic!("expected subtraction");
        };
        assert!(matches!(
            result.body.exprs[lhs],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(
            result.body.exprs[rhs],
            Expr::BinaryOp {
                op: BinaryOp::Sub,
                ..
            }
        ));
    });
}

#[test]
fn unary_operators_are_distinct() {
    for (source, expected) in [
        ("+x", UnaryOp::Plus),
        ("-x", UnaryOp::Neg),
        ("!x", UnaryOp::Not),
    ] {
        with_expression(source, |result, root| {
            let Expr::UnaryOp { expr, op } = result.body.exprs[root] else {
                panic!("expected unary operator");
            };
            assert_eq!(op, expected);
            assert!(matches!(&result.body.exprs[expr], Expr::Path(p) if p.segments[0] == "x"));
        });
    }
}

#[test]
fn increments_and_null_assertion_keep_their_own_variants() {
    with_expression("++x", |r, id| {
        assert!(matches!(r.body.exprs[id], Expr::PreIncrement { .. }));
    });
    with_expression("--x", |r, id| {
        assert!(matches!(r.body.exprs[id], Expr::PreDecrement { .. }));
    });
    with_expression("x++", |r, id| {
        assert!(matches!(r.body.exprs[id], Expr::PostIncrement { .. }));
    });
    with_expression("x--", |r, id| {
        assert!(matches!(r.body.exprs[id], Expr::PostDecrement { .. }));
    });
    with_expression("x!!", |r, id| {
        let Expr::NotNullAssert(target) = r.body.exprs[id] else {
            panic!("expected not-null assertion");
        };
        assert!(matches!(&r.body.exprs[target], Expr::Path(p) if p.segments[0] == "x"));
    });
}

#[test]
fn cast_and_type_test_preserve_type_and_flags() {
    for (keyword, expected_safe) in [("as", false), ("as?", true)] {
        with_expression(&format!("x {keyword} String"), |r, root| {
            assert!(matches!(&r.body.exprs[root],
                Expr::Cast { target_type: TypeRef::Named { name, .. }, safe, .. }
                    if name.as_str() == "String" && *safe == expected_safe));
        });
    }
    for (keyword, expected_negated) in [("is", false), ("!is", true)] {
        with_expression(&format!("x {keyword} String"), |r, root| {
            assert!(matches!(&r.body.exprs[root],
                Expr::TypeCheck { target_type: TypeRef::Named { name, .. }, negated, binding: None, pattern: None, .. }
                    if name.as_str() == "String" && *negated == expected_negated));
        });
    }
}

#[test]
fn elvis_keeps_fallback_separate() {
    with_expression("nullable ?: 42", |r, root| {
        let Expr::Elvis { expr, fallback } = r.body.exprs[root] else {
            panic!("expected Elvis");
        };
        assert!(matches!(&r.body.exprs[expr], Expr::Path(p) if p.segments[0] == "nullable"));
        assert!(matches!(
            r.body.exprs[fallback],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(42)
            })
        ));
    });
}

#[test]
fn ranges_and_infix_calls_have_receiver_and_argument() {
    for (source, expected) in [
        ("a..b", "rangeTo"),
        ("a..<b", "rangeUntil"),
        ("a combine b", "combine"),
    ] {
        with_expression(source, |r, root| {
            let Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                arg_names,
                ..
            } = &r.body.exprs[root]
            else {
                panic!("expected call for {source}");
            };
            assert_eq!(method_name.as_str(), expected);
            assert!(matches!(&r.body.exprs[*receiver], Expr::Path(p) if p.segments[0] == "a"));
            let [arg] = &**args else {
                panic!("expected one argument")
            };
            assert!(matches!(&r.body.exprs[*arg], Expr::Path(p) if p.segments[0] == "b"));
            assert_eq!(arg_names.len(), 1);
            assert!(arg_names[0].is_none());
        });
    }
}

#[test]
fn index_with_multiple_arguments_is_get_call() {
    with_expression("a[1]", |r, id| {
        let Expr::Index { base, index } = r.body.exprs[id] else {
            panic!("expected index");
        };
        assert!(matches!(&r.body.exprs[base], Expr::Path(p) if p.segments[0] == "a"));
        assert!(matches!(
            r.body.exprs[index],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
    });
    with_expression("a[1, 2]", |r, id| {
        let Expr::Call {
            receiver: Some(base),
            method_name,
            args,
            ..
        } = &r.body.exprs[id]
        else {
            panic!("expected get call");
        };
        assert_eq!(method_name.as_str(), "get");
        assert!(matches!(&r.body.exprs[*base], Expr::Path(p) if p.segments[0] == "a"));
        let [first, second] = &**args else {
            panic!("expected two indices")
        };
        assert!(matches!(
            r.body.exprs[*first],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(
            r.body.exprs[*second],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
    });
}

#[test]
fn callable_refs_distinguish_value_type_and_unqualified_target() {
    with_expression("::foo", |r, id| {
        assert!(
            matches!(&r.body.exprs[id], Expr::MethodRef { receiver: None, type_ref: None, method_name, .. } if method_name == "foo")
        );
    });
    with_expression("value::foo", |r, id| {
        assert!(
            matches!(&r.body.exprs[id], Expr::MethodRef { receiver: Some(receiver), type_ref: None, method_name, .. }
            if method_name == "foo" && matches!(&r.body.exprs[*receiver], Expr::Path(p) if p.segments[0] == "value"))
        );
    });
    with_expression("List<String>::size", |r, id| {
        assert!(
            matches!(&r.body.exprs[id], Expr::MethodRef { receiver: None, type_ref: Some(TypeRef::Named { name, type_args, .. }), method_name, .. }
            if method_name == "size" && name.as_str() == "List" && type_args.len() == 1)
        );
    });
    with_expression("List<String>::class", |r, id| {
        assert!(
            matches!(&r.body.exprs[id], Expr::ClassRef(ClassRefTarget::Type(TypeRef::Named { name, type_args, .. }))
            if name.as_str() == "List" && type_args.len() == 1)
        );
    });
    with_expression("value::class", |r, id| {
        assert!(
            matches!(&r.body.exprs[id], Expr::ClassRef(ClassRefTarget::Expr(inner))
            if matches!(&r.body.exprs[*inner], Expr::Path(p) if p.segments[0] == "value"))
        );
    });
}

#[test]
fn string_template_preserves_literal_and_expression_parts() {
    with_expression(r#""A $name ${1 + 2}""#, |r, id| {
        let Expr::StringConcat(parts) = &r.body.exprs[id] else {
            panic!("expected string template")
        };
        let [prefix, name, space, sum] = &**parts else {
            panic!("expected four parts")
        };
        assert!(
            matches!(&r.body.exprs[*prefix], Expr::Literal(Literal { kind: LiteralKind::String(s) }) if s.as_str() == Some("A "))
        );
        assert!(matches!(&r.body.exprs[*name], Expr::Path(p) if p.segments[0] == "name"));
        assert!(
            matches!(&r.body.exprs[*space], Expr::Literal(Literal { kind: LiteralKind::String(s) }) if s.as_str() == Some(" "))
        );
        assert!(matches!(
            r.body.exprs[*sum],
            Expr::BinaryOp {
                op: BinaryOp::Add,
                ..
            }
        ));
        let ptr = r
            .source_map
            .expr_source(*name)
            .and_then(Option::as_ref)
            .expect("name pointer");
        assert_eq!(ptr.kind(), SyntaxKind::STRING_REF);
        assert_eq!(u32::from(ptr.range.len()), 4);
    });
    with_expression(r#""""#, |r, id| {
        let Expr::StringConcat(parts) = &r.body.exprs[id] else {
            panic!("expected empty string template")
        };
        let [empty] = &**parts else {
            panic!("expected one part")
        };
        assert!(
            matches!(&r.body.exprs[*empty], Expr::Literal(Literal { kind: LiteralKind::String(s) }) if s.as_str() == Some(""))
        );
    });
}

#[test]
fn declaration_and_explicit_error_recovery_are_distinct() {
    let declaration = syntax("class Local", SyntaxKind::KT_CLASS_DECL);
    with_ctx(|ctx| {
        let id = lower_expression_body(ctx, &declaration);
        assert!(
            matches!(&ctx.exprs[id], Expr::Block { stmts, tail: None, .. } if stmts.is_empty())
        );
    });
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(crate::synthetic_lowering::raw(SyntaxKind::ERROR));
    builder.finish_node();
    let error = vlie_parse_queries::SyntaxNode::new_root(builder.finish());
    with_ctx(|ctx| {
        let id = lower_expression_body(ctx, &error);
        assert!(matches!(ctx.exprs[id], Expr::Missing));
        assert_eq!(
            ctx.source_map.expr_map_back[id].as_ref().unwrap().kind(),
            SyntaxKind::ERROR
        );
    });
}

#[test]
fn annotated_expression_preserves_inner_and_each_argument() {
    with_expression("@A(1) @B(2) { x }", |r, root| {
        let Expr::Annotated { expr, annotations } = &r.body.exprs[root] else {
            panic!("expected annotated lambda")
        };
        assert!(matches!(r.body.exprs[*expr], Expr::Lambda { .. }));
        let [a, b] = &**annotations else {
            panic!("expected two annotations")
        };
        for (annotation, name, value) in [(a, "A", 1), (b, "B", 2)] {
            assert_eq!(annotation.name.as_str(), name);
            let [argument] = &*annotation.arguments else {
                panic!("expected annotation argument")
            };
            assert!(
                matches!(r.body.exprs[*argument], Expr::Literal(Literal { kind: LiteralKind::Int(actual) }) if actual == value)
            );
        }
    });
}

#[test]
fn receiver_qualifiers_are_preserved_on_this_and_super() {
    with_expression("this@Outer", |r, root| {
        assert!(
            matches!(&r.body.exprs[root], Expr::This { qualifier: Some(name) } if name == "Outer")
        );
    });
    with_expression("super<I>@Outer", |r, root| {
        assert!(
            matches!(&r.body.exprs[root], Expr::Super { qualifier: Some(label), supertype: Some(TypeRef::Named { name, .. }) }
            if label == "Outer" && name.as_str() == "I")
        );
    });
}

#[test]
fn a_collection_literal_lowers_to_array_initialization() {
    with_expression("[1, 2]", |r, root| {
        let Expr::ArrayInit {
            element_type: None,
            elements,
        } = &r.body.exprs[root]
        else {
            panic!("expected array initializer")
        };
        let [first, second] = &**elements else {
            panic!("expected two elements")
        };
        assert!(matches!(
            r.body.exprs[*first],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(
            r.body.exprs[*second],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
    });
}

#[test]
fn safe_and_ordinary_field_access_keep_receiver() {
    with_expression("value.member", |r, root| {
        let Expr::FieldAccess { receiver, name } = &r.body.exprs[root] else {
            panic!("expected field access")
        };
        assert_eq!(name.as_str(), "member");
        assert!(matches!(&r.body.exprs[*receiver], Expr::Path(p) if p.segments[0] == "value"));
        assert!(r.source_map.member_name_in_body(&root).is_some());
    });
}

#[test]
fn spread_remains_an_argument_expression() {
    with_expression("f(*values)", |r, root| {
        let Expr::Call { args, .. } = &r.body.exprs[root] else {
            panic!("expected call")
        };
        let [arg] = &**args else {
            panic!("expected one argument")
        };
        let Expr::Spread(inner) = r.body.exprs[*arg] else {
            panic!("expected spread")
        };
        assert!(matches!(&r.body.exprs[inner], Expr::Path(p) if p.segments[0] == "values"));
    });
}

#[test]
fn nullable_callable_reference_retains_written_receiver_type() {
    for (receiver, member) in [
        ("String?", "orDash"),
        ("List<String>?", "size"),
        ("pkg.Receiver?", "read"),
    ] {
        let written = syntax(&format!("val x: {receiver}"), SyntaxKind::KT_NULLABLE_TYPE);
        let expected = vlie_item_tree::kotlin_type_ref(&written);
        with_expression(&format!("{receiver}::{member}"), |r, root| {
            let Expr::MethodRef {
                receiver: None,
                type_ref: Some(ty),
                method_name,
                ..
            } = &r.body.exprs[root]
            else {
                panic!("expected nullable type receiver: {receiver}");
            };
            assert_eq!(ty, &expected);
            assert_eq!(method_name.as_str(), member);
            assert_eq!(r.body.exprs.len(), 1);
            assert!(r.source_map.member_name_in_body(&root).is_some());
        });
    }
}

#[test]
fn short_this_template_reference_lowers_as_the_receiver() {
    let source = r#"fun String.quoted(): String = "'$this'""#;
    crate::synthetic_lowering::with_function(source, true, |r, _| {
        let root = r.body.body_expr.expect("template");
        let Expr::StringConcat(parts) = &r.body.exprs[root] else {
            panic!("expected template")
        };
        let [first, receiver, last] = &**parts else {
            panic!("three template parts")
        };
        for part in [*first, *last] {
            assert!(
                matches!(&r.body.exprs[part], Expr::Literal(Literal { kind: LiteralKind::String(value) }) if value.as_str() == Some("'"))
            );
        }
        assert!(matches!(
            r.body.exprs[*receiver],
            Expr::This { qualifier: None }
        ));
        let ptr = r
            .source_map
            .expr_source(*receiver)
            .and_then(Option::as_ref)
            .expect("receiver pointer");
        assert_eq!(ptr.kind(), SyntaxKind::STRING_REF);
        let start = u32::from(ptr.range.start()) as usize;
        let end = u32::from(ptr.range.end()) as usize;
        assert_eq!(&source[start..end], "this");
    });
}
