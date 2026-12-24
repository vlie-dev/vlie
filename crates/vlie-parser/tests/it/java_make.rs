// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::{JavaVersion, SyntaxKind};
use vlie_parser::ast::java::make::*;
use vlie_parser::ast::java::*;
use vlie_parser::{AstNode, ParseMode, parse_java};

fn id(text: &str) -> Identifier {
    Identifier::new(text, JavaVersion::LATEST, NameContext::Type).expect("identifier")
}

fn round_trip(node: &impl AstNode, before: &str, after: &str) {
    let source = format!("{before}{}{after}", node.syntax().text());
    let parsed = parse_java(&source, ParseMode::Full);
    assert!(
        parsed.errors().is_empty(),
        "{source}: {:?}",
        parsed.errors()
    );
    let tree = parsed.tree();
    assert!(
        tree.syntax()
            .descendants()
            .all(|n| n.kind() != SyntaxKind::ERROR)
    );
    let actual = tree
        .syntax()
        .descendants()
        .find(|n| {
            n.kind() == node.syntax().kind()
                && usize::from(n.text_range().start()) == before.len()
                && n.text_range().len() == node.syntax().text_range().len()
        })
        .expect("fragment in parsed tree");
    assert_eq!(
        node.syntax().green(),
        actual.green(),
        "{source}\n{:#?}\n{actual:#?}",
        node.syntax()
    );
}

fn expr(text: &str) -> Expr {
    let parsed = parse_java(&format!("class C {{ Object x={text}; }}"), ParseMode::Full);
    assert!(parsed.errors().is_empty(), "{text}: {:?}", parsed.errors());
    parsed
        .tree()
        .syntax()
        .descendants()
        .find_map(Expr::cast)
        .expect("expression")
}

#[test]
fn names_and_types() {
    round_trip(&name(&id("Δ$1")), "class C{void f(){", ":;}}");
    round_trip(&name_ref(&id("value")), "class C{Object x=", ";}");
    for invalid in [
        "", "class", "true", "null", "2x", "a.b", "a b", "_", "record", "var", "yield", "sealed",
        "permits",
    ] {
        assert!(
            Identifier::new(invalid, JavaVersion::LATEST, NameContext::Type).is_err(),
            "{invalid}"
        );
    }
    assert!(Identifier::new("record", JavaVersion(8), NameContext::Type).is_ok());
    assert!(Identifier::new("record", JavaVersion::LATEST, NameContext::Ordinary).is_ok());
    let text = Type::ClassType(simple_type(&id("String")));
    round_trip(&text, "class C{", " x;}");
    let bound = Type::WildcardType(wildcard(Wildcard::Extends(&text)));
    round_trip(&bound, "class C{List<", "> x;}");
    let generic = Type::ClassType(
        class_type(&[
            TypeSegment {
                name: &id("java"),
                arguments: &[],
            },
            TypeSegment {
                name: &id("List"),
                arguments: &[bound],
            },
        ])
        .expect("segments"),
    );
    round_trip(&generic, "class C{", " x;}");
    let array = array_type(&generic, std::num::NonZeroUsize::MIN);
    round_trip(&array, "class C{", " x;}");
    round_trip(&var_type(), "class C{void f(){", " x=1;}}");
}

#[test]
fn declarations_and_statements() {
    let value = expr("x");
    let text = Type::ClassType(simple_type(&id("String")));
    let local = local_variable(&[Modifier::Final], &text, &id("y"), &value);
    round_trip(&local, "class C{void f(){", "}}");
    let statement = expression_statement(&expr("f()"));
    round_trip(&statement, "class C{void f(){", "}}");
    let ret = return_statement(Some(&value));
    round_trip(&ret, "class C{Object f(){", "}}");
    let body = block(&[
        Stmt::LocalVarDecl(local),
        Stmt::ExprStmt(statement),
        Stmt::ReturnStmt(ret),
    ]);
    round_trip(&body, "class C{Object f()", "}");
    let param = parameter(&[Modifier::Final], &text, &id("x"));
    round_trip(&param, "class C{void f(", "){}}");
    let method = method(&Method {
        modifiers: &[],
        type_parameters: &[],
        result: MethodResult::Type(&text),
        name: &id("f"),
        parameters: &[param],
        throws: std::slice::from_ref(&text),
        body: Some(&body),
    });
    round_trip(&method, "class C{", "}");
    let marker = annotation(&id("Override"), &[], None);
    round_trip(&marker, "", " class C{}");
    let iface = interface(&[], &id("I"), &[InterfaceMember::Method(&method)]);
    round_trip(&iface, "", "");
}

