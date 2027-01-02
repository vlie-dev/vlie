// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API unit tests for Kotlin expressions, statements, newline rules,
//! types, and parser diagnostic coverage in `vlie-parser-kotlin`.

use vlie_ast_kotlin::KtSourceFile;
use vlie_diagnostics::DiagnosticKind;
use vlie_parser_kotlin::expressions::{InfixKind, is_expr_start, operator_binding_power};
use vlie_parser_kotlin::{parse_kotlin_expr_as, parse_kotlin_raw, parse_kotlin_type_as};
use vlie_syntax::parser::{AstNode, ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

fn parse_ok(source: &str) -> SyntaxNode {
    let result = parse_kotlin_raw(source, ParseMode::Full);
    let root = result.cst();
    assert_eq!(root.text().to_string(), source, "parse must be lossless");
    assert!(
        result.errors.is_empty(),
        "expected no parse errors for `{source}`, got: {:?}",
        result.errors
    );
    root
}

fn parse_codes(source: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    let result = parse_kotlin_raw(source, ParseMode::Full);
    let root = result.cst();
    assert_eq!(root.text().to_string(), source, "parse must be lossless");
    let codes = result.errors.iter().map(|d| d.kind).collect();
    (root, codes)
}

fn count_kind(root: &SyntaxNode, kind: SyntaxKind) -> usize {
    root.descendants().filter(|n| n.kind() == kind).count()
}

fn node_texts(root: &SyntaxNode, kind: SyntaxKind) -> Vec<String> {
    root.descendants()
        .filter(|n| n.kind() == kind)
        .map(|n| n.text().to_string().trim().to_owned())
        .collect()
}

fn has_token(root: &SyntaxNode, kind: SyntaxKind) -> bool {
    root.descendants_with_tokens()
        .filter_map(|el| el.into_token())
        .any(|tok| tok.kind() == kind)
}

#[test]
fn newlines_continuation_ops_and_boundary_interruption() {
    // All 8 continuation operators (`.`, `?.`, `:`, `as`, `as?`, `?:`, `&&`, `||`)
    // continue across a line break.
    for (src, expected_kind) in [
        ("val x = a\n.b\n", SyntaxKind::KT_DOT_EXPR),
        ("val x = a\n?.b\n", SyntaxKind::KT_SAFE_ACCESS_EXPR),
        ("val x\n: Int = 1\n", SyntaxKind::KT_USER_TYPE),
        ("class C\n: Base()\n", SyntaxKind::KT_SUPER_TYPE_LIST),
        ("val x = a\nas Int\n", SyntaxKind::KT_AS_EXPR),
        ("val x = a\nas? Int\n", SyntaxKind::KT_AS_EXPR),
        ("val x = a\n?: b\n", SyntaxKind::KT_ELVIS_EXPR),
        ("val x = a\n&& b\n", SyntaxKind::KT_BINARY_EXPR),
        ("val x = a\n|| b\n", SyntaxKind::KT_BINARY_EXPR),
    ] {
        let root = parse_ok(src);
        assert_eq!(count_kind(&root, expected_kind), 1, "{src}");
    }

    // Diet mode uses the same continuation-operator rule for `:`, keeping `: b`
    // inside the expression stub while stopping before non-continuing `+ b`.
    let diet_colon = parse_kotlin_raw("val x = a\n: b\n", ParseMode::Diet);
    assert_eq!(
        node_texts(&diet_colon.cst(), SyntaxKind::EXPRESSION_BODY_STUB),
        vec!["= a\n: b"]
    );
    let diet_plus = parse_kotlin_raw("val x = a\n+ b\n", ParseMode::Diet);
    assert_eq!(
        node_texts(&diet_plus.cst(), SyntaxKind::EXPRESSION_BODY_STUB),
        vec!["= a"]
    );

    // Non-continuing `+` and `-` after a newline start separate unary expressions.
    for (src, unary_text) in [
        ("fun f() {\n    a\n    + b\n}\n", "+ b"),
        ("fun f() {\n    a\n    - b\n}\n", "- b"),
    ] {
        let root = parse_ok(src);
        assert_eq!(count_kind(&root, SyntaxKind::KT_BINARY_EXPR), 0, "{src}");
        assert_eq!(
            node_texts(&root, SyntaxKind::KT_UNARY_EXPR),
            vec![unary_text],
            "{src}"
        );
    }

    // Non-continuing infix operators (`*`, `==`, `<`, `..`, `in`, `is`) interrupt
    // at the newline and report an unexpected token on the new line.
    for (src, forbidden_kind) in [
        ("fun f() {\n    a\n    * b\n}\n", SyntaxKind::KT_BINARY_EXPR),
        (
            "fun f() {\n    a\n    == b\n}\n",
            SyntaxKind::KT_BINARY_EXPR,
        ),
        ("fun f() {\n    a\n    < b\n}\n", SyntaxKind::KT_BINARY_EXPR),
        ("fun f() {\n    a\n    .. b\n}\n", SyntaxKind::KT_RANGE_EXPR),
        ("fun f() {\n    a\n    in xs\n}\n", SyntaxKind::KT_IN_EXPR),
        (
            "fun f() {\n    a\n    is String\n}\n",
            SyntaxKind::KT_IS_EXPR,
        ),
    ] {
        let (root, codes) = parse_codes(src);
        assert_eq!(count_kind(&root, forbidden_kind), 0, "{src}");
        assert!(
            codes.contains(&DiagnosticKind::KUnexpectedInStatement),
            "expected KUnexpectedInStatement for `{src}`, got {codes:?}"
        );
    }

    // Non-continuing `::`, `(`, and `[` start separate standalone expressions.
    let ref_split = parse_ok("fun f() {\n    a\n    ::bar\n}\n");
    assert_eq!(
        node_texts(&ref_split, SyntaxKind::KT_CALLABLE_REF),
        vec!["::bar"]
    );

    let paren_split = parse_ok("fun f() {\n    a\n    (1)\n}\n");
    assert_eq!(count_kind(&paren_split, SyntaxKind::KT_CALL_EXPR), 0);
    assert_eq!(
        node_texts(&paren_split, SyntaxKind::KT_PAREN_EXPR),
        vec!["(1)"]
    );

    let bracket_split = parse_ok("fun f() {\n    a\n    [0]\n}\n");
    assert_eq!(count_kind(&bracket_split, SyntaxKind::KT_INDEX_EXPR), 0);
    assert_eq!(
        node_texts(&bracket_split, SyntaxKind::KT_COLLECTION_LITERAL_EXPR),
        vec!["[0]"]
    );

    // Inside `(...)` and `[...]`, newlines are disabled so binary operators continue.
    let parens = parse_ok("val x = (a\n+ b\n* c)\nval y = arr[a\n+ b]\n");
    assert_eq!(count_kind(&parens, SyntaxKind::KT_BINARY_EXPR), 3);
    assert_eq!(count_kind(&parens, SyntaxKind::KT_INDEX_EXPR), 1);
}

#[test]
fn newlines_type_args_call_does_not_attach_parens_across_newline() {
    // Regression matching kotlinc 2.5.0: `x.f<Int>\n(1)` must keep `(1)` separate.
    let across = parse_ok("fun f() {\n    x.f<Int>\n    (1)\n}\n");
    assert_eq!(count_kind(&across, SyntaxKind::KT_VALUE_ARG_LIST), 0);
    assert_eq!(node_texts(&across, SyntaxKind::KT_PAREN_EXPR), vec!["(1)"]);
    let call_texts = node_texts(&across, SyntaxKind::KT_CALL_EXPR);
    assert!(!call_texts.is_empty());
    assert!(
        call_texts.iter().all(|t| t == "x.f<Int>"),
        "call must not absorb `(1)` across newline: {call_texts:?}"
    );

    // Same line attaches `(1)` as value arguments, with no parenthesized expression.
    let same_line = parse_ok("fun f() {\n    x.f<Int>(1)\n}\n");
    assert_eq!(count_kind(&same_line, SyntaxKind::KT_VALUE_ARG_LIST), 1);
    assert_eq!(count_kind(&same_line, SyntaxKind::KT_PAREN_EXPR), 0);
    assert!(
        node_texts(&same_line, SyntaxKind::KT_CALL_EXPR)
            .iter()
            .any(|t| t == "x.f<Int>(1)")
    );

    // Trailing lambda also does not attach across a newline after `x.f<Int>`.
    let trailing_across = parse_ok("fun f() {\n    x.f<Int>\n    { 1 }\n}\n");
    assert!(
        node_texts(&trailing_across, SyntaxKind::KT_CALL_EXPR)
            .iter()
            .all(|t| t == "x.f<Int>")
    );
    assert_eq!(count_kind(&trailing_across, SyntaxKind::KT_LAMBDA_EXPR), 1);

    // Regression matching kotlinc 2.5.0: `x.f\n<Int>(1)` must not attach
    // `<Int>(1)` as a generic call on `x.f`.
    let (before_lt, before_lt_codes) = parse_codes("fun f(x: X) {\n    x.f\n    <Int>(1)\n}\n");
    assert_eq!(count_kind(&before_lt, SyntaxKind::KT_CALL_EXPR), 0);
    assert_eq!(count_kind(&before_lt, SyntaxKind::KT_TYPE_ARG_LIST), 0);
    assert_eq!(node_texts(&before_lt, SyntaxKind::KT_DOT_EXPR), vec!["x.f"]);
    assert!(before_lt_codes.contains(&DiagnosticKind::KUnexpectedInStatement));

    // Inside disabled-newline parentheses, `(1)` attaches as call arguments.
    let inside_parens = parse_ok("val y = (x.f<Int>\n(1))\n");
    assert_eq!(count_kind(&inside_parens, SyntaxKind::KT_VALUE_ARG_LIST), 1);
}

#[test]
fn dot_and_safe_dot_expected_ident_diagnostics_and_newline_near_miss() {
    let (dot_nl, dot_nl_codes) = parse_codes("fun f(a: Any) { a.\nval x = 1 }");
    assert_eq!(dot_nl_codes, [DiagnosticKind::KExpectedIdentAfterDot]);
    assert_eq!(count_kind(&dot_nl, SyntaxKind::KT_DOT_EXPR), 1);
    assert_eq!(
        node_texts(&dot_nl, SyntaxKind::KT_PROPERTY_DECL),
        vec!["val x = 1"]
    );

    let (dot_kw, dot_kw_codes) = parse_codes("fun f(a: Any) { a.val }");
    assert_eq!(dot_kw_codes, [DiagnosticKind::KExpectedIdentAfterDot]);
    assert_eq!(count_kind(&dot_kw, SyntaxKind::KT_DOT_EXPR), 1);
    assert_eq!(count_kind(&dot_kw, SyntaxKind::KT_PROPERTY_DECL), 0);

    let (safe_nl, safe_nl_codes) = parse_codes("fun f(a: Any?) { a?.\nval x = 1 }");
    assert_eq!(safe_nl_codes, [DiagnosticKind::KExpectedIdentAfterSafeDot]);
    assert_eq!(count_kind(&safe_nl, SyntaxKind::KT_SAFE_ACCESS_EXPR), 1);
    assert_eq!(
        node_texts(&safe_nl, SyntaxKind::KT_PROPERTY_DECL),
        vec!["val x = 1"]
    );

    let (safe_kw, safe_kw_codes) = parse_codes("fun f(a: Any?) { a?.class }");
    assert_eq!(safe_kw_codes, [DiagnosticKind::KExpectedIdentAfterSafeDot]);
    assert_eq!(count_kind(&safe_kw, SyntaxKind::KT_SAFE_ACCESS_EXPR), 1);
    assert_eq!(count_kind(&safe_kw, SyntaxKind::KT_CLASS_DECL), 0);

    let near_miss = parse_ok("fun f(a: Any?) { a\n.foo\n?.bar }");
    assert_eq!(count_kind(&near_miss, SyntaxKind::KT_DOT_EXPR), 1);
    assert_eq!(count_kind(&near_miss, SyntaxKind::KT_SAFE_ACCESS_EXPR), 1);
}

#[test]
fn expr_start_and_operator_binding_power_table() {
    let starts = [
        SyntaxKind::INT_LITERAL,
        SyntaxKind::LONG_LITERAL,
        SyntaxKind::UINT_LITERAL,
        SyntaxKind::ULONG_LITERAL,
        SyntaxKind::FLOAT_LITERAL,
        SyntaxKind::DOUBLE_LITERAL,
        SyntaxKind::CHAR_LITERAL,
        SyntaxKind::IDENT,
        SyntaxKind::PLUS,
        SyntaxKind::MINUS,
        SyntaxKind::BANG,
        SyntaxKind::BANG_BANG,
        SyntaxKind::PLUS_PLUS,
        SyntaxKind::MINUS_MINUS,
        SyntaxKind::L_PAREN,
        SyntaxKind::L_BRACKET,
        SyntaxKind::L_BRACE,
        SyntaxKind::KT_IF_KW,
        SyntaxKind::KT_WHEN_KW,
        SyntaxKind::KT_TRY_KW,
        SyntaxKind::KT_OBJECT_KW,
        SyntaxKind::KT_FUN_KW,
        SyntaxKind::KT_THIS_KW,
        SyntaxKind::KT_SUPER_KW,
        SyntaxKind::KT_RETURN_KW,
        SyntaxKind::KT_THROW_KW,
        SyntaxKind::KT_BREAK_KW,
        SyntaxKind::KT_CONTINUE_KW,
        SyntaxKind::KT_TRUE_KW,
        SyntaxKind::KT_FALSE_KW,
        SyntaxKind::KT_NULL_KW,
        SyntaxKind::COLON_COLON,
        SyntaxKind::AT,
        SyntaxKind::STRING_TEMPLATE_START,
        SyntaxKind::INTERPOLATION_PREFIX,
    ];
    for kind in starts {
        assert!(is_expr_start(kind), "{kind:?} should start an expression");
    }

    let non_starts = [
        SyntaxKind::STAR,
        SyntaxKind::KT_FOR_KW,
        SyntaxKind::KT_WHILE_KW,
        SyntaxKind::KT_DO_KW,
        SyntaxKind::KT_VAL_KW,
        SyntaxKind::KT_VAR_KW,
        SyntaxKind::KT_CLASS_KW,
        SyntaxKind::R_PAREN,
        SyntaxKind::R_BRACE,
        SyntaxKind::COMMA,
        SyntaxKind::SEMICOLON,
        SyntaxKind::EQ,
        SyntaxKind::EOF,
    ];
    for kind in non_starts {
        assert!(
            !is_expr_start(kind),
            "{kind:?} must not start an expression"
        );
    }

    let expected_bp = [
        (SyntaxKind::PIPE_PIPE, 6, 7),
        (SyntaxKind::AMP_AMP, 8, 9),
        (SyntaxKind::EQ_EQ, 10, 11),
        (SyntaxKind::BANG_EQ, 10, 11),
        (SyntaxKind::EQ_EQ_EQ, 10, 11),
        (SyntaxKind::BANG_EQ_EQ, 10, 11),
        (SyntaxKind::LT, 12, 13),
        (SyntaxKind::GT, 12, 13),
        (SyntaxKind::LT_EQ, 12, 13),
        (SyntaxKind::GT_EQ, 12, 13),
        (SyntaxKind::KT_IS_KW, 14, 15),
        (SyntaxKind::KT_IN_KW, 14, 15),
        (SyntaxKind::ELVIS, 16, 17),
        (SyntaxKind::IDENT, 18, 19),
        (SyntaxKind::RANGE, 20, 21),
        (SyntaxKind::RANGE_UNTIL, 20, 21),
        (SyntaxKind::PLUS, 22, 23),
        (SyntaxKind::MINUS, 22, 23),
        (SyntaxKind::STAR, 24, 25),
        (SyntaxKind::SLASH, 24, 25),
        (SyntaxKind::PERCENT, 24, 25),
        (SyntaxKind::KT_AS_KW, 26, 27),
        (SyntaxKind::KT_AS_SAFE_KW, 26, 27),
    ];
    for (op, left, right) in expected_bp {
        let (l, r, kind) = operator_binding_power(op).expect("expected infix bp");
        assert_eq!((l, r), (left, right), "binding power mismatch for {op:?}");
        match op {
            SyntaxKind::ELVIS => assert!(matches!(kind, InfixKind::Elvis)),
            SyntaxKind::RANGE | SyntaxKind::RANGE_UNTIL => {
                assert!(matches!(kind, InfixKind::Range));
            }
            SyntaxKind::KT_IS_KW | SyntaxKind::KT_AS_KW | SyntaxKind::KT_AS_SAFE_KW => {
                assert!(matches!(kind, InfixKind::TypeOp));
            }
            SyntaxKind::KT_IN_KW => assert!(matches!(kind, InfixKind::InCheck)),
            SyntaxKind::IDENT => assert!(matches!(kind, InfixKind::InfixCall)),
            _ => assert!(matches!(kind, InfixKind::Regular)),
        }
    }

    for non_op in [
        SyntaxKind::EQ,
        SyntaxKind::PLUS_EQ,
        SyntaxKind::DOT,
        SyntaxKind::L_PAREN,
        SyntaxKind::SEMICOLON,
        SyntaxKind::EOF,
    ] {
        assert!(operator_binding_power(non_op).is_none(), "{non_op:?}");
    }
}

#[test]
fn operator_precedence_associativity_and_unary_ops() {
    let expr_src = "a || b && c == d < e in f ?: g to h .. i + j * k as Int";
    let parsed = parse_kotlin_expr_as::<KtSourceFile>(expr_src);
    assert!(parsed.ok(), "{:?}", parsed.errors());
    let root = parsed.tree().syntax().clone();
    assert_eq!(node_texts(&root, SyntaxKind::KT_AS_EXPR), vec!["k as Int"]);
    assert_eq!(
        node_texts(&root, SyntaxKind::KT_RANGE_EXPR),
        vec!["h .. i + j * k as Int"]
    );
    assert_eq!(
        node_texts(&root, SyntaxKind::KT_INFIX_EXPR),
        vec!["g to h .. i + j * k as Int"]
    );
    assert_eq!(
        node_texts(&root, SyntaxKind::KT_ELVIS_EXPR),
        vec!["f ?: g to h .. i + j * k as Int"]
    );
    assert_eq!(
        node_texts(&root, SyntaxKind::KT_IN_EXPR),
        vec!["e in f ?: g to h .. i + j * k as Int"]
    );

    let variants = parse_ok(
        "fun f() {\n\
         val a = 1..<10\n\
         val b = x !in xs\n\
         val c = x is String && x !is Int\n\
         val d = x as? String\n\
         val e = a === b && a !== b\n\
         val f = 1 - 2 - 3\n\
         }\n",
    );
    assert_eq!(
        node_texts(&variants, SyntaxKind::KT_RANGE_EXPR),
        vec!["1..<10"]
    );
    assert_eq!(
        node_texts(&variants, SyntaxKind::KT_IN_EXPR),
        vec!["x !in xs"]
    );
    assert_eq!(
        node_texts(&variants, SyntaxKind::KT_IS_EXPR),
        vec!["x is String", "x !is Int"]
    );
    assert_eq!(
        node_texts(&variants, SyntaxKind::KT_AS_EXPR),
        vec!["x as? String"]
    );
    assert!(
        node_texts(&variants, SyntaxKind::KT_BINARY_EXPR)
            .iter()
            .any(|t| t == "1 - 2")
    );

    // Assignments associate right-to-left across all compound assignment operators.
    let assign = parse_ok("fun f() {\n a = b += c\n a -= 1\n a *= 2\n a /= 3\n a %= 4\n}\n");
    let assigns = node_texts(&assign, SyntaxKind::KT_ASSIGNMENT_STMT);
    assert!(assigns.contains(&"a = b += c".to_owned()));
    assert!(assigns.contains(&"b += c".to_owned()));
    assert_eq!(assigns.len(), 6);

    // Prefix (`+`, `-`, `!`, `++`, `--`, `!!`) and postfix (`++`, `--`, `!!`).
    let unary = parse_ok("fun f() { +x; -x; !x; ++x; --x; !!x; x++; x--; x!!; -x++ }\n");
    assert_eq!(count_kind(&unary, SyntaxKind::KT_POSTFIX_EXPR), 4);
    // `!!x` splits into two nested unary expressions; `-x++` wraps postfix `x++`.
    let unary_texts = node_texts(&unary, SyntaxKind::KT_UNARY_EXPR);
    assert!(unary_texts.contains(&"!!x".to_owned()));
    assert!(unary_texts.contains(&"!x".to_owned()));
    assert!(unary_texts.contains(&"-x++".to_owned()));
}

#[test]
fn postfix_calls_callable_refs_and_trailing_lambdas() {
    let root = parse_ok(
        "fun f() {\n\
         val a = obj.prop?.nested.item[0, k]\n\
         val b = Foo::bar\n\
         val c = ::baz\n\
         val d = Foo?::bar\n\
         val e = Foo::class\n\
         call(x = 1, *xs)\n\
         run { 1 }\n\
         run label@{ 1 }\n\
         run @Ann { 1 }\n\
         run(1) { p, q -> p + q }\n\
         }\n",
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_DOT_EXPR), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SAFE_ACCESS_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_INDEX_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CALLABLE_REF), 4);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SPREAD_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_LABELED_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ANNOTATED_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_LAMBDA_PARAM_LIST), 1);

    let (_, bad_ref) = parse_codes("val x = Foo::\n");
    assert!(bad_ref.contains(&DiagnosticKind::KUnexpectedAfterCallableRef));

    let (_, empty_arg) = parse_codes("fun f() { g(1, , 2) }\n");
    assert!(empty_arg.contains(&DiagnosticKind::KEmptyCallArgument));

    let (_, missing_comma) = parse_codes("fun f() { g(1 2) }\n");
    assert!(missing_comma.contains(&DiagnosticKind::KUnexpectedInCallArguments));
}

