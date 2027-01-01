// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_parse_queries::ast::kotlin::make::*;
use vlie_parse_queries::ast::kotlin::*;
use vlie_parse_queries::{AstNode, ParseMode, parse_kotlin, parse_kotlin_script};
use vlie_syntax_kind::SyntaxKind;

fn round_trip(node: &impl AstNode, before: &str, after: &str, expected: &str) {
    let syntax = node.syntax();
    let printed = syntax.text().to_string();
    assert_eq!(printed, expected);
    let source = format!("{before}{printed}{after}");
    for parse in [parse_kotlin, parse_kotlin_script] {
        let parsed = parse(&source, ParseMode::Full);
        assert!(
            parsed.errors().is_empty(),
            "{source}: {:?}",
            parsed.errors()
        );
        let root = parsed.tree();
        assert!(
            root.syntax()
                .descendants()
                .all(|n| n.kind() != SyntaxKind::ERROR)
        );
        let reparsed = root
            .syntax()
            .descendants()
            .find(|candidate| {
                candidate.kind() == syntax.kind()
                    && usize::from(candidate.text_range().start()) == before.len()
                    && usize::from(candidate.text_range().len()) == printed.len()
            })
            .unwrap_or_else(|| panic!("missing {:?} in {:#?}", syntax.kind(), root.syntax()));
        assert_eq!(
            syntax.green(),
            reparsed.green(),
            "{source}\nbuilt: {syntax:#?}\nparsed: {reparsed:#?}"
        );
    }
}

fn id(text: &str) -> Identifier {
    text.parse().expect("valid identifier in test input")
}

fn expr(text: &str) -> KtExpr {
    let parse = parse_kotlin(&format!("val x={text}"), ParseMode::Full);
    assert!(parse.errors().is_empty(), "{text}: {:?}", parse.errors());
    parse
        .tree()
        .syntax()
        .descendants()
        .find_map(KtExpr::cast)
        .expect("test source contains the requested node")
}

fn simple(text: &str) -> KtType {
    KtType::KtUserType(simple_type(&id(text)))
}

#[test]
fn names_quote_hard_keywords_and_keep_soft_keywords() {
    for (input, spelling) in [
        ("when", "`when`"),
        ("total cost", "`total cost`"),
        ("cost$", "`cost$`"),
        ("2nd", "`2nd`"),
        ("Δ2", "Δ2"),
        ("open", "open"),
        ("__", "`__`"),
    ] {
        let ident = id(input);
        round_trip(&name(&ident), "fun f(", ": Int) {}", spelling);
        round_trip(&name_ref(&ident), "val x=", "", spelling);
        round_trip(&name_expr(&ident), "val x=", "", spelling);
    }
    for bad in [
        "", "a`b", "a\nb", "a\rb", "a/b", "a.b", "a[b", "a:b", "a<b", "a;b", "a\\b", "a\0b",
    ] {
        assert_eq!(bad.parse::<Identifier>(), Err(InvalidIdentifier), "{bad:?}");
    }
}

#[test]
fn types_preserve_segments_projections_and_function_type_grouping() {
    let int = simple("Int");
    let text = simple("String");
    round_trip(
        &simple_type(&id("suspend")),
        "typealias X=",
        "",
        "`suspend`",
    );
    let nullable = KtType::KtNullableType(nullable_type(&text));
    round_trip(&nullable, "typealias X=", "", "String?");
    let definitely = definitely_non_null_type(&simple("T"), &simple("Any"));
    round_trip(&definitely, "fun <T> f(t:", ")=t", "T & Any");
    let projections = [
        type_projection(Projection::Invariant(&int)),
        type_projection(Projection::In(&int)),
        type_projection(Projection::Out(&nullable)),
        type_projection(Projection::Star),
    ];
    let first = id("outer");
    let inner = id("Inner");
    let generic = user_type(
        TypeSegment {
            name: &first,
            arguments: &[],
        },
        &[TypeSegment {
            name: &inner,
            arguments: &projections,
        }],
    );
    round_trip(
        &generic,
        "typealias X=",
        "",
        "outer.Inner<Int, in Int, out String?, *>",
    );
    let param = FunctionTypeParameter {
        name: Some(&id("n")),
        type_: &int,
    };
    let suspended = KtType::KtFunctionType(function_type(FunctionType {
        suspend: true,
        receiver: Some(&nullable),
        parameters: &[param],
        result: &int,
    }));
    round_trip(
        &suspended,
        "typealias X=",
        "",
        "suspend String?.(n: Int) -> Int",
    );
    let parsed = parse_kotlin(
        "typealias X = /* keep */ suspend () -> Int",
        ParseMode::Full,
    );
    let with_comment = parsed
        .tree()
        .syntax()
        .descendants()
        .find_map(KtType::cast)
        .expect("test source contains the requested node");
    round_trip(
        &nullable_type(&with_comment),
        "typealias X=",
        "",
        "(/* keep */ suspend () -> Int)?",
    );
    let plain = KtType::KtFunctionType(function_type(FunctionType {
        suspend: false,
        receiver: None,
        parameters: &[FunctionTypeParameter {
            name: None,
            type_: &int,
        }],
        result: &text,
    }));
    round_trip(&plain, "typealias X=", "", "(Int) -> String");
    round_trip(
        &nullable_type(&plain),
        "typealias X=",
        "",
        "((Int) -> String)?",
    );
    round_trip(
        &nullable_type(&suspended),
        "typealias X=",
        "",
        "(suspend String?.(n: Int) -> Int)?",
    );
    round_trip(
        &function_type(FunctionType {
            suspend: true,
            receiver: Some(&plain),
            parameters: &[],
            result: &int,
        }),
        "typealias X=",
        "",
        "suspend ((Int) -> String).() -> Int",
    );
}

