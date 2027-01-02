// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names that operators and other constructs call by convention, as the
//! Kotlin specification's tables of operator conventions list them.

use vlie_core::Language;
use vlie_declaration_resolution::{
    ConventionName, is_component_name, operator_functions, operator_tokens,
};
use vlie_parse_queries::{ParseMode, parse_text};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn every_convention_name_reads_back_as_itself() {
    for &convention in ConventionName::ALL {
        assert_eq!(
            ConventionName::from_name(convention.as_str()),
            Some(convention)
        );
    }
    for name in ["component1", "Plus", "plus ", "", "equals", "toString"] {
        assert_eq!(ConventionName::from_name(name), None, "{name:?}");
    }
}

#[test]
fn a_component_name_ends_with_a_number_from_one_without_leading_zeros() {
    for (name, is_component) in [
        ("component1", true),
        ("component2", true),
        ("component10", true),
        ("component0", false),
        ("component01", false),
        ("component00", false),
        ("component", false),
        ("component1a", false),
        ("component-1", false),
        ("component\u{661}", false),
        ("Component1", false),
        ("acomponent1", false),
    ] {
        assert_eq!(is_component_name(name), is_component, "{name}");
    }
}

#[test]
fn an_operator_calls_the_functions_of_its_expressions() {
    use SyntaxKind as K;
    for (kind, functions) in [
        (K::PLUS, &["plus", "unaryPlus"][..]),
        (K::MINUS, &["minus", "unaryMinus"]),
        (K::STAR, &["times"]),
        (K::SLASH, &["div"]),
        (K::PERCENT, &["rem", "mod"]),
        (K::BANG, &["not"]),
        (K::PLUS_PLUS, &["inc"]),
        (K::MINUS_MINUS, &["dec"]),
        (K::RANGE, &["rangeTo"]),
        (K::RANGE_UNTIL, &["rangeUntil"]),
        (K::KT_IN_KW, &["contains"]),
        (K::LT, &["compareTo"]),
        (K::GT, &["compareTo"]),
        (K::LT_EQ, &["compareTo"]),
        (K::GT_EQ, &["compareTo"]),
        (K::L_BRACKET, &["get", "set"]),
        // `a += b` calls `plusAssign`, or `plus` and assigns.
        (K::PLUS_EQ, &["plusAssign", "plus"]),
        (K::MINUS_EQ, &["minusAssign", "minus"]),
        (K::STAR_EQ, &["timesAssign", "times"]),
        (K::SLASH_EQ, &["divAssign", "div"]),
        (K::PERCENT_EQ, &["remAssign", "modAssign", "rem", "mod"]),
        (K::R_BRACKET, &[]),
        (K::EQ, &[]),
        (K::IDENT, &[]),
    ] {
        let found: Vec<&str> = operator_functions(kind)
            .iter()
            .map(|name| name.as_str())
            .collect();
        assert_eq!(found, functions, "{kind:?}");
    }
}

/// The same character is an operator only in an operator's expression.
#[test]
fn only_an_operator_expression_has_operator_tokens() {
    for (body, operators) in [
        ("a + b", "+"),
        ("a - b * c", "- *"),
        ("-a", "-"),
        ("!a", "!"),
        ("a++", "++"),
        ("--a", "--"),
        ("a[1]", "["),
        ("a[1] = 2", "["),
        ("a += b", "+="),
        ("a in b", "in"),
        // One operator, which the parser keeps as two tokens.
        ("a !in b", "! in"),
        ("a < b", "<"),
        ("a..b", ".."),
        ("a..<b", "..<"),
        ("when (a) { in b -> 1; else -> 2 }", "in"),
        // No operator: a type argument list, a loop, a call and a literal.
        ("f<Int>(a)", ""),
        ("for (x in a) { }", ""),
        ("a == b", ""),
        ("a = b", ""),
        ("a && b", ""),
        ("a!!", ""),
        ("a.b(c)", ""),
    ] {
        let text = format!("fun t() {{ {body} }}");
        let parsed = parse_text("T.kt", &text, Language::Kotlin, ParseMode::Full);
        let root = parsed.cst();
        let mut found: Vec<String> = root
            .descendants()
            .flat_map(|node| operator_tokens(&node).collect::<Vec<_>>())
            .map(|token| token.text().to_owned())
            .collect();
        found.sort();
        let mut expected: Vec<&str> = operators.split_whitespace().collect();
        expected.sort_unstable();
        assert_eq!(found, expected, "{body}");
    }
}

/// `!in` is one operator of Kotlin, which calls `contains`.
#[test]
fn the_exclamation_mark_of_not_in_calls_no_function() {
    for (body, called) in [
        ("!a", "not"),
        ("!(a in b)", "contains not"),
        ("a !in b", "contains"),
        ("when (a) { !in b -> 1; else -> 2 }", "contains"),
        ("when (a) { !b -> 1; else -> 2 }", "not"),
        ("a % b", "mod rem"),
    ] {
        let text = format!("fun t() {{ {body} }}");
        let parsed = parse_text("T.kt", &text, Language::Kotlin, ParseMode::Full);
        let mut found: Vec<&str> = parsed
            .cst()
            .descendants()
            .flat_map(|node| operator_tokens(&node).collect::<Vec<_>>())
            .flat_map(|token| ConventionName::called_by(&token))
            .map(|function| function.as_str())
            .collect();
        found.sort_unstable();
        assert_eq!(found.join(" "), called, "{body}");
    }
}