#[test]
fn primary_literals_collections_objects_and_anon_funs() {
    let root = parse_ok(
        "fun f() {\n\
         val a = [1, 2, 3]\n\
         val b = []\n\
         val c = object : Base(1), Iface { val v = 1 }\n\
         val d = object {}\n\
         val e = fun(x: Int): Int = x + 1\n\
         val g = suspend fun(x: Int) { }\n\
         val h = fun String.(): Int = length\n\
         val i = context(a: A) { 1 }\n\
         val j = this@Outer\n\
         val k = super<Base>@Outer.m()\n\
         }\n",
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_COLLECTION_LITERAL_EXPR), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_OBJECT_LITERAL), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ANONYMOUS_FUN_EXPR), 4);
    assert_eq!(count_kind(&root, SyntaxKind::KT_THIS_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SUPER_EXPR), 1);
}

#[test]
fn string_templates_multi_dollar_and_interpolation_prefix_regressions() {
    let standard = parse_ok("val s = \"hi $x ${a + b}\"\n");
    assert_eq!(
        count_kind(&standard, SyntaxKind::KT_STRING_TEMPLATE_EXPR),
        1
    );
    assert!(has_token(&standard, SyntaxKind::STRING_REF));
    assert!(has_token(&standard, SyntaxKind::TEMPLATE_ENTRY_START));
    assert_eq!(count_kind(&standard, SyntaxKind::KT_BINARY_EXPR), 1);

    let multi = parse_ok("val s = $$\"hi $plain $$x $${a + b}\"\n");
    assert_eq!(count_kind(&multi, SyntaxKind::KT_STRING_TEMPLATE_EXPR), 1);
    assert!(has_token(&multi, SyntaxKind::INTERPOLATION_PREFIX));
    assert!(has_token(&multi, SyntaxKind::STRING_REF));
    assert!(has_token(&multi, SyntaxKind::TEMPLATE_ENTRY_START));
    assert_eq!(count_kind(&multi, SyntaxKind::KT_BINARY_EXPR), 1);

    // Regression: `INTERPOLATION_PREFIX` in `at_selector_expr` handles `a.$$"hi"`.
    let dot_multi = parse_ok("val x = a.$$\"hi\"\nval y = a?.$$\"hi\"\n");
    assert_eq!(count_kind(&dot_multi, SyntaxKind::KT_DOT_EXPR), 1);
    assert_eq!(count_kind(&dot_multi, SyntaxKind::KT_SAFE_ACCESS_EXPR), 1);
    assert_eq!(
        count_kind(&dot_multi, SyntaxKind::KT_STRING_TEMPLATE_EXPR),
        2
    );
    assert!(has_token(&dot_multi, SyntaxKind::INTERPOLATION_PREFIX));

    // Regression: `INTERPOLATION_PREFIX` in `starts_operand` triggers missing-separator recovery.
    let (_, sep_codes) = parse_codes("fun f() { a() $$\"hi\" }\n");
    assert!(sep_codes.contains(&DiagnosticKind::KMissingStatementSeparator));

    // Interpolation recovery reports `KUnexpectedInStringTemplate` and keeps following decls.
    for broken in [
        "val s = \"${}\"\nval ok = 1\n",
        "val s = \"${1 2}\"\nval ok = 1\n",
    ] {
        let (root, codes) = parse_codes(broken);
        assert!(
            codes.contains(&DiagnosticKind::KUnexpectedInStringTemplate),
            "{broken}"
        );
        assert_eq!(
            count_kind(&root, SyntaxKind::KT_PROPERTY_DECL),
            2,
            "{broken}"
        );
    }
}

