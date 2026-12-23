// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot test infrastructure for parser testing.
//!
//! Provides helpers for inline expect tests.
//!
//! # Usage
//!
//! ```ignore
//! use crate::parser::test_utils::check_java;
//! use expect_test::expect;
//!
//! #[test]
//! fn parse_simple_class() {
//!     check_java(
//!         "class Foo {}",
//!         &expect![[r#"
//!             SOURCE_FILE
//!               IDENT "class"
//!               WHITESPACE " "
//!               IDENT "Foo"
//!               WHITESPACE " "
//!               L_BRACE "{"
//!               R_BRACE "}"
//!         "#]],
//!     );
//! }
//! ```

#![expect(
    clippy::unwrap_used,
    reason = "test and gold-harness helpers: a failed unwrap fails the calling test"
)]

use std::fmt::Write;

use rowan::NodeOrToken;

use crate::parser::{AstNode, SyntaxNode};

/// Format a syntax tree as an indented S-expression string.
///
/// Each node is displayed as its `SyntaxKind` name, indented by depth.
/// Tokens show their text in quotes. Trivia tokens are included (lossless).
///
/// Example output:
/// ```text
/// SOURCE_FILE
///   IDENT "class"
///   WHITESPACE " "
///   IDENT "Foo"
/// ```
pub fn debug_tree(node: &SyntaxNode) -> String {
    let mut buf = String::new();
    debug_tree_recursive(node, &mut buf, 0);
    buf
}

fn debug_tree_recursive(node: &SyntaxNode, buf: &mut String, indent: usize) {
    let padding = "  ".repeat(indent);
    writeln!(buf, "{}{:?}", padding, node.kind()).unwrap();
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) => {
                debug_tree_recursive(&n, buf, indent + 1);
            }
            NodeOrToken::Token(t) => {
                let text = t.text();
                writeln!(buf, "{}  {:?} {:?}", padding, t.kind(), text).unwrap();
            }
        }
    }
}

/// Parse Java source and compare the formatted tree to an inline expect snapshot.
///
/// Uses `expect_test` — run with `UPDATE_EXPECT=1` to auto-update.
pub fn check_java(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_java(input, crate::parser::ParseMode::Full);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse a Java type and compare the formatted tree to an inline expect snapshot.
///
/// Uses `parse_java_type` which invokes the type parser entry point.
pub fn check_java_type(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_java_type(input);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse Java type parameters and compare the formatted tree.
pub fn check_java_type_params(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_java_type_params(input);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse a Java expression and compare the formatted tree.
pub fn check_java_expr(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_java_expr(input);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse a Kotlin type and compare the formatted tree to an inline expect snapshot.
pub fn check_kotlin_type(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_kotlin_type(input);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse a Kotlin expression and compare the formatted tree to an inline expect snapshot.
pub fn check_kotlin_expr(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_kotlin_expr(input);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse a Kotlin source file and compare the formatted tree to an inline expect snapshot.
pub fn check_kotlin(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_kotlin(input, crate::parser::ParseMode::Full);
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

/// Parse a Java module-info.java file and compare the formatted tree.
pub fn check_java_module(input: &str, expect: &expect_test::Expect) {
    let parse = crate::parser::parse_java_module(input);
    assert!(
        parse.errors().is_empty(),
        "expected no parser errors, got: {:#?}",
        parse.errors()
    );
    let tree = parse.tree();
    let formatted = debug_tree(tree.syntax());
    expect.assert_eq(&formatted);
}

#[cfg(test)]
mod tests {
    use expect_test::expect;

    use super::*;

    #[test]
    fn snapshot_helpers_accept_borrowed_expect() {
        check_java_type(
            "int",
            &expect![[r#"
                SOURCE_FILE
                  PRIMITIVE_TYPE
                    INT_KW "int"
            "#]],
        );
        check_java_type_params(
            "<T>",
            &expect![[r#"
                SOURCE_FILE
                  TYPE_PARAM_LIST
                    LT "<"
                    TYPE_PARAM
                      NAME
                        IDENT "T"
                    GT ">"
            "#]],
        );
        check_java_expr(
            "1",
            &expect![[r#"
                SOURCE_FILE
                  LITERAL_EXPR
                    INT_LITERAL "1"
            "#]],
        );
        check_kotlin_type(
            "Int",
            &expect![[r#"
                KT_SOURCE_FILE
                  KT_USER_TYPE
                    KT_NAME_REF
                      IDENT "Int"
            "#]],
        );
        check_kotlin_expr(
            "1",
            &expect![[r#"
                KT_SOURCE_FILE
                  KT_LITERAL_EXPR
                    INT_LITERAL "1"
            "#]],
        );
        check_java(
            "class A {}",
            &expect![[r#"
                SOURCE_FILE
                  CLASS_DECL
                    MODIFIER_LIST
                    CLASS_KW "class"
                    NAME
                      WHITESPACE " "
                      IDENT "A"
                    CLASS_BODY
                      WHITESPACE " "
                      L_BRACE "{"
                      R_BRACE "}"
            "#]],
        );
        check_kotlin(
            "class A",
            &expect![[r#"
                KT_SOURCE_FILE
                  KT_CLASS_DECL
                    KT_CLASS_KW "class"
                    KT_NAME
                      WHITESPACE " "
                      IDENT "A"
            "#]],
        );
        check_java_module(
            "module m {}",
            &expect![[r#"
                SOURCE_FILE
                  MODULE_DECL
                    MODIFIER_LIST
                    IDENT "module"
                    NAME_REF
                      WHITESPACE " "
                      IDENT "m"
                    MODULE_BODY
                      WHITESPACE " "
                      L_BRACE "{"
                      R_BRACE "}"
            "#]],
        );
    }
}
