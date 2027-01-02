// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ast_java::make::*;
use vlie_ast_java::*;
use vlie_core::JavaVersion;
use vlie_syntax::parser::{AstNode, ParseMode};
use vlie_syntax_kind::SyntaxKind;

fn id(text: &str) -> Identifier {
    Identifier::new(text, JavaVersion::LATEST, NameContext::Type).expect("identifier")
}

fn class(text: &str) -> Type {
    Type::ClassType(simple_type(&id(text)).expect("class type"))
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
    let text = class("String");
    round_trip(&text, "class C{", " x;}");
    let bound = Type::WildcardType(wildcard(Wildcard::Extends(&text)));
    round_trip(&bound, "class C{List<", "> x;}");
    let generic = Type::ClassType(
        class_type(
            TypeSegment {
                name: &id("java"),
                arguments: &[],
            },
            &[TypeSegment {
                name: &id("List"),
                arguments: &[bound],
            }],
        )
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
    let text = class("String");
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
    let iface = interface(&[], &id("I"), &[InterfaceMember::Method(&method)]).expect("interface");
    round_trip(&iface, "", "");
}

fn operand_round_trip(
    source: &str,
    context: ExpressionContext,
    grouped: bool,
    before: &str,
    after: &str,
) {
    let operand = expr(source);
    let result = parenthesize_if_needed(&operand, context);
    assert_eq!(
        matches!(result, Expr::ParenExpr(_)),
        grouped,
        "{source} in {context:?}"
    );
    let expected = if grouped {
        Expr::ParenExpr(parenthesized(&operand))
    } else {
        operand
    };
    assert_eq!(result.syntax().green(), expected.syntax().green());
    round_trip(
        &result,
        &format!("class C{{Object x={before}"),
        &format!("{after};}}"),
    );
}

#[test]
fn precedence() {
    use SyntaxKind::*;
    for (source, op, spelling) in [
        ("a=b", EQ, "="),
        ("a?b:c", QUESTION, "?"),
        ("a||b", PIPE_PIPE, "||"),
        ("a&&b", AMP_AMP, "&&"),
        ("a|b", PIPE, "|"),
        ("a^b", CARET, "^"),
        ("a&b", AMP, "&"),
        ("a==b", EQ_EQ, "=="),
        ("a<b", LT, "<"),
        ("a<<b", LT_LT, "<<"),
        ("a+b", PLUS, "+"),
        ("a*b", STAR, "*"),
    ] {
        let right_associative = matches!(op, EQ | QUESTION);
        let (before, after) = if op == QUESTION {
            ("p?q:".to_owned(), "?d:e".to_owned())
        } else {
            (format!("p{spelling}"), format!("{spelling}d"))
        };
        operand_round_trip(
            source,
            ExpressionContext::InfixLeft(op),
            right_associative,
            "",
            &after,
        );
        operand_round_trip(
            source,
            ExpressionContext::InfixRight(op),
            !right_associative,
            &before,
            "",
        );
        round_trip(&parenthesized(&expr(source)), "class C{Object x=", ";}");
    }
    operand_round_trip(
        "a instanceof T",
        ExpressionContext::InfixLeft(INSTANCEOF_KW),
        false,
        "",
        " instanceof U",
    );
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
    let text = class("String");
    round_trip(&wildcard(Wildcard::Unbounded), "class C{List<", "> x;}");
    round_trip(&wildcard(Wildcard::Super(&text)), "class C{List<", "> x;}");
    let parameter = type_parameter(&id("T"), &[class("Comparable"), class("Serializable")])
        .expect("type parameter");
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
        &interface(&[], &id("I"), &[InterfaceMember::Method(&signature)]).expect("interface"),
        "",
        "",
    );
}