#[test]
fn control_flow_if_and_when_expressions() {
    let root = parse_ok(
        "fun f(x: Any, flag: Boolean): Int {\n\
         if (flag) ; else if (x is Int) x else 0\n\
         val a = when {\n\
             flag -> 1\n\
             else -> 2\n\
         }\n\
         return when (val v = x) {\n\
             in 1..3, !in 4..6 -> 10\n\
             is String if flag -> 20\n\
             !is Int -> 30\n\
             else if !flag -> 40\n\
             else -> 50\n\
         }\n\
         }\n",
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_IF_EXPR), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_WHEN_EXPR), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_WHEN_SUBJECT), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_WHEN_GUARD), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_WHEN_ENTRY), 7);

    let (_, missing_arrow) = parse_codes("fun f(x: Int) { when (x) { 1 2 } }\n");
    assert!(missing_arrow.contains(&DiagnosticKind::KExpectedWhenArrow));
}

#[test]
fn control_flow_try_catch_finally_and_errors() {
    let root = parse_ok(
        "fun f() {\n\
         val r = try { work() } catch (e: Exception) { recover(e) } finally { cleanup() }\n\
         }\n",
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_TRY_EXPR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CATCH_CLAUSE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FINALLY_CLAUSE), 1);

    let (_, no_clause) = parse_codes("fun f() { try { 1 } }\n");
    assert!(no_clause.contains(&DiagnosticKind::KExpectedCatchOrFinally));

    let (_, default_val) = parse_codes("fun f() { try { 1 } catch (e: Exception = ex) {} }\n");
    assert!(default_val.contains(&DiagnosticKind::KCatchParamNoDefault));

    for src in [
        "fun f() { try { 1 } catch (val e: Exception) {} }\n",
        "fun f() { try { 1 } catch (var e: Exception) {} }\n",
    ] {
        let (_, codes) = parse_codes(src);
        assert!(
            codes.contains(&DiagnosticKind::KValVarNotAllowedInCatchParam),
            "{src}"
        );
    }

    let (_, bad_catch) = parse_codes("fun f() { try { 1 } catch (1) {} }\n");
    assert!(bad_catch.contains(&DiagnosticKind::KUnexpectedInCatchClause));
}

