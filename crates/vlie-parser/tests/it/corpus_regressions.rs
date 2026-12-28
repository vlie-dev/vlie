// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Valid sources of the upstream corpora that the parsers once rejected or
//! wrapped in an `ERROR` node (`REQ-8078`, `REQ-8122`).

use vlie_common::SyntaxKind;
use vlie_parser::{AstNode, ParseMode, parse_java, parse_kotlin};

fn java_errors(source: &str) -> Vec<String> {
    let parse = parse_java(source, ParseMode::Full);
    parse
        .errors()
        .iter()
        .map(|e| e.code().to_string())
        .collect()
}

fn kotlin_error_nodes(source: &str) -> (usize, usize) {
    let parse = parse_kotlin(source, ParseMode::Full);
    let nodes = parse
        .tree()
        .syntax()
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::ERROR)
        .count();
    (nodes, parse.errors().len())
}

#[test]
fn yield_of_a_pre_increment_is_a_yield_statement() {
    let source = "class A { int f(int a) { return switch (a) { \
                  case 1: yield ++a; case 2: yield --a; default: yield 0; }; } }";
    assert_eq!(java_errors(source), Vec::<String>::new());
}

#[test]
fn yield_followed_by_an_increment_and_a_semicolon_is_not_a_yield_statement() {
    // `yield++;` increments a variable named `yield`, as in javac.
    let source = "class A { void f() { int yield = 0; yield++; yield--; } }";
    assert_eq!(java_errors(source), Vec::<String>::new());
}

#[test]
fn a_class_literal_may_start_a_statement() {
    for statement in [
        "Integer[].class.toString();",
        "int[].class.getName();",
        "int[][].class.getName();",
        "char.class.toString();",
        "void.class.toString();",
        "java.lang.String[].class.getName();",
    ] {
        let source = format!("class A {{ void f() {{ {statement} }} }}");
        assert_eq!(java_errors(&source), Vec::<String>::new(), "{statement}");
    }
}

#[test]
fn an_array_type_without_a_name_is_still_rejected() {
    for statement in ["Integer[] ;", "int[] ;", "java.lang.String[] ;"] {
        let source = format!("class A {{ void f() {{ {statement} }} }}");
        assert!(!java_errors(&source).is_empty(), "{statement}");
    }
}

#[test]
fn an_array_local_variable_declaration_still_parses() {
    let source = "class A { void f() { Integer[] a = null; int[][] b; java.lang.String[] c; } }";
    assert_eq!(java_errors(source), Vec::<String>::new());
}

#[test]
fn a_getter_after_a_where_clause_on_the_same_line_is_not_an_error() {
    let source = "val <T> T.p: String where T : CharSequence, T : Appendable get() = \"\"\n\
                  var <T> T.q: String where T : CharSequence get() = \"\" set(value) {}\n";
    assert_eq!(kotlin_error_nodes(source), (0, 0));
}

#[test]
fn a_where_clause_still_ends_at_a_newline_or_an_initializer() {
    let source = "val <T> T.p: String where T : CharSequence\n    get() = \"\"\n\
                  fun <T> f(x: T): T where T : Any = x\n\
                  fun <T> g(x: T): T where T : Any { return x }\n";
    assert_eq!(kotlin_error_nodes(source), (0, 0));
}

#[test]
fn get_calls_after_a_lambda_local_property_are_statements() {
    let source =
        include_str!("../../../../tests/diagnostics/kotlin/01-syntax/GetAfterLocalProperty.kt");
    let parse = parse_kotlin(source, ParseMode::Full);
    let tree = parse.tree();
    let getters = tree
        .syntax()
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::KT_GETTER)
        .count();
    assert_eq!(getters, 0, "get calls must not become property getters");
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
}