#[test]
fn declarations_preserve_parameters_receivers_and_bodies() {
    let int = simple("Int");
    let one = expr("1");
    let property = property(Binding::Val, &id("count"), Some(&int), Some(&one));
    round_trip(&property, "class Owner {", "}", "val count: Int = 1");
    round_trip(&property, "fun scope(){", "}", "val count: Int = 1");
    round_trip(
        &self::property(Binding::Var, &id("n"), Some(&int), None),
        "fun scope(){",
        "}",
        "var n: Int",
    );
    let component = destructuring_component(Some(&id("a")), Some(&int));
    let ignored = destructuring_component(None, None);
    round_trip(
        &destructuring_property(Binding::Val, &component, &[ignored], &expr("pair")),
        "fun scope(){",
        "}",
        "val (a: Int, _) = pair",
    );

    let param = parameter(&id("n"), &int, Some(&one));
    round_trip(&param, "fun scope(", ") {}", "n: Int = 1");
    let type_params = [type_parameter(&id("T"), Some(&simple("Any")))];
    let modifiers =
        modifiers(&["private", "inline"]).expect("test source contains the requested node");
    assert!(self::modifiers(&["arbitrary"]).is_none());
    assert!(self::modifiers(&[]).is_none());
    let function = function(Function {
        modifiers: Some(&modifiers),
        name: &id("extend"),
        type_parameters: &type_params,
        receiver: Some(&KtType::KtNullableType(nullable_type(&simple("String")))),
        parameters: &[param],
        return_type: Some(&int),
        body: FunctionBody::Expression(&expr("n")),
    });
    round_trip(
        &function,
        "",
        "",
        "private inline fun <T: Any> String?.extend(n: Int = 1): Int = n",
    );

    let receiver = KtType::KtNullableType(nullable_type(&KtType::KtFunctionType(function_type(
        FunctionType {
            suspend: true,
            receiver: None,
            parameters: &[],
            result: &int,
        },
    ))));
    round_trip(
        &self::function(Function {
            modifiers: None,
            name: &id("invokeOrZero"),
            type_parameters: &[],
            receiver: Some(&receiver),
            parameters: &[],
            return_type: None,
            body: FunctionBody::Expression(&one),
        }),
        "",
        "",
        "fun (suspend () -> Int)?.invokeOrZero() = 1",
    );

    let block = block(&[KtStatement::KtDeclaration(KtDeclaration::KtPropertyDecl(
        property.clone(),
    ))]);
    round_trip(&block, "fun scope()", "", "{ val count: Int = 1 }");
    let block_function = self::function(Function {
        modifiers: None,
        name: &id("scope"),
        type_parameters: &[],
        receiver: None,
        parameters: &[],
        return_type: None,
        body: FunctionBody::Block(&block),
    });
    round_trip(
        &block_function,
        "",
        "",
        "fun scope() { val count: Int = 1 }",
    );

    let members = [
        KtDeclaration::KtPropertyDecl(property),
        KtDeclaration::KtFunDecl(block_function),
    ];
    round_trip(
        &class(ClassKind::Class, &id("Owner"), &members),
        "",
        "",
        "class Owner { val count: Int = 1; fun scope() { val count: Int = 1 } }",
    );
    round_trip(
        &class(ClassKind::Interface, &id("Owner"), &[]),
        "",
        "",
        "interface Owner {}",
    );
    round_trip(
        &object(&id("Singleton"), &members[..1]),
        "",
        "",
        "object Singleton { val count: Int = 1 }",
    );
    round_trip(
        &typealias(
            &id("Identity"),
            &[type_parameter(&id("T"), None)],
            &simple("T"),
        ),
        "",
        "",
        "typealias Identity<T> = T",
    );
}