#[test]
fn loops_jumps_labels_and_statement_separators() {
    let root = parse_ok(
        "fun f(xs: List<Pair<Int, Int>>) {\n\
         outer@ for ((a, b) in xs) {\n\
             while (a > 0) { break@outer }\n\
             do { continue@outer } while (b > 0)\n\
         }\n\
         if (xs.isEmpty()) throw IllegalStateException()\n\
         return\n\
         }\n",
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_FOR_STMT), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_DESTRUCTURING_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_WHILE_STMT), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_DO_WHILE_STMT), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_JUMP_EXPR), 4);
    assert_eq!(count_kind(&root, SyntaxKind::KT_LABEL), 2);

    let (_, for_mod) = parse_codes("fun f() { for (vararg x in xs) {} }\n");
    assert!(for_mod.contains(&DiagnosticKind::KModifierNotAllowedInForParam));

    let (_, for_val) = parse_codes("fun f() { for (val x in xs) {} }\n");
    assert!(for_val.contains(&DiagnosticKind::KValVarNotAllowedInForParam));

    let (_, do_no_while) = parse_codes("fun f() { do { step() } }\n");
    assert!(do_no_while.contains(&DiagnosticKind::KExpectedWhileKeyword));

    let (_, space_label) = parse_codes("fun f() { return @outer 1 }\n");
    assert!(space_label.contains(&DiagnosticKind::KSpaceBeforeLabel));

    let (_, bare_throw) = parse_codes("fun f() { throw }\n");
    assert!(bare_throw.contains(&DiagnosticKind::KThrowRequiresExpression));

    for src in [
        "fun f() { val a = 1 val b = 2 }\n",
        "fun f() { a() 1 }\n",
        "fun f() { 1 2 }\n",
    ] {
        let (_, codes) = parse_codes(src);
        assert!(
            codes.contains(&DiagnosticKind::KMissingStatementSeparator),
            "{src}"
        );
    }
}

