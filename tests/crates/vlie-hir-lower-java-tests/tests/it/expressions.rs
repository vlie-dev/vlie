// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_lower_java::lower_detached_java_expression;
use vlie_hir_model::{
    BinaryOp, BodyWithSourceMap, Expr, ExprId, FunctionLoc, ItemLoc, Literal, LiteralKind, Pat,
    UnaryOp,
};
use vlie_item_tree::{PrimitiveType, TypeRef};
use vlie_syntax_kind::SyntaxKind;

use crate::common::{JavaCase, int_value, return_expression, source_text};

fn with_expression(
    expression: &str,
    check: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, ExprId<'db>),
) {
    let source = format!("class C {{ Object f() {{ return {expression}; }} }}");
    let case = JavaCase::new(&source);
    let body = case.lower_method("f");
    check(&body, return_expression(&body));
}

#[test]
fn binary_operators_keep_their_own_kind_and_operand_order() {
    for (spelling, expected) in [
        ("+", BinaryOp::Add),
        ("-", BinaryOp::Sub),
        ("*", BinaryOp::Mul),
        ("/", BinaryOp::Div),
        ("%", BinaryOp::Mod),
        ("&", BinaryOp::BitAnd),
        ("|", BinaryOp::BitOr),
        ("^", BinaryOp::Xor),
        ("<<", BinaryOp::Shl),
        (">>", BinaryOp::Shr),
        (">>>", BinaryOp::UShr),
        ("&&", BinaryOp::And),
        ("||", BinaryOp::Or),
        ("==", BinaryOp::Eq),
        ("!=", BinaryOp::Ne),
        ("<", BinaryOp::Lt),
        (">", BinaryOp::Gt),
        ("<=", BinaryOp::Le),
        (">=", BinaryOp::Ge),
    ] {
        with_expression(&format!("1 {spelling} 2"), |body, id| {
            let Expr::BinaryOp { lhs, rhs, op } = body.body.exprs[id] else {
                panic!("expected a binary operation for {spelling}");
            };
            assert_eq!(op, expected);
            assert_eq!(int_value(body, lhs), 1);
            assert_eq!(int_value(body, rhs), 2);
        });
    }
}

#[test]
fn compound_assignments_preserve_operator_and_both_operands() {
    for (spelling, expected) in [
        ("+=", BinaryOp::Add),
        ("-=", BinaryOp::Sub),
        ("*=", BinaryOp::Mul),
        ("/=", BinaryOp::Div),
        ("%=", BinaryOp::Mod),
        ("&=", BinaryOp::BitAnd),
        ("|=", BinaryOp::BitOr),
        ("^=", BinaryOp::Xor),
        ("<<=", BinaryOp::Shl),
        (">>=", BinaryOp::Shr),
        (">>>=", BinaryOp::UShr),
    ] {
        with_expression(&format!("x {spelling} 3"), |body, id| {
            let Expr::CompoundAssign { target, value, op } = body.body.exprs[id] else {
                panic!("expected a compound assignment for {spelling}");
            };
            assert_eq!(op, expected);
            assert!(matches!(&body.body.exprs[target], Expr::Path(p) if p.segments[0] == "x"));
            assert_eq!(int_value(body, value), 3);
        });
    }
    with_expression("x = 3", |body, id| {
        let Expr::Assign { target, value } = body.body.exprs[id] else {
            panic!("expected a simple assignment");
        };
        assert!(matches!(&body.body.exprs[target], Expr::Path(p) if p.segments[0] == "x"));
        assert_eq!(int_value(body, value), 3);
    });
}

#[test]
fn unary_operators_and_increment_forms_keep_their_own_kind() {
    for (text, expected) in [
        ("+1", UnaryOp::Plus),
        ("-1", UnaryOp::Neg),
        ("!1", UnaryOp::Not),
        ("~1", UnaryOp::BitNot),
    ] {
        with_expression(text, |body, id| {
            let Expr::UnaryOp { expr, op } = body.body.exprs[id] else {
                panic!("expected a unary operation");
            };
            assert_eq!(op, expected);
            assert_eq!(int_value(body, expr), 1);
        });
    }
    for (text, expected) in [("++x", 0), ("--x", 1), ("x++", 2), ("x--", 3)] {
        with_expression(text, |body, id| {
            let (kind, target) = match body.body.exprs[id] {
                Expr::PreIncrement { target } => (0, target),
                Expr::PreDecrement { target } => (1, target),
                Expr::PostIncrement { target } => (2, target),
                Expr::PostDecrement { target } => (3, target),
                _ => panic!("expected increment or decrement"),
            };
            assert_eq!(kind, expected);
            assert!(matches!(&body.body.exprs[target], Expr::Path(p) if p.segments[0] == "x"));
        });
    }
}

