// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
                    builder.start_node(vlie_syntax::parser::VlieLang::kind_to_raw(node.kind()));
                }
                WalkEvent::Enter(NodeOrToken::Token(token)) => {
                    if !leading || !token.kind().is_trivia() {
                        leading = false;
                        builder.token(
                            vlie_syntax::parser::VlieLang::kind_to_raw(token.kind()),
                            token.text(),
                        );
                    }
                }
                WalkEvent::Leave(NodeOrToken::Node(_)) => builder.finish_node(),
                WalkEvent::Leave(NodeOrToken::Token(_)) => {}
            }
        }
        assert_eq!(
            vlie_syntax::parser::SyntaxNode::new_root(builder.finish()).green(),
            node.syntax().green(),
            "{source}"
        );
    }
}

#[test]
fn newline_annotation_does_not_absorb_following_infix_operator() {
    let operand = expr("@Ann\nx");
    let grouped = parenthesize_if_needed(&operand, ExpressionContext::InfixLeft(SyntaxKind::PLUS));
    assert_eq!(grouped.syntax().text().to_string(), "(@Ann\nx)");
    round_trip(&grouped, "val result=", " + 1", "(@Ann\nx)");
    assert_eq!(
        parenthesize_if_needed(&operand, ExpressionContext::Delimited).syntax(),
        operand.syntax()
    );
}

#[test]
fn operand_context_boundaries_and_empty_expression_forms() {
    use SyntaxKind::*;
    let grouped = expr("(a+b)");
    assert_eq!(
        parenthesize_if_needed(&grouped, ExpressionContext::Postfix).syntax(),
        grouped.syntax()
    );
    for (source, operator, expected) in [
        ("+a", PLUS, "(+a)"),
        ("!a", BANG, "(!a)"),
        ("a+b", PLUS, "(a+b)"),
    ] {
        let operand = expr(source);
        let result = parenthesize_if_needed(&operand, ExpressionContext::Prefix(operator));
        assert_eq!(result.syntax().text().to_string(), expected);
    }
    for source in ["-a", "@A a", "l@ a", "a in b", "a is B"] {
        assert!(
            matches!(
                parenthesize_if_needed(&expr(source), ExpressionContext::Postfix),
                KtExpr::KtParenExpr(_)
            ),
            "{source}"
        );
    }
    assert!(matches!(
        parenthesize_if_needed(&expr("a is B"), ExpressionContext::InfixLeft(LT)),
        KtExpr::KtParenExpr(_)
    ));
    for context in [
        ExpressionContext::InfixLeft(AT),
        ExpressionContext::InfixRight(AT),
    ] {
        assert!(matches!(
            parenthesize_if_needed(&expr("a"), context),
            KtExpr::KtParenExpr(_)
        ));
    }
    round_trip(&lambda_parameter(&id("x"), None), "val f={", "-> x}", "x");
    round_trip(&return_to(&id("f"), None), "val f=f@{", "}", "return@f");
    round_trip(&when_expr(None, &[]), "val x=", "", "when {}");
    round_trip(
        &string_template(&[TemplateEntry::Literal("\u{0001}")]),
        "val x=",
        "",
        "\"\\u0001\"",
    );
    let entry = when_entry(WhenBranch::Else, None, WhenBody::Expression(&expr("@A x")));
    round_trip(&entry, "val x=when {", "}", "else -> (@A x)");
}

#[test]
fn mixed_binary_precedences_preserve_both_operand_slots() {
    use SyntaxKind::*;
    // Kotlin's ordinary binary precedences, weakest first. Every operator
    // in the table associates to the left.
    let rows: &[&[(SyntaxKind, &str)]] = &[
        &[(PIPE_PIPE, "||")],
        &[(AMP_AMP, "&&")],
        &[(EQ_EQ, "=="), (BANG_EQ, "!=")],
        &[(LT, "<"), (GT, ">")],
        &[(RANGE, "..")],
        &[(PLUS, "+"), (MINUS, "-")],
        &[(STAR, "*"), (SLASH, "/"), (PERCENT, "%")],
    ];
    for (inner_power, inner_group) in rows.iter().enumerate() {
        for (_, inner) in *inner_group {
            let operand = expr(&format!("a {inner} b"));
            let printed = operand.syntax().text().to_string();
            for (outer_power, outer_group) in rows.iter().enumerate() {
                for (outer_kind, outer) in *outer_group {
                    let left =
                        parenthesize_if_needed(&operand, ExpressionContext::InfixLeft(*outer_kind));
                    let left_expected =
                        if inner_power < outer_power || (*inner == "<" && *outer_kind == GT) {
                            format!("({printed})")
                        } else {
                            printed.clone()
                        };
                    round_trip_operand(&left, "val x=", &format!(" {outer} c"), &left_expected);
                    let right = parenthesize_if_needed(
                        &operand,
                        ExpressionContext::InfixRight(*outer_kind),
                    );
                    let right_expected = if inner_power <= outer_power {
                        format!("({printed})")
                    } else {
                        printed.clone()
                    };
                    round_trip_operand(&right, &format!("val x=c {outer} "), "", &right_expected);
                }
            }
        }
    }
}

#[test]
fn greater_than_does_not_close_a_speculative_type_argument_list() {
    for source in ["a < b", "a < pkg.B"] {
        let operand = expr(source);
        let grouped =
            parenthesize_if_needed(&operand, ExpressionContext::InfixLeft(SyntaxKind::GT));
        round_trip_operand(&grouped, "val x=", " > c", &format!("({source})"));
    }
}