#[test]
fn types_nullable_function_context_definitely_non_null_and_projections() {
    for (ty_src, expected_kind) in [
        ("String?", SyntaxKind::KT_NULLABLE_TYPE),
        ("(Int, x: String) -> Unit", SyntaxKind::KT_FUNCTION_TYPE),
        ("A.(B) -> C", SyntaxKind::KT_FUNCTION_TYPE),
        ("A?.(B) -> C", SyntaxKind::KT_FUNCTION_TYPE),
        ("suspend () -> Unit", SyntaxKind::KT_FUNCTION_TYPE),
        (
            "context(A, B) () -> Unit",
            SyntaxKind::KT_CONTEXT_RECEIVER_LIST,
        ),
        ("T & Any", SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE),
        (
            "Map<in String, out List<*>>",
            SyntaxKind::KT_TYPE_PROJECTION,
        ),
    ] {
        let parsed = parse_kotlin_type_as::<KtSourceFile>(ty_src);
        assert!(parsed.ok(), "`{ty_src}`: {:?}", parsed.errors());
        let root = parsed.tree().syntax().clone();
        assert!(count_kind(&root, expected_kind) >= 1, "`{ty_src}`");
    }

    for src in ["val x: String?? = null\n", "val f: A??.() -> Unit = {}\n"] {
        let (_, codes) = parse_codes(src);
        assert!(
            codes.contains(&DiagnosticKind::KNullableTypeMultiple),
            "{src}"
        );
    }

    let (_, dup_suspend) = parse_codes("val f: suspend suspend () -> Unit = {}\n");
    assert!(dup_suspend.contains(&DiagnosticKind::KDuplicateSuspendModifier));

    let (_, bad_dnn) = parse_codes("val x: T & = null\n");
    assert!(bad_dnn.contains(&DiagnosticKind::KUnexpectedInDefinitelyNonNullType));
}