#[test]
fn precedence() {
    for (text, op) in [
        ("a=b", SyntaxKind::EQ),
        ("a?b:c", SyntaxKind::QUESTION),
        ("a||b", SyntaxKind::PIPE_PIPE),
        ("a&&b", SyntaxKind::AMP_AMP),
        ("a|b", SyntaxKind::PIPE),
        ("a^b", SyntaxKind::CARET),
        ("a&b", SyntaxKind::AMP),
        ("a==b", SyntaxKind::EQ_EQ),
        ("a<b", SyntaxKind::LT),
        ("a<<b", SyntaxKind::LT_LT),
        ("a+b", SyntaxKind::PLUS),
        ("a*b", SyntaxKind::STAR),
    ] {
        let operand = expr(text);
        let grouped = parenthesize_if_needed(&operand, ExpressionContext::InfixRight(op));
        assert_eq!(
            matches!(grouped, Expr::ParenExpr(_)),
            op != SyntaxKind::EQ && op != SyntaxKind::QUESTION,
            "{text}"
        );
        round_trip(&parenthesized(&operand), "class C{Object x=", ";}");
    }
    for text in ["(T)x", "x->x", "a?b:c", "a=b", "-x"] {
        assert!(
            matches!(
                parenthesize_if_needed(&expr(text), ExpressionContext::Postfix),
                Expr::ParenExpr(_)
            ),
            "{text}"
        );
    }
}

#[test]
fn additional_constructor_shapes() {
    round_trip(&name_expr(&id("x")), "class C{Object x=", ";}");
    round_trip(
        &qualified_name(&id("a"), &[id("b"), id("c")]),
        "class C{Object x=",
        ";}",
    );
    round_trip(&primitive_type(Primitive::Int), "class C{", " x;}");
    let text = Type::ClassType(simple_type(&id("String")));
    round_trip(&wildcard(Wildcard::Unbounded), "class C{List<", "> x;}");
    round_trip(&wildcard(Wildcard::Super(&text)), "class C{List<", "> x;}");
    let parameter = type_parameter(
        &id("T"),
        &[
            Type::ClassType(simple_type(&id("Comparable"))),
            Type::ClassType(simple_type(&id("Serializable"))),
        ],
    );
    round_trip(&parameter, "class C<", ">{}");
    let element = annotation_element(Some(&id("value")), &expr("1"));
    round_trip(&element, "@A(", ") class C{}");
    round_trip(
        &annotation(&id("p"), &[id("A")], Some(&[element])),
        "",
        " class C{}",
    );
    round_trip(&annotation_element(None, &expr("1")), "@A(", ") class C{}");
    round_trip(&return_statement(None), "class C{void f(){", "}}");
    round_trip(&block(&[]), "class C{void f()", "}");
    round_trip(
        &local_variable(&[], &Type::VarType(var_type()), &id("x"), &expr("1")),
        "class C{void f(){",
        "}}",
    );
    let signature = method(&Method {
        modifiers: &[Modifier::Public, Modifier::Abstract],
        type_parameters: &[parameter],
        result: MethodResult::Void,
        name: &id("f"),
        parameters: &[],
        throws: &[],
        body: None,
    });
    round_trip(&signature, "interface I{", "}");
    round_trip(
        &interface(&[], &id("I"), &[InterfaceMember::Method(&signature)]),
        "",
        "",
    );
}