#[test]
fn expressions_preserve_labels_calls_when_entries_and_template_escapes() {
    let count = expr("count");
    let label = id("done");
    let jump = return_to(&label, Some(&count));
    round_trip(&jump, "val run={ done@{", "}}", "return@done count");
    let params = [lambda_parameter(&id("count"), Some(&simple("Int")))];
    let body = [KtStatement::KtExpr(KtExpr::KtJumpExpr(jump))];
    let lambda = lambda(Some(&params), &body);
    let labeled = labeled_lambda(&label, &lambda);
    round_trip(
        &labeled,
        "val run=",
        "",
        "done@ { count: Int -> return@done count }",
    );
    let trailing = TrailingLambda::Labeled(&labeled);
    let callee = expr("target?.apply");
    let argument = value_argument(Some(&id("name")), &count);
    round_trip(&argument, "val x=invoke(", ")", "name = count");
    round_trip(
        &call(&callee, Some(&[argument]), Some(trailing)),
        "val result=",
        "",
        "target?.apply(name = count) done@ { count: Int -> return@done count }",
    );
    round_trip(
        &call(&callee, None, Some(trailing)),
        "val result=",
        "",
        "target?.apply done@ { count: Int -> return@done count }",
    );
    round_trip(
        &call(&callee, None, None),
        "val result=",
        "",
        "target?.apply()",
    );
    let empty = self::lambda(None, &[]);
    round_trip(&empty, "val result=", "", "{}");
    round_trip(&self::lambda(Some(&[]), &[]), "val result=", "", "{ -> }");
    round_trip(
        &call(&expr("f {}"), None, Some(TrailingLambda::Plain(&empty))),
        "val result=",
        "",
        "(f {}) {}",
    );
    let callee_from_source = expr("factory<T>");
    round_trip(
        &call(&callee_from_source, Some(&[]), None),
        "val result=",
        "",
        "factory<T>()",
    );
    round_trip(
        &call(
            &expr("target?.factory<T>"),
            None,
            Some(TrailingLambda::Plain(&empty)),
        ),
        "val result=",
        "",
        "(target?.factory<T>) {}",
    );
    round_trip(
        &call(
            &expr("factory()"),
            None,
            Some(TrailingLambda::Plain(&empty)),
        ),
        "val result=",
        "",
        "factory() {}",
    );
    let cast = block(&[KtStatement::KtExpr(expr("action as () -> Int"))]);
    round_trip(
        &when_expr(
            Some(&count),
            &[when_entry(WhenBranch::Else, None, WhenBody::Block(&cast))],
        ),
        "val result=",
        "",
        "when (count) { else -> { action as () -> Int } }",
    );
    let cases = [
        when_condition(WhenCondition::Is(&simple("Int"))),
        when_condition(WhenCondition::In(&expr("1..3"))),
        when_condition(WhenCondition::Expression(&expr("4"))),
    ];
    let first = when_entry(
        WhenBranch::Cases(&cases[0], &cases[1..]),
        None,
        WhenBody::Expression(&count),
    );
    let no = KtExpr::KtLambdaExpr(empty);
    let fallback = when_entry(WhenBranch::Else, None, WhenBody::Expression(&no));
    round_trip(
        &when_expr(Some(&count), &[first, fallback]),
        "val result=",
        "",
        "when (count) { is Int, in 1..3, 4 -> count; else -> ({}) }",
    );
    round_trip(
        &when_expr(
            None,
            &[when_entry(
                WhenBranch::Cases(
                    &when_condition(WhenCondition::Expression(&expr("true"))),
                    &[],
                ),
                None,
                WhenBody::Block(&block(&[])),
            )],
        ),
        "val result=",
        "",
        "when { true -> {} }",
    );

    round_trip(
        &string_template(&[
            TemplateEntry::Literal("cost $"),
            TemplateEntry::Literal("\"\\\n\r\t\u{8} "),
            TemplateEntry::Expression(&count),
            TemplateEntry::Reference(&id("when")),
        ]),
        "val result=",
        "",
        "\"cost \\$\\\"\\\\\\n\\r\\t\\b ${count}$`when`\"",
    );
    round_trip(
        &string_template(&[
            TemplateEntry::Reference(&id("count")),
            TemplateEntry::Literal(""),
            TemplateEntry::Literal("suffix"),
            TemplateEntry::Reference(&id("count")),
            TemplateEntry::Literal("!"),
        ]),
        "val result=",
        "",
        "\"${count}suffix$count!\"",
    );
    round_trip(&string_template(&[]), "val result=", "", "\"\"");
}