#[test]
fn types_function_type_error_diagnostics() {
    let cases = [
        (
            "val f: (x: Int = 1) -> Unit = {}\n",
            DiagnosticKind::KFunTypeParamNoDefault,
        ),
        (
            "val f: (vararg x: Int) -> Unit = {}\n",
            DiagnosticKind::KModifierNotAllowedInFunType,
        ),
        (
            "val f: (in Int) -> Unit = {}\n",
            DiagnosticKind::KModifierNotAllowedInFunType,
        ),
        (
            "val f: (val x: Int) -> Unit = {}\n",
            DiagnosticKind::KValVarNotAllowedInFunType,
        ),
        (
            "val f: (var x: Int) -> Unit = {}\n",
            DiagnosticKind::KValVarNotAllowedInFunType,
        ),
        (
            "val f: Receiver (Int) -> Unit = {}\n",
            DiagnosticKind::KExpectedDotBeforeFunType,
        ),
    ];
    for (src, expected) in cases {
        let (_, codes) = parse_codes(src);
        assert!(
            codes.contains(&expected),
            "expected {expected:?} for `{src}`, got {codes:?}"
        );
    }
}

#[test]
fn types_argument_speculation_bound() {
    // Below MAX_TYPE_ARGUMENT_TOKENS (512): 200 type args (~400 tokens) parses as type args.
    let within_args = vec!["A"; 200].join(", ");
    let within_src = format!("fun f() {{ g<{within_args}>() }}\n");
    let within_root = parse_ok(&within_src);
    assert_eq!(count_kind(&within_root, SyntaxKind::KT_TYPE_ARG_LIST), 1);
    assert_eq!(count_kind(&within_root, SyntaxKind::KT_BINARY_EXPR), 0);

    // Above MAX_TYPE_ARGUMENT_TOKENS (512): 260 type args (~520 tokens) bails out to `<`.
    let over_args = vec!["A"; 260].join(", ");
    let over_src = format!("fun f() {{ g<{over_args}>() }}\n");
    let (over_root, _) = parse_codes(&over_src);
    assert_eq!(count_kind(&over_root, SyntaxKind::KT_TYPE_ARG_LIST), 0);
    assert!(count_kind(&over_root, SyntaxKind::KT_BINARY_EXPR) >= 1);

    // Genuine comparison chain never misclassifies `< ... >` as type arguments.
    let cmp_root = parse_ok("val b = a < b && c > d\n");
    assert_eq!(count_kind(&cmp_root, SyntaxKind::KT_TYPE_ARG_LIST), 0);
    assert_eq!(count_kind(&cmp_root, SyntaxKind::KT_BINARY_EXPR), 3);
}