#[test]
fn left_associative_binary_chain_keeps_its_tree() {
    with_expression("1 - 2 - 3", |body, id| {
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Sub,
        } = body.body.exprs[id]
        else {
            panic!("outer subtraction");
        };
        assert_eq!(int_value(body, rhs), 3);
        let Expr::BinaryOp {
            lhs,
            rhs,
            op: BinaryOp::Sub,
        } = body.body.exprs[lhs]
        else {
            panic!("inner subtraction");
        };
        assert_eq!(int_value(body, lhs), 1);
        assert_eq!(int_value(body, rhs), 2);
    });
}

#[test]
fn literal_tokens_keep_their_kind_and_value() {
    for (text, expected) in [
        ("0x2a", LiteralKind::Int(42)),
        ("0b1010", LiteralKind::Int(10)),
        ("052", LiteralKind::Int(42)),
        ("42L", LiteralKind::Long(42)),
        ("1.25F", LiteralKind::Float(1.25)),
        ("1.25", LiteralKind::Double(1.25)),
        ("'a'", LiteralKind::Char(u16::from(b'a'))),
        ("true", LiteralKind::Bool(true)),
        ("false", LiteralKind::Bool(false)),
        ("null", LiteralKind::Null),
    ] {
        with_expression(text, |body, id| {
            let Expr::Literal(Literal { kind }) = &body.body.exprs[id] else {
                panic!("expected a literal");
            };
            assert_eq!(kind, &expected, "{text}");
        });
    }
}

#[test]
fn parentheses_keep_the_outer_range_but_no_extra_hir_expression() {
    let source = "class C { int f() { return ((42)); } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let value = return_expression(&body);
    assert_eq!(int_value(&body, value), 42);
    assert_eq!(
        source_text(source, *body.source_map.parenthesized.get(&value).unwrap()).trim(),
        "((42))"
    );
    assert_eq!(body.body.exprs.len(), 3); // literal, return, block
}

#[test]
fn calls_keep_receiver_explicit_type_arguments_and_argument_order() {
    with_expression("receiver.<String>m(1, 2)", |body, id| {
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            type_args,
            arg_names,
            outer: None,
        } = &body.body.exprs[id]
        else {
            panic!("expected a method call with a receiver");
        };
        assert_eq!(method_name, "m");
        assert!(
            matches!(&body.body.exprs[*receiver], Expr::Path(path) if path.segments[0] == "receiver")
        );
        assert_eq!(
            args.iter()
                .map(|&arg| int_value(body, arg))
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(arg_names.as_ref(), [None, None]);
        assert!(
            matches!(type_args.as_ref(), [TypeRef::Named { name, .. }] if name.as_str() == "String")
        );
    });
    with_expression("m()", |body, id| {
        assert!(
            matches!(&body.body.exprs[id], Expr::Call {receiver: None, outer: None, method_name, args, type_args, ..} if method_name == "m" && args.is_empty() && type_args.is_empty())
        );
    });
}

#[test]
fn qualified_constructions_keep_the_outer_expression_and_diamond() {
    with_expression("outer.new Inner<>(1, 2)", |body, id| {
        let Expr::New {
            outer: Some(outer),
            args,
            diamond: true,
            type_ref,
            ..
        } = &body.body.exprs[id]
        else {
            panic!("expected qualified diamond construction");
        };
        assert!(
            matches!(&body.body.exprs[*outer], Expr::Path(path) if path.segments[0] == "outer")
        );
        assert!(matches!(type_ref, TypeRef::Named { name, .. } if name.as_str() == "Inner"));
        assert_eq!(
            args.iter()
                .map(|&arg| int_value(body, arg))
                .collect::<Vec<_>>(),
            [1, 2]
        );
    });
    with_expression("new Inner()", |body, id| {
        assert!(matches!(
            &body.body.exprs[id],
            Expr::New {
                outer: None,
                diamond: false,
                ..
            }
        ));
    });
}