#[test]
fn callable_references_are_grouped_as_callees() {
    let argument = value_argument(None, &expr("x"));
    round_trip(
        &call(&expr("String::length"), Some(&[argument]), None),
        "val result=",
        "",
        "(String::length)(x)",
    );

    let trailing = lambda(None, &[KtStatement::KtExpr(expr("x"))]);
    round_trip(
        &call(
            &expr("::applyTo"),
            Some(&[value_argument(None, &expr("x"))]),
            Some(TrailingLambda::Plain(&trailing)),
        ),
        "val result=",
        "",
        "(::applyTo)(x) { x }",
    );
}

#[test]
fn labeled_returns_keep_results_with_leading_comments() {
    for comment in ["// keep\n ", "/* keep */\n ", "/* keep\n going */ "] {
        let value = expr(&format!("{comment}x"));
        round_trip(
            &return_to(&id("done"), Some(&value)),
            "val f=done@{",
            "}",
            &format!("return@done ({comment}x)"),
        );
    }
    round_trip(
        &return_to(&id("done"), Some(&expr("/* inline */ x"))),
        "val f=done@{",
        "}",
        "return@done /* inline */ x",
    );
}

#[test]
fn when_entry_arrows_are_separate_from_types_and_guards() {
    let parsed = parse_kotlin("typealias X=((Int))", ParseMode::Full);
    let parens = parsed
        .tree()
        .syntax()
        .descendants()
        .find_map(KtType::cast)
        .expect("parenthesized type");
    let value = expr("x");
    let body = WhenBody::Expression(&value);
    let entries = [
        when_entry(
            WhenBranch::Cases(&when_condition(WhenCondition::Is(&parens)), &[]),
            None,
            body,
        ),
        when_entry(
            WhenBranch::Cases(&when_condition(WhenCondition::IsNot(&parens)), &[]),
            None,
            body,
        ),
        when_entry(
            WhenBranch::Cases(&when_condition(WhenCondition::NotIn(&expr("1..3"))), &[]),
            None,
            body,
        ),
        when_entry(
            WhenBranch::Cases(&when_condition(WhenCondition::Is(&simple("Int"))), &[]),
            Some(&expr("check as (Boolean)")),
            body,
        ),
    ];
    round_trip(
        &when_expr(Some(&value), &entries),
        "val result=",
        "",
        concat!(
            "when (x) { is Int -> x; !is Int -> x; !in 1..3 -> x; ",
            "is Int if (check as (Boolean)) -> x }",
        ),
    );
    let entry = when_entry(
        WhenBranch::Cases(
            &when_condition(WhenCondition::Expression(&expr("a && b as (Boolean)"))),
            &[],
        ),
        None,
        body,
    );
    round_trip(
        &when_expr(None, &[entry]),
        "val result=",
        "",
        "when { (a && b as (Boolean)) -> x }",
    );
    let parsed = parse_kotlin("typealias X=(Int /* keep */)", ParseMode::Full);
    let commented_type = parsed
        .tree()
        .syntax()
        .descendants()
        .find_map(KtType::cast)
        .expect("parenthesized type with comment");
    let entry = when_entry(
        WhenBranch::Cases(&when_condition(WhenCondition::Is(&commented_type)), &[]),
        None,
        body,
    );
    round_trip(
        &when_expr(Some(&value), &[entry]),
        "val result=",
        "",
        "when (x) { is (Int /* keep */), -> x }",
    );
}

#[test]
fn interface_function_can_omit_its_body() {
    let signature = function(Function {
        modifiers: None,
        name: &id("get"),
        type_parameters: &[],
        receiver: None,
        parameters: &[],
        return_type: Some(&simple("Int")),
        body: FunctionBody::None,
    });
    let container = class(
        ClassKind::Interface,
        &id("Readable"),
        &[KtDeclaration::KtFunDecl(signature)],
    );
    round_trip(&container, "", "", "interface Readable { fun get(): Int }");
}

