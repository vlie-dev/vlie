// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for the Java and Kotlin parsers (REQ-9441): on any
//! input, a parse ends without panicking, and its tree holds exactly the
//! input text, so recovery never drops or invents source, and text it gives
//! up on is reported (REQ-7601).

use proptest::prelude::*;
use vlie_common::SyntaxKind;
use vlie_parser::lexer::{LexOutput, java, kotlin};
use vlie_parser::{
    AstNode, Diagnostic, ParseMode, SyntaxNode, parse_java, parse_java_module, parse_kotlin,
};

/// Fragments that steer generated input toward declarations, bodies and
/// unbalanced brackets, where recovery does most of its work.
const JAVA_FRAGMENTS: &[&str] = &[
    "class ",
    "interface ",
    "enum ",
    "record ",
    "@A ",
    "void ",
    "int ",
    "x",
    "(",
    ")",
    "{",
    "}",
    "<",
    ">",
    ";",
    ",",
    "=",
    "->",
    "::",
    "\"s\"",
    "'c'",
    "1",
    "/*",
    "*/",
    "//",
    "\n",
    " ",
    "switch ",
    "case ",
    "default",
    "return ",
    "new ",
    "import ",
    "package ",
    ".",
    "?",
    ":",
    "@interface ",
    "sealed ",
    "non-sealed ",
    "permits A ",
    "extends ",
    "implements ",
    "throws ",
    "public ",
    "static ",
    "final ",
    "module ",
    "this",
    "super",
    "[",
    "]",
    "...",
    "&",
    "|",
    "+",
    "++",
    "+=",
    "(int) ",
    "if ",
    "else ",
    "for ",
    "while ",
    "do ",
    "try ",
    "catch ",
    "finally ",
    "throw ",
    "assert ",
    "yield ",
    "synchronized ",
    "instanceof ",
    "when ",
    "class A { ",
    "void f() { ",
    "int y = ",
];

const MODULE_FRAGMENTS: &[&str] = &[
    "module ",
    "open ",
    "requires ",
    "transitive ",
    "static ",
    "exports ",
    "opens ",
    "uses ",
    "provides ",
    "to ",
    "with ",
    "import ",
    "class ",
    "@A ",
    "a",
    ".",
    ",",
    ";",
    "{",
    "}",
    "(",
    ")",
    "*",
    "1",
    "/*",
    "\n",
    " ",
];

const KOTLIN_FRAGMENTS: &[&str] = &[
    "fun ",
    "class ",
    "object ",
    "val ",
    "var ",
    "x",
    "(",
    ")",
    "{",
    "}",
    "<",
    ">",
    ";",
    ",",
    "=",
    "->",
    "::",
    "\"s$x\"",
    "'c'",
    "1",
    "/*",
    "*/",
    "//",
    "\n",
    " ",
    "when ",
    "if ",
    "else ",
    "return ",
    "import ",
    "package ",
    ".",
    "?",
    ":",
    "@A ",
    "const val ",
    "get() ",
    "set(v) ",
    "fun f() { ",
    "fun g() = ",
    "val p = ",
    "val q: Int = ",
    "by lazy { ",
    "init { ",
    "[",
    "]",
    "+",
    "*",
    "is ",
    "!in ",
    "as ",
    "a@",
    "@",
    "&",
    "\"${",
    "typealias A = ",
    "where T : ",
    "for (i in ",
    "while (",
    "do ",
    "try { ",
    "catch (e: ",
    "throw ",
    "context(",
    "fun <T : ",
    "constructor(",
    "suspend ",
    "out ",
];

fn soup(fragments: &'static [&'static str]) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(fragments), 0..60).prop_map(|parts| parts.concat())
}

/// Whether recovery left an `ERROR` node with nothing reported, by the parser
/// or by the lexer: text the parser gave up on and told no one about.
fn hides_an_error(root: &SyntaxNode, errors: &[Diagnostic], lexed: &LexOutput) -> bool {
    errors.is_empty()
        && lexed.diagnostics.is_empty()
        && root.descendants().any(|n| n.kind() == SyntaxKind::ERROR)
}

proptest! {
    #[test]
    fn java_parse_reports_every_error_node(input in soup(JAVA_FRAGMENTS)) {
        let parse = parse_java(&input, ParseMode::Full);
        let lexed = java::token_stream(&input);
        prop_assert!(!hides_an_error(parse.tree().syntax(), parse.errors(), &lexed));
    }

    #[test]
    fn java_module_parse_reports_every_error_node(input in soup(MODULE_FRAGMENTS)) {
        let parse = parse_java_module(&input);
        let lexed = java::token_stream(&input);
        prop_assert!(!hides_an_error(parse.tree().syntax(), parse.errors(), &lexed));
    }

    #[test]
    fn kotlin_parse_reports_every_error_node(input in soup(KOTLIN_FRAGMENTS)) {
        let parse = parse_kotlin(&input, ParseMode::Full);
        let lexed = kotlin::token_stream(&input);
        prop_assert!(!hides_an_error(parse.tree().syntax(), parse.errors(), &lexed));
    }

    #[test]
    fn java_parse_keeps_every_byte_of_any_ascii_input(input in "[\\x00-\\x7f]{0,200}") {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }

    #[test]
    fn java_parse_keeps_every_byte_of_token_soup(input in soup(JAVA_FRAGMENTS)) {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }

    #[test]
    fn java_module_parse_keeps_every_byte_of_token_soup(input in soup(MODULE_FRAGMENTS)) {
        let parse = parse_java_module(&input);
        prop_assert_eq!(parse.tree().syntax().text().to_string(), input);
    }

    #[test]
    fn kotlin_parse_keeps_every_byte_of_any_ascii_input(input in "[\\x00-\\x7f]{0,200}") {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_kotlin(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }

    #[test]
    fn kotlin_parse_keeps_every_byte_of_token_soup(input in soup(KOTLIN_FRAGMENTS)) {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_kotlin(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }
}