#[test]
fn operand_contexts() {
    use SyntaxKind::*;
    for (source, context, grouped, before, after) in [
        ("a+b", ExpressionContext::InfixLeft(PLUS), false, "", "+c"),
        ("a+b", ExpressionContext::InfixRight(STAR), true, "c*", ""),
        ("a*b", ExpressionContext::InfixRight(PLUS), false, "c+", ""),
        ("a=b", ExpressionContext::InfixLeft(EQ), true, "", "=c"),
        (
            "a?b:c",
            ExpressionContext::InfixLeft(QUESTION),
            true,
            "",
            "?d:e",
        ),
        (
            "a instanceof T",
            ExpressionContext::InfixRight(EQ_EQ),
            false,
            "c==",
            "",
        ),
        ("a+b", ExpressionContext::Prefix(MINUS), true, "-", ""),
        ("-a", ExpressionContext::Prefix(MINUS), true, "-", ""),
        ("(T)a", ExpressionContext::Prefix(BANG), false, "!", ""),
        ("x->x", ExpressionContext::InfixRight(EQ), false, "y=", ""),
        (
            "x->x",
            ExpressionContext::InfixRight(QUESTION),
            false,
            "a?b:",
            "",
        ),
        ("a=b", ExpressionContext::Delimited, false, "f(", ")"),
        ("a.b", ExpressionContext::Postfix, false, "", ".length()"),
        ("(T)x", ExpressionContext::Postfix, true, "", ".length()"),
        ("x->x", ExpressionContext::Postfix, true, "", ".length()"),
        ("a?b:c", ExpressionContext::Postfix, true, "", ".length()"),
        ("a=b", ExpressionContext::Postfix, true, "", ".length()"),
        ("-x", ExpressionContext::Postfix, true, "", ".length()"),
        ("new int[1]", ExpressionContext::Postfix, true, "", "[0]"),
        (
            "switch(i){default->\"b\";}",
            ExpressionContext::Postfix,
            true,
            "",
            ".length()",
        ),
        ("-a", ExpressionContext::Cast, true, "(Integer)", ""),
        ("+a", ExpressionContext::Cast, true, "(Integer)", ""),
        ("++a", ExpressionContext::Cast, true, "(Integer)", ""),
        ("--a", ExpressionContext::Cast, true, "(Integer)", ""),
        ("x->x", ExpressionContext::Cast, false, "(F)", ""),
        (
            "this::run",
            ExpressionContext::Cast,
            false,
            "(Runnable)",
            "",
        ),
        ("a+b", ExpressionContext::Cast, true, "(Integer)", ""),
    ] {
        operand_round_trip(source, context, grouped, before, after);
    }
}