#[test]
fn targeted_parser_diagnostic_codes_expressions_and_statements() {
    let cases = [
        ("@[] fun f() {}\n", DiagnosticKind::KAnnotationWithoutName),
        (
            "val x = ()\n",
            DiagnosticKind::KEmptyParenthesizedExpression,
        ),
        ("fun f() { return@ }\n", DiagnosticKind::KExpectedLabelName),
        (
            "val x = Foo::\n",
            DiagnosticKind::KUnexpectedAfterCallableRef,
        ),
        ("val x = a as\n", DiagnosticKind::KUnexpectedInAsExpression),
        (
            "val x = a is\n",
            DiagnosticKind::KUnexpectedInCheckExpression,
        ),
        (
            "val x = a in\n",
            DiagnosticKind::KUnexpectedInCheckExpression,
        ),
        (
            "val x = [, 1]\n",
            DiagnosticKind::KUnexpectedInCollectionLiteral,
        ),
        (
            "fun f() { val () = p }\n",
            DiagnosticKind::KUnexpectedInDestructuringPattern,
        ),
        (
            "fun f() { do ) while (true) }\n",
            DiagnosticKind::KUnexpectedInDoBody,
        ),
        (
            "val x = a ?:\n",
            DiagnosticKind::KUnexpectedInElvisExpression,
        ),
        (
            "fun f() { for (x in xs) }\n",
            DiagnosticKind::KUnexpectedInForBody,
        ),
        (
            "fun f() { for (x in ) {} }\n",
            DiagnosticKind::KUnexpectedInForHeader,
        ),
        (
            "fun f() { if (true) }\n",
            DiagnosticKind::KUnexpectedInIfBody,
        ),
        ("val x = a[]\n", DiagnosticKind::KUnexpectedInIndexArguments),
        ("val f = { ) }\n", DiagnosticKind::KUnexpectedInLambdaBody),
        (
            "fun f() { run { x -> ) } }\n",
            DiagnosticKind::KUnexpectedInLambdaBody,
        ),
        (
            "val f = { @Ann x -> x }\n",
            DiagnosticKind::KUnexpectedInLambdaParameters,
        ),
        (
            "val x = object : Foo\n",
            DiagnosticKind::KUnexpectedInObjectLiteral,
        ),
        ("fun f(1) {}\n", DiagnosticKind::KUnexpectedInParameterList),
        (
            "fun f() { lbl@ }\n",
            DiagnosticKind::KUnexpectedInPrimaryExpression,
        ),
        (
            "val x = 1..\n",
            DiagnosticKind::KUnexpectedInRangeExpression,
        ),
        (
            "val s = \"${}\"\n",
            DiagnosticKind::KUnexpectedInStringTemplate,
        ),
        (
            "fun f() { while (true) }\n",
            DiagnosticKind::KUnexpectedInWhileBody,
        ),
    ];
    for (src, expected) in cases {
        let (_, codes) = parse_codes(src);
        assert!(
            codes.contains(&expected),
            "expected {expected:?} for `{src}`, got {codes:?}"
        );
    }
}