#[test]
fn operand_grouping_matches_kotlin_precedence_and_associativity() {
    use ExpressionContext::*;
    use SyntaxKind::*;
    round_trip(
        &parenthesized(&expr("x ?: y")),
        "val result=",
        "",
        "(x ?: y)",
    );
    for (source, context, expected, before, after) in [
        (
            "a ?: b",
            InfixLeft(IDENT),
            "(a ?: b)",
            "val result=",
            " join c",
        ),
        (
            "a join b",
            InfixRight(ELVIS),
            "a join b",
            "val result=c ?: ",
            "",
        ),
        (
            "a join b",
            InfixRight(IDENT),
            "(a join b)",
            "val result=c join ",
            "",
        ),
        (
            "a..b",
            InfixRight(RANGE_UNTIL),
            "(a..b)",
            "val result=c..< ",
            "",
        ),
        ("a..b", InfixLeft(IDENT), "a..b", "val result=", " join c"),
        ("a is T", InfixRight(LT), "a is T", "val result=b < ", ""),
        ("a as T", InfixLeft(LT), "(a as T)", "val result=", " < b"),
        ("a < b", InfixRight(LT), "(a < b)", "val result=c < ", ""),
        ("a?.b", Postfix, "a?.b", "val result=", "?.c"),
        ("a ?: b", Postfix, "(a ?: b)", "val result=", "?.c"),
        (
            "{ x -> x }",
            InfixRight(ELVIS),
            "{ x -> x }",
            "val result=c ?: ",
            "",
        ),
        ("{ x -> x }", Postfix, "({ x -> x })", "val result=", "()"),
        (
            "a ?: return b",
            InfixLeft(EQ_EQ),
            "(a ?: return b)",
            "val result=",
            " == q",
        ),
        (
            "a ?: return b",
            InfixLeft(ELVIS),
            "(a ?: return b)",
            "val result=",
            " ?: q",
        ),
        (
            "a ?: throw b",
            InfixLeft(PIPE_PIPE),
            "(a ?: throw b)",
            "val result=",
            " || q",
        ),
        (
            "1 + if (p) a else b",
            InfixLeft(PLUS),
            "(1 + if (p) a else b)",
            "val result=",
            " + q",
        ),
        (
            "-if (p) a else b",
            InfixLeft(STAR),
            "(-if (p) a else b)",
            "val result=",
            " * q",
        ),
        (
            "a ?: fun(): Int = b",
            InfixLeft(EQ_EQ),
            "(a ?: fun(): Int = b)",
            "val result=",
            " == q",
        ),
        (
            "1 + (if (p) a else b)",
            InfixLeft(PLUS),
            "1 + (if (p) a else b)",
            "val result=",
            " + q",
        ),
        (
            "a ?: return",
            InfixLeft(PLUS),
            "(a ?: return)",
            "val result=",
            " + q",
        ),
        ("-x", Prefix(MINUS), "(-x)", "val result=-", ""),
    ] {
        let operand = parenthesize_if_needed(&expr(source), context);
        // A nonempty leading separator belongs to the operand in the actual CST.
        round_trip_operand(&operand, before, after, expected);
    }
}

fn round_trip_operand(node: &KtExpr, before: &str, after: &str, expected: &str) {
    let printed = node.syntax().text().to_string();
    assert_eq!(printed, expected);
    let source = format!("{before}{printed}{after}");
    for parse in [parse_kotlin, parse_kotlin_script] {
        let parsed = parse(&source, ParseMode::Full);
        assert!(
            parsed.errors().is_empty(),
            "{source}: {:?}",
            parsed.errors()
        );
        let root = parsed.tree();
        let start = before.trim_end().len();
        let operand = root
            .syntax()
            .descendants()
            .find_map(|candidate| {
                (usize::from(candidate.text_range().start()) == start
                    && usize::from(candidate.text_range().end()) == before.len() + printed.len())
                .then(|| KtExpr::cast(candidate))
                .flatten()
            })
            .unwrap_or_else(|| panic!("operand lost in {source}\n{:#?}", root.syntax()));
        use rowan::{GreenNodeBuilder, NodeOrToken, WalkEvent};
        let mut builder = GreenNodeBuilder::new();
        let mut leading = true;
        for event in operand.syntax().preorder_with_tokens() {
            match event {
                WalkEvent::Enter(NodeOrToken::Node(node)) => {
                    builder.start_node(vlie_parse_queries::VlieLang::kind_to_raw(node.kind()));
                }
                WalkEvent::Enter(NodeOrToken::Token(token)) => {
                    if !leading || !token.kind().is_trivia() {
                        leading = false;
                        builder.token(
                            vlie_parse_queries::VlieLang::kind_to_raw(token.kind()),
                            token.text(),
                        );
                    }
                }
                WalkEvent::Leave(NodeOrToken::Node(_)) => builder.finish_node(),
                WalkEvent::Leave(NodeOrToken::Token(_)) => {}
            }
        }
        assert_eq!(
            vlie_parse_queries::SyntaxNode::new_root(builder.finish()).green(),
            node.syntax().green(),
            "{source}"
        );
    }
}