#[test]
fn anonymous_classes_keep_members_without_lowering_their_bodies() {
    with_expression(
        "outer.new Inner(1) { int field = 8; void run() { m(); } class Nested {} }",
        |body, id| {
            let Expr::NewAnonymous {
                args,
                outer: Some(outer),
                ..
            } = &body.body.exprs[id]
            else {
                panic!("expected anonymous creation");
            };
            assert!(
                matches!(&body.body.exprs[*outer], Expr::Path(path) if path.segments[0] == "outer")
            );
            assert_eq!(int_value(body, args[0]), 1);
            let [class] = body.body.anonymous_classes.as_ref() else {
                panic!("one anonymous class");
            };
            assert!(class.qualified);
            assert_eq!(class.methods[0].name, "run");
            assert_eq!(class.bodies.fields[0].name, "field");
            let [nested] = body.body.local_classes.as_ref() else {
                panic!("one nested member");
            };
            assert_eq!(nested.name, "Nested");
            assert_eq!(nested.parent_anonymous_index, Some(0));
            assert!(!body.body.exprs.iter().any(
                |(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name == "m")
            ));
        },
    );
}

#[test]
fn array_dimensions_and_initializers_are_distinct() {
    with_expression("new int[2][3][]", |body, id| {
        let Expr::ArrayNew {
            element_type,
            dimensions,
            initializer: None,
        } = &body.body.exprs[id]
        else {
            panic!("expected sized array");
        };
        assert_eq!(
            dimensions
                .iter()
                .map(|&dim| int_value(body, dim))
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert!(
            matches!(element_type, TypeRef::Array { element, .. } if **element == TypeRef::Primitive(PrimitiveType::Int))
        );
    });
    with_expression("new int[] {1, 2}", |body, id| {
        let Expr::ArrayNew {
            dimensions,
            initializer: Some(init),
            ..
        } = &body.body.exprs[id]
        else {
            panic!("expected array initializer");
        };
        assert!(dimensions.is_empty());
        let Expr::ArrayInit { elements, .. } = &body.body.exprs[*init] else {
            panic!("expected initializer expression");
        };
        assert_eq!(
            elements
                .iter()
                .map(|&el| int_value(body, el))
                .collect::<Vec<_>>(),
            [1, 2]
        );
    });
}

#[test]
fn method_reference_distinguishes_constructor_type_and_expression_receiver() {
    with_expression("int[]::new", |body, id| {
        let Expr::MethodRef {
            receiver: None,
            type_ref: Some(TypeRef::Array { element, .. }),
            method_name,
            ..
        } = &body.body.exprs[id]
        else {
            panic!("array constructor reference");
        };
        assert_eq!(method_name, "new");
        assert_eq!(**element, TypeRef::Primitive(PrimitiveType::Int));
    });
    with_expression("this::run", |body, id| {
        let Expr::MethodRef {
            receiver: Some(recv),
            type_ref: None,
            method_name,
            ..
        } = &body.body.exprs[id]
        else {
            panic!("expression method reference");
        };
        assert_eq!(method_name, "run");
        assert!(matches!(
            &body.body.exprs[*recv],
            Expr::This { qualifier: None }
        ));
    });
}

#[test]
fn lambda_parameters_record_types_and_mutability_in_the_lambda_scope() {
    with_expression("(final int x, int y) -> x + y", |body, id| {
        let Expr::Lambda {
            params,
            param_types,
            body: result,
            ..
        } = &body.body.exprs[id]
        else {
            panic!("lambda");
        };
        assert_eq!(
            param_types.as_ref(),
            [
                Some(TypeRef::Primitive(PrimitiveType::Int)),
                Some(TypeRef::Primitive(PrimitiveType::Int))
            ]
        );
        assert_eq!(params.len(), 2);
        let Pat::Bind { binding: first, .. } = body.body.pats[params[0]] else {
            panic!("first lambda binding");
        };
        let Pat::Bind {
            binding: second, ..
        } = body.body.pats[params[1]]
        else {
            panic!("second lambda binding");
        };
        assert!(!body.body.bindings[first].is_mutable);
        assert!(body.body.bindings[second].is_mutable);
        assert_eq!(body.scopes.local_named(*result, "x"), Some(first));
        assert_eq!(body.scopes.local_named(*result, "y"), Some(second));
    });
}

#[test]
fn detached_expression_has_its_own_syntax_sites_and_no_method_bindings() {
    let owner = JavaCase::new("class C { void f(int old) { int local = 1; } }");
    let value = JavaCase::new("class D { Object g() { return make((2)); } }");
    let node = value
        .root()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CALL_EXPR)
        .unwrap();
    let db = owner.db.db();
    let func = FunctionLoc::of_member(db, owner.id, ItemLoc::top_level(0), 0);
    let detached = lower_detached_java_expression(db, func, &node);
    let root = detached.body.body.body_expr.unwrap();
    let Expr::Call {
        method_name, args, ..
    } = &detached.body.body.exprs[root]
    else {
        panic!("detached call");
    };
    assert_eq!(method_name, "make");
    assert!(detached.body.body.params.is_empty());
    assert!(detached.body.body.bindings.is_empty());
    assert_eq!(detached.body.scopes.local_named(root, "old"), None);
    assert_eq!(
        source_text(
            "class D { Object g() { return make((2)); } }",
            detached
                .sites
                .java()
                .argument_site(&args[0])
                .unwrap()
                .range_in_body()
        ),
        "(2)"
    );
}

