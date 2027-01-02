// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every place that takes a Java statement expression (JLS 14.8) reports
//! another expression the same way, as javac 27.0.1.1 does.

use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::ParseMode;
use vlie_syntax_kind::SyntaxKind;

use vlie_parser_java::parse_java_raw;

use DiagnosticKind::{
    JExpectedExpr as Operand, JExpectedRParen as RParen, JExpectedSemicolon as Semicolon,
    JNotAStatement as NotAStatement,
};

/// The errors of `statement` in a method body, each with the text it covers.
fn errors(statement: &str) -> Vec<(DiagnosticKind, String)> {
    let source = format!("class A {{ void f() {{ {statement} }} }}");
    let parse = parse_java_raw(&source, ParseMode::Full);
    assert_eq!(parse.cst().text().to_string(), source, "lossless tree");
    parse
        .errors
        .iter()
        .map(|d| (d.kind, source[std::ops::Range::from(d.range)].to_owned()))
        .collect()
}

/// The texts `statement` reports as no statement, when it has no other error.
fn not_statements(statement: &str) -> Vec<String> {
    errors(statement)
        .into_iter()
        .map(|(kind, text)| {
            assert_eq!(kind, NotAStatement, "{statement}: {text:?}");
            text
        })
        .collect()
}

/// The forms an expression takes as a statement, as an operand of a `for`
/// and as the body of a `switch` rule.
const PLACES: [&str; 7] = [
    "{};",
    "for ({}; ; ) {}",
    "for (i++, {}; ; ) {}",
    "for ({}, i++; ; ) {}",
    "for (; ; {}) {}",
    "for (; ; i++, {}) {}",
    "switch (i) { case 1 -> {}; default -> i++; }",
];

#[test]
fn an_expression_with_an_effect_stands_in_every_place() {
    for expression in [
        "x = 1",
        "x += 1",
        "++x",
        "--x",
        "x++",
        "x--",
        "f()",
        "this.f()",
        "new A()",
        "new A() {}",
    ] {
        for place in PLACES {
            let statement = place.replacen("{}", expression, 1);
            assert_eq!(not_statements(&statement), [""; 0], "{statement}");
        }
    }
}

#[test]
fn another_expression_is_reported_whole_in_every_place() {
    for expression in [
        "x",
        "1",
        "x + 1",
        "-x",
        "+ +x",
        "(x = 1)",
        "(x++)",
        "((f()))",
        "a[0]",
        "this.x",
        "x == 1",
        "b ? x++ : x--",
        "new int[1]",
        "A::new",
        "int.class",
        "x + f()",
    ] {
        for place in PLACES {
            let statement = place.replacen("{}", expression, 1);
            assert_eq!(not_statements(&statement), [expression], "{statement}");
        }
    }
}

#[test]
fn each_operand_of_a_for_is_judged_on_its_own() {
    for (statement, expected) in [
        ("for (x = 1, x + 1, i++; ; ) {}", &["x + 1"][..]),
        ("for (x, -x; ; i++, 1, 2) {}", &["x", "-x", "1", "2"]),
        ("for (/* a */ x /* b */ ; ; ) {}", &["x"]),
        ("for (int j = 0, k = j; ; ) {}", &[]),
        ("for (; x < 1; ) {}", &[]),
        ("for (Object o : xs) {}", &[]),
        ("for (int[]; ; ) {}", &["int[]"]),
        ("for (x; ; ) for (; ; 1) y;", &["x", "1", "y"]),
    ] {
        assert_eq!(not_statements(statement), expected, "{statement}");
    }
}

/// An operand that lacks a part is reported for that part: the expression
/// around it isn't judged as well.
#[test]
fn a_missing_operand_is_reported_as_missing_alone() {
    for (statement, count) in [
        ("for (i++, ; ; ) {}", 1),
        ("for (; ; , i++) {}", 1),
        ("for (; ; i++, ) {}", 1),
        ("for (; ; x = 1, , ) {}", 2),
        ("x + ;", 1),
        ("for (x + ; ; ) {}", 1),
        ("for (; ; x + ) {}", 1),
    ] {
        let kinds: Vec<_> = errors(statement)
            .into_iter()
            .map(|(kind, _)| kind)
            .collect();
        assert_eq!(kinds, vec![Operand; count], "{statement}");
    }
}

#[test]
fn an_error_after_the_operand_keeps_both_reports() {
    for (statement, expected) in [
        ("for (; ; x + 1 {}", &[NotAStatement, RParen][..]),
        ("for (; ; i++ {}", &[RParen]),
        ("x", &[NotAStatement, Semicolon]),
    ] {
        let kinds: Vec<_> = errors(statement)
            .into_iter()
            .map(|(kind, _)| kind)
            .collect();
        assert_eq!(kinds, expected, "{statement}");
    }
}

/// A report changes no node: the operands of both kinds sit in the same
/// place of the same statement.
#[test]
fn a_report_leaves_the_tree_of_the_statement_as_it_is() {
    let outline = |statement: &str| -> Vec<SyntaxKind> {
        let source = format!("class A {{ void f() {{ {statement} }} }}");
        let root = parse_java_raw(&source, ParseMode::Full).cst();
        let statement = root
            .descendants()
            .find(|n| n.kind() == SyntaxKind::FOR_STMT);
        statement
            .expect("a for statement")
            .children_with_tokens()
            .map(|e| e.kind())
            .map(|kind| match kind {
                SyntaxKind::NAME_EXPR => SyntaxKind::POSTFIX_EXPR,
                other => other,
            })
            .collect()
    };
    for (reported, accepted) in [
        (
            "for (x; x < 1; y, z) x++;",
            "for (x++; x < 1; y++, z++) x++;",
        ),
        ("for (x, y; ; ) { }", "for (x++, y++; ; ) { }"),
    ] {
        assert_eq!(outline(reported), outline(accepted), "{reported}");
    }
}