#[test]
fn trailing_cast_lambda_operands() {
    use SyntaxKind::*;
    for (source, operator, after) in [
        ("(F)x->x", PLUS, "+c"),
        ("\"\"+(F)x->x", PLUS, "+c"),
        ("!(F)x->x", PLUS, "+c"),
        ("a==(F)()->x", AMP_AMP, "&&c"),
        ("a?b:(F)x->x", EQ, "=c"),
    ] {
        operand_round_trip(
            source,
            ExpressionContext::InfixLeft(operator),
            true,
            "",
            after,
        );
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

#[test]
fn type_slots_revalidate_ordinary_identifiers() {
    for word in ["var", "yield", "record", "sealed", "permits"] {
        let ordinary = Identifier::new(word, JavaVersion::LATEST, NameContext::Ordinary)
            .expect("ordinary identifier");
        assert!(simple_type(&ordinary).is_err(), "{word}");
        assert!(
            class_type(
                TypeSegment {
                    name: &id("p"),
                    arguments: &[]
                },
                &[TypeSegment {
                    name: &ordinary,
                    arguments: &[]
                }]
            )
            .is_err(),
            "{word}"
        );
        assert!(type_parameter(&ordinary, &[]).is_err(), "{word}");
        assert!(interface(&[], &ordinary, &[]).is_err(), "{word}");
        round_trip(&name_ref(&ordinary), "class C{Object x=", ";}");
    }
    let old =
        Identifier::new("record", JavaVersion(8), NameContext::Ordinary).expect("old identifier");
    round_trip(
        &simple_type(&old).expect("Java 8 type name"),
        "class C{void f(",
        " x){}}",
    );
    round_trip(
        &type_parameter(&old, &[]).expect("Java 8 type parameter"),
        "class C<",
        ">{}",
    );
    round_trip(
        &interface(&[], &old, &[]).expect("Java 8 interface"),
        "",
        "",
    );
    let package = Identifier::new("record", JavaVersion::LATEST, NameContext::Ordinary)
        .expect("package name");
    let qualified = class_type(
        TypeSegment {
            name: &package,
            arguments: &[],
        },
        &[TypeSegment {
            name: &id("C"),
            arguments: &[],
        }],
    )
    .expect("qualified type");
    round_trip(&qualified, "class C{void f(", " x){}}");
    let old_var =
        Identifier::new("var", JavaVersion(8), NameContext::Type).expect("old var identifier");
    assert!(simple_type(&old_var).is_err());
    round_trip(
        &type_parameter(&old_var, &[]).expect("old type parameter"),
        "class C<",
        ">{}",
    );
}

#[test]
fn constructor_lists_annotations_and_interface_members() {
    let string = class("String");
    let integer = class("Integer");
    let arguments = [string, integer];
    let generic = class_type(
        TypeSegment {
            name: &id("Map"),
            arguments: &arguments,
        },
        &[],
    )
    .expect("generic type");
    round_trip(&generic, "class C{", " x;}");
    let array = array_type(
        &Type::PrimitiveType(primitive_type(Primitive::Int)),
        std::num::NonZeroUsize::new(2).expect("two dimensions"),
    );
    round_trip(&array, "class C{", " x;}");
    let marker = annotation(&id("A"), &[], Some(&[]));
    round_trip(&marker, "", " class C{}");
    let mods = [Modifier::Annotation(&marker), Modifier::Final];
    let text = class("String");
    let parameter_a = parameter(&mods, &text, &id("a"));
    round_trip(&parameter_a, "class C{void f(", "){}}");
    let local = local_variable(&mods, &text, &id("y"), &expr("a"));
    round_trip(&local, "class C{void f(){", "}}");
    let params = [parameter_a, parameter(&[], &text, &id("b"))];
    let types = [
        type_parameter(&id("T"), &[]).expect("parameter"),
        type_parameter(&id("U"), &[]).expect("parameter"),
    ];
    let throws = [class("IOException"), class("InterruptedException")];
    let signature = method(&Method {
        modifiers: &[Modifier::Annotation(&marker)],
        type_parameters: &types,
        result: MethodResult::Void,
        name: &id("f"),
        parameters: &params,
        throws: &throws,
        body: None,
    });
    round_trip(&signature, "interface I{", "}");
    let parsed = parse_java("interface I{int VALUE=1;class Nested{}}", ParseMode::Full);
    assert!(parsed.errors().is_empty());
    let tree = parsed.tree();
    let constant = tree
        .syntax()
        .descendants()
        .find_map(FieldDecl::cast)
        .expect("constant");
    let nested = tree
        .syntax()
        .descendants()
        .find_map(ClassDecl::cast)
        .expect("nested type");
    let nested = Item::ClassDecl(nested);
    let members = [
        InterfaceMember::Constant(&constant),
        InterfaceMember::Type(&nested),
        InterfaceMember::Method(&signature),
    ];
    round_trip(
        &interface(&[], &id("I"), &members).expect("interface"),
        "",
        "",
    );
    let vararg = vararg_parameter(&[Modifier::Final], &text, &id("rest"));
    round_trip(&vararg, "class C{void f(", "){}}");
    let ctor_params = [parameter(&[], &text, &id("a")), vararg];
    let ctor_body = block(&[]);
    let ctor = constructor(&Constructor {
        modifiers: &[Modifier::Public],
        type_parameters: &[],
        name: &id("C"),
        parameters: &ctor_params,
        throws: &throws,
        body: &ctor_body,
    })
    .unwrap();
    round_trip(&ctor, "class C{", "}");
}

#[test]
fn modifier_lists() {
    let marker = annotation(&id("A"), &[], None);
    let mods = [
        Modifier::Annotation(&marker),
        Modifier::Public,
        Modifier::Static,
    ];
    round_trip(&modifier_list(&mods), "class C{", " void f(){}}");
}

#[test]
fn primitive_keywords_and_wildcard_bounds_round_trip() {
    for (primitive, spelling) in [
        (Primitive::Boolean, "boolean"),
        (Primitive::Byte, "byte"),
        (Primitive::Short, "short"),
        (Primitive::Char, "char"),
        (Primitive::Int, "int"),
        (Primitive::Long, "long"),
        (Primitive::Float, "float"),
        (Primitive::Double, "double"),
    ] {
        let ty = primitive_type(primitive);
        assert_eq!(ty.syntax().text().to_string(), spelling);
        round_trip(&ty, "class C{", " field;}");
    }
    let bound = class("Number");
    for (wild, spelling) in [
        (Wildcard::Unbounded, "?"),
        (Wildcard::Super(&bound), "? super Number"),
        (Wildcard::Extends(&bound), "? extends Number"),
    ] {
        let ty = wildcard(wild);
        assert_eq!(ty.syntax().text().to_string(), spelling);
        round_trip(&ty, "class C{List<", "> field;}");
    }
    let array = array_type(&bound, std::num::NonZeroUsize::new(3).unwrap());
    assert_eq!(array.syntax().text().to_string(), "Number[][][]");
    round_trip(&array, "class C{", " field;}");
    round_trip(&return_statement(None), "class C{void f(){", "}}");
    assert_eq!(
        Identifier::new("class", JavaVersion::LATEST, NameContext::Ordinary),
        Err(InvalidIdentifier)
    );
}

#[test]
fn every_modifier_retains_keyword_and_order() {
    let marker = annotation(&id("A"), &[], None);
    let mods = [
        Modifier::Public,
        Modifier::Protected,
        Modifier::Private,
        Modifier::Static,
        Modifier::Final,
        Modifier::Abstract,
        Modifier::Default,
        Modifier::Native,
        Modifier::Synchronized,
        Modifier::Strictfp,
        Modifier::Annotation(&marker),
    ];
    let list = modifier_list(&mods);
    assert_eq!(
        list.syntax().text().to_string(),
        concat!(
            "public protected private static final abstract default native ",
            "synchronized strictfp @A"
        )
    );
    let kinds: Vec<_> = list
        .syntax()
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .map(|token| token.kind())
        .collect();
    use SyntaxKind::*;
    assert_eq!(
        kinds,
        [
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            STATIC_KW,
            FINAL_KW,
            ABSTRACT_KW,
            DEFAULT_KW,
            NATIVE_KW,
            SYNCHRONIZED_KW,
            STRICTFP_KW,
            AT,
            IDENT
        ]
    );
    for modifier in [
        Modifier::Public,
        Modifier::Protected,
        Modifier::Private,
        Modifier::Static,
        Modifier::Final,
        Modifier::Synchronized,
        Modifier::Strictfp,
    ] {
        round_trip(&modifier_list(&[modifier]), "class C{", " void f(){}}");
    }
    for modifier in [Modifier::Abstract, Modifier::Native] {
        round_trip(&modifier_list(&[modifier]), "class C{", " void f();}");
    }
    round_trip(
        &modifier_list(&[Modifier::Default]),
        "interface C{",
        " void f(){}}",
    );
    assert!(modifier_list(&[]).syntax().text().is_empty());
}

#[test]
fn unary_token_boundaries_and_delimited_expressions_preserve_operands() {
    use SyntaxKind::*;
    for (source, operator, grouped, prefix) in [
        ("+a", PLUS, true, "+"),
        ("++a", PLUS, true, "+"),
        ("-a", MINUS, true, "-"),
        ("--a", MINUS, true, "-"),
        ("-a", PLUS, false, "+"),
        ("+a", MINUS, false, "-"),
        ("!a", BANG, false, "!"),
    ] {
        operand_round_trip(
            source,
            ExpressionContext::Prefix(operator),
            grouped,
            prefix,
            "",
        );
    }
    for source in [
        "a?b:c",
        "a=b",
        "x->x",
        "this::run",
        "switch(i){default->1;}",
    ] {
        let operand = expr(source);
        let grouped = parenthesize_if_needed(&operand, ExpressionContext::Delimited);
        assert_eq!(grouped.syntax(), operand.syntax());
        round_trip(&grouped, "class C{Object x=f(", ");}");
    }
}

mod boundaries;