#[test]
fn class_literals_and_qualified_keywords_keep_the_written_types_and_names() {
    with_expression("String.class", |body, id| {
        assert!(
            matches!(&body.body.exprs[id], Expr::ClassLiteral(TypeRef::Named { name, .. }) if name.as_str() == "String")
        );
    });
    with_expression("int.class", |body, id| {
        assert!(matches!(
            &body.body.exprs[id],
            Expr::ClassLiteral(TypeRef::Primitive(PrimitiveType::Int))
        ));
    });
    with_expression("Outer.this", |body, id| {
        assert!(
            matches!(&body.body.exprs[id], Expr::This { qualifier: Some(name) } if name == "Outer")
        );
    });
    with_expression("Outer.super.field", |body, id| {
        let Expr::FieldAccess { receiver, name } = &body.body.exprs[id] else {
            panic!("field access");
        };
        assert_eq!(name, "field");
        assert!(
            matches!(&body.body.exprs[*receiver], Expr::Super { qualifier: Some(name), supertype: None } if name == "Outer")
        );
    });
}

#[test]
fn array_access_preserves_receiver_index_and_selection_token() {
    let source = "class C { int f(int[] a) { return a[2]; } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let id = return_expression(&body);
    let Expr::Index { base, index } = body.body.exprs[id] else {
        panic!("array access");
    };
    assert!(matches!(&body.body.exprs[base], Expr::Path(p) if p.segments[0] == "a"));
    assert_eq!(int_value(&body, index), 2);
    assert_eq!(
        source_text(
            source,
            *body.source_map.selection_site_in_body(&id).unwrap()
        ),
        "["
    );
}

#[test]
fn ternary_pattern_binding_is_visible_only_in_the_correct_branch() {
    with_expression("o instanceof String s ? use(s) : use(s)", |body, id| {
        let Expr::If {
            condition,
            then_branch,
            else_branch: Some(other),
        } = body.body.exprs[id]
        else {
            panic!("conditional expression");
        };
        let Expr::TypeCheck {
            binding: Some(binding),
            ..
        } = body.body.exprs[condition]
        else {
            panic!("pattern condition");
        };
        assert_eq!(body.scopes.local_named(then_branch, "s"), Some(binding));
        assert_eq!(body.scopes.local_named(other, "s"), None);
    });
}

#[test]
fn mixed_lambda_parameter_styles_keep_explicit_parameter_and_recover_missing_one() {
    with_expression("(int x, y) -> x", |body, id| {
        let Expr::Lambda {
            params,
            param_types,
            ..
        } = &body.body.exprs[id]
        else {
            panic!("lambda");
        };
        assert_eq!(params.len(), 2);
        assert!(matches!(body.body.pats[params[0]], Pat::Bind { .. }));
        assert!(matches!(body.body.pats[params[1]], Pat::Missing));
        assert_eq!(
            param_types.as_ref(),
            [Some(TypeRef::Primitive(PrimitiveType::Int)), None]
        );
        assert!(body.source_map.pat_map_back[params[1]].is_some());
    });
}