#[test]
fn targeted_parser_diagnostic_codes_types_decls_and_when() {
    let cases = [
        ("class C : {}\n", DiagnosticKind::KUnexpectedInSuperTypeList),
        (
            "val x: List<> = null\n",
            DiagnosticKind::KUnexpectedInTypeArgumentList,
        ),
        (
            "class C where T : Any\n",
            DiagnosticKind::KUnexpectedInTypeConstraintList,
        ),
        (
            "class C<T> where T : {}\n",
            DiagnosticKind::KUnexpectedInTypeConstraintList,
        ),
        (
            "class C<> {}\n",
            DiagnosticKind::KUnexpectedInTypeParameterList,
        ),
        (
            "fun f(x: Int) { when (x) { 1 -> } }\n",
            DiagnosticKind::KUnexpectedInWhenBody,
        ),
        (
            "fun f(x: Any) { when (x) { is -> 1 } }\n",
            DiagnosticKind::KUnexpectedInWhenCondition,
        ),
        (
            "fun f(x: Int) { when (x) { 1, ) -> 2 } }\n",
            DiagnosticKind::KUnexpectedInWhenEntry,
        ),
        (
            "fun f() { try { ) } finally {} }\n",
            DiagnosticKind::KUnexpectedInStatement,
        ),
    ];
    for (src, expected) in cases {
        let (_, codes) = parse_codes(src);
        assert!(
            codes.contains(&expected),
            "expected {expected:?} for `{src}`, got {codes:?}"
        );
    }
}