#[test]
fn operand_contexts() {
    use SyntaxKind::*;
    for (source, context, grouped) in [
        ("a+b", ExpressionContext::InfixLeft(PLUS), false),
        ("a+b", ExpressionContext::InfixRight(STAR), true),
        ("a*b", ExpressionContext::InfixRight(PLUS), false),
        ("a=b", ExpressionContext::InfixLeft(EQ), true),
        ("a?b:c", ExpressionContext::InfixLeft(QUESTION), true),
        (
            "a instanceof T",
            ExpressionContext::InfixRight(EQ_EQ),
            false,
        ),
        ("a+b", ExpressionContext::Prefix(MINUS), true),
        ("-a", ExpressionContext::Prefix(MINUS), true),
        ("-a", ExpressionContext::Cast, true),
        ("(T)a", ExpressionContext::Prefix(BANG), false),
        ("x->x", ExpressionContext::InfixRight(EQ), false),
        ("x->x", ExpressionContext::InfixRight(QUESTION), false),
        ("a=b", ExpressionContext::Delimited, false),
        ("a.b", ExpressionContext::Postfix, false),
    ] {
        let result = parenthesize_if_needed(&expr(source), context);
        assert_eq!(
            matches!(result, Expr::ParenExpr(_)),
            grouped,
            "{source} in {context:?}"
        );
        round_trip(&result, "class C{Object x=", ";}");
    }
}

#[test]
fn release_and_operand_boundaries() {
    for (word, release) in [
        ("var", 10),
        ("yield", 14),
        ("record", 16),
        ("sealed", 17),
        ("permits", 17),
    ] {
        assert!(Identifier::new(word, JavaVersion(release - 1), NameContext::Type).is_ok());
        assert!(Identifier::new(word, JavaVersion(release), NameContext::Type).is_err());
        assert!(Identifier::new(word, JavaVersion(release), NameContext::Ordinary).is_ok());
    }
    assert!(Identifier::new("_", JavaVersion(8), NameContext::Ordinary).is_ok());
    assert!(Identifier::new("_", JavaVersion(9), NameContext::Ordinary).is_err());
    assert!(Identifier::new("yield", JavaVersion(13), NameContext::UnqualifiedMethod).is_ok());
    assert!(Identifier::new("yield", JavaVersion(14), NameContext::UnqualifiedMethod).is_err());
    assert!(class_type(&[]).is_err());
    let operand = expr("a+b");
    round_trip(
        &parenthesize_if_needed(&operand, ExpressionContext::InfixLeft(SyntaxKind::STAR)),
        "class C{Object x=",
        "*c;}",
    );
    round_trip(
        &parenthesize_if_needed(&operand, ExpressionContext::InfixRight(SyntaxKind::PLUS)),
        "class C{Object x=c+",
        ";}",
    );
    round_trip(
        &parenthesize_if_needed(&operand, ExpressionContext::InfixLeft(SyntaxKind::PLUS)),
        "class C{Object x=",
        "+c;}",
    );
    let operand = expr("a /* retained */ + b");
    round_trip(&parenthesized(&operand), "class C{Object x=", ";}");
    let signed = expr("-a");
    round_trip(
        &parenthesize_if_needed(&signed, ExpressionContext::Prefix(SyntaxKind::MINUS)),
        "class C{Object x=-",
        ";}",
    );
    let cast_lambda = expr("(T)x->x");
    round_trip(
        &parenthesize_if_needed(&cast_lambda, ExpressionContext::InfixLeft(SyntaxKind::PLUS)),
        "class C{Object x=",
        "+y;}",
    );
    let lambda = expr("x->x");
    round_trip(
        &parenthesize_if_needed(&lambda, ExpressionContext::InfixRight(SyntaxKind::EQ)),
        "class C{Object x=y=",
        ";}",
    );
    round_trip(
        &parenthesize_if_needed(&lambda, ExpressionContext::InfixRight(SyntaxKind::QUESTION)),
        "class C{Object x=flag?left:",
        ";}",
    );
}
