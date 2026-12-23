// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for the Java and Kotlin parsers (ADR-0407 step 5,
//! REQ-9441): on any input, a parse ends without panicking, and its tree
//! holds exactly the input text, so recovery never drops or invents source.

use proptest::prelude::*;
use vlie_parser::{AstNode, ParseMode, parse_java, parse_kotlin};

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
];

fn soup(fragments: &'static [&'static str]) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(fragments), 0..60).prop_map(|parts| parts.concat())
}

proptest! {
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
