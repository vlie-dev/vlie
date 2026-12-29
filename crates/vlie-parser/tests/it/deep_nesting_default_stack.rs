// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Default-stack (2 MiB) deep-nesting regressions for the Java and Kotlin
//! parsers (`REQ-9889`).

use vlie_common::{DiagnosticKind, depth};
use vlie_parser::{AstNode, ParseMode, parse_java, parse_kotlin};

/// The stack size the Rust runtime gives a spawned thread by default. Setting
/// it explicitly ensures `RUST_MIN_STACK` cannot widen the test stack.
const DEFAULT_THREAD_STACK: usize = 2 * 1024 * 1024;

fn on_default_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(DEFAULT_THREAD_STACK)
        .spawn(f)
        .expect("spawn default-stack thread")
        .join()
        .expect("default-stack thread completed without stack overflow")
}

#[test]
fn kotlin_parser_survives_max_depth_nested_expressions_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        // Parenthesized expression at MAX_DEPTH - 1 (fits budget cleanly) and MAX_DEPTH.
        (
            "parens_within",
            format!("fun f() = {}1{}\n", "(".repeat(n - 1), ")".repeat(n - 1)),
            false,
        ),
        (
            "parens_at_limit",
            format!("fun f() = {}1{}\n", "(".repeat(n), ")".repeat(n)),
            true,
        ),
        // Unary prefix chain (sibling construct).
        (
            "unary_within",
            format!("fun f(x: Boolean) = {}x\n", "!".repeat(n - 1)),
            false,
        ),
        // Right-nested assignment / elvis chain (sibling construct).
        (
            "elvis_within",
            format!("fun f(a: Int?) = {}1\n", "a ?: ".repeat(n - 1)),
            false,
        ),
        // Nested calls (sibling construct).
        (
            "calls_within",
            format!("fun f() = {}1{}\n", "g(".repeat(n - 1), ")".repeat(n - 1)),
            false,
        ),
        // Nested lambdas (sibling construct).
        (
            "lambdas_within",
            format!("fun f() = {}1{}\n", "{ ".repeat(n - 1), " }".repeat(n - 1)),
            false,
        ),
        // Deeply nested generic type arguments (sibling construct).
        (
            "generic_types_within",
            format!(
                "val x: {}Int{} = TODO()\n",
                "L<".repeat(n - 1),
                ">".repeat(n - 1)
            ),
            false,
        ),
        (
            "generic_types_past_limit",
            format!(
                "val x: {}Int{} = TODO()\n",
                "L<".repeat(n + 100),
                ">".repeat(n + 100)
            ),
            true,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_kotlin(&source, ParseMode::Full);
            assert_eq!(
                parse.tree().syntax().text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::KInternalLimit),
                    "{label}: expected KInternalLimit, got {kinds:?}"
                );
            } else {
                assert!(kinds.is_empty(), "{label}: unexpected errors {kinds:?}");
            }
        }
    });
}

#[test]
fn kotlin_parser_survives_max_depth_nested_statements_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        (
            "while_blocks_within",
            format!(
                "fun f(c: Boolean) {{\n{}val x = 1{}\n}}\n",
                "while (c) { ".repeat(n - 1),
                " }".repeat(n - 1)
            ),
            false,
        ),
        (
            "while_blocks_past_limit",
            format!(
                "fun f(c: Boolean) {{\n{}val x = 1{}\n}}\n",
                "while (c) { ".repeat(n + 100),
                " }".repeat(n + 100)
            ),
            true,
        ),
        (
            "if_else_chain_within",
            format!(
                "fun f(c: Boolean) {{\n{}{{ val x = 1 }}\n}}\n",
                "if (c) 1 else ".repeat(n - 1)
            ),
            false,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_kotlin(&source, ParseMode::Full);
            assert_eq!(
                parse.tree().syntax().text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::KInternalLimit),
                    "{label}: expected KInternalLimit, got {kinds:?}"
                );
            } else {
                assert!(kinds.is_empty(), "{label}: unexpected errors {kinds:?}");
            }
        }
    });
}

#[test]
fn java_parser_survives_max_depth_nested_expressions_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        (
            "parens_within",
            format!(
                "class C {{ int x = {}1{}; }}",
                "(".repeat(n - 1),
                ")".repeat(n - 1)
            ),
            false,
        ),
        (
            "parens_at_limit",
            format!("class C {{ int x = {}1{}; }}", "(".repeat(n), ")".repeat(n)),
            true,
        ),
        (
            "unary_within",
            format!("class C {{ boolean x = {}true; }}", "!".repeat(n - 1)),
            false,
        ),
        (
            "ternary_within",
            format!(
                "class C {{ int f(boolean c) {{ return {}1; }} }}",
                "c ? 0 : ".repeat(n - 2)
            ),
            false,
        ),
        (
            "calls_within",
            format!(
                "class C {{ int x = {}1{}; }}",
                "g(".repeat(n - 1),
                ")".repeat(n - 1)
            ),
            false,
        ),
        (
            "generic_types_within",
            format!(
                "class C {{ {}String{} x; }}",
                "L<".repeat(n - 1),
                ">".repeat(n - 1)
            ),
            false,
        ),
        (
            "generic_types_past_limit",
            format!(
                "class C {{ {}String{} x; }}",
                "L<".repeat(n + 100),
                ">".repeat(n + 100)
            ),
            true,
        ),
        (
            "record_patterns_within",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}int x{}; }} }}",
                "R(".repeat(n - 2),
                ")".repeat(n - 2)
            ),
            false,
        ),
        (
            "record_patterns_past_limit",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}int x{}; }} }}",
                "R(".repeat(n + 100),
                ")".repeat(n + 100)
            ),
            true,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_java(&source, ParseMode::Full);
            assert_eq!(
                parse.tree().syntax().text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::JInternalLimit),
                    "{label}: expected JInternalLimit, got {kinds:?}"
                );
            } else {
                assert!(kinds.is_empty(), "{label}: unexpected errors {kinds:?}");
            }
        }
    });
}

#[test]
fn java_parser_survives_max_depth_nested_statements_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        (
            "while_within",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "while (c) ".repeat(n - 1)
            ),
            false,
        ),
        (
            "while_past_limit",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "while (c) ".repeat(n + 100)
            ),
            true,
        ),
        (
            "blocks_within",
            format!(
                "class C {{ void f() {{ {};{} }} }}",
                "{ ".repeat(n - 1),
                " }".repeat(n - 1)
            ),
            false,
        ),
        (
            "if_else_chain_within",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "if (c) ; else ".repeat(n - 1)
            ),
            false,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_java(&source, ParseMode::Full);
            assert_eq!(
                parse.tree().syntax().text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::JInternalLimit),
                    "{label}: expected JInternalLimit, got {kinds:?}"
                );
            } else {
                assert!(kinds.is_empty(), "{label}: unexpected errors {kinds:?}");
            }
        }
    });
}

/// A shape that nests: what comes before it, then what opens and what closes
/// one level.
struct Shape {
    label: &'static str,
    before: &'static str,
    open: &'static str,
    close: &'static str,
}

const fn shape(
    label: &'static str,
    before: &'static str,
    open: &'static str,
    close: &'static str,
) -> Shape {
    Shape {
        label,
        before,
        open,
        close,
    }
}

/// Parses each shape 20 levels deep, which reports nothing the shape's own
/// text doesn't, and `levels` deep, which reports `limit`. Both trees hold the
/// whole text.
fn assert_nesting_is_bounded(
    shapes: &'static [Shape],
    levels: usize,
    limit: DiagnosticKind,
    parse: fn(&str) -> (String, Vec<DiagnosticKind>),
) {
    on_default_stack(move || {
        for shape in shapes {
            for (levels, reaches_limit) in [(20, false), (levels, true)] {
                let source = format!(
                    "{}{}{}",
                    shape.before,
                    shape.open.repeat(levels),
                    shape.close.repeat(levels)
                );
                let (text, kinds) = parse(&source);
                assert!(text == source, "{} x {levels} loses text", shape.label);
                assert_eq!(
                    kinds.contains(&limit),
                    reaches_limit,
                    "{} x {levels}: {kinds:?}",
                    shape.label
                );
            }
        }
    });
}

fn kotlin_text_and_errors(source: &str) -> (String, Vec<DiagnosticKind>) {
    let parse = parse_kotlin(source, ParseMode::Full);
    let kinds = parse.errors().iter().map(|d| d.kind).collect();
    (parse.tree().syntax().text().to_string(), kinds)
}

fn java_text_and_errors(source: &str) -> (String, Vec<DiagnosticKind>) {
    let parse = parse_java(source, ParseMode::Full);
    let kinds = parse.errors().iter().map(|d| d.kind).collect();
    (parse.tree().syntax().text().to_string(), kinds)
}

/// A declaration reaches the next one through a body, a default value, a
/// delegate or an annotation argument, on the native stack.
#[test]
fn kotlin_nested_declarations_are_bounded_on_default_stack() {
    static SHAPES: &[Shape] = &[
        shape("classes", "", "class A { ", "}"),
        shape("functions", "", "fun f() { ", "}"),
        shape("object expressions", "val x = ", "object { val y = ", "}"),
        shape("enum entries", "", "enum class E { A { ", "} }"),
        shape("annotation arguments", "", "@A(fun() { ", "}) val x = 1"),
        shape("default values", "", "fun f(x: Any = fun() { ", "}) {}"),
        shape("initializers", "", "class A { init { ", "} }"),
        shape("constructors", "", "class A { constructor() { ", "} }"),
        shape("delegates", "class A : B by ", "object : B by ", "c {}"),
        shape("super arguments", "", "class A : B(object { ", "})"),
        shape("getters", "", "val x: Int\n get() { ", "}\n"),
        shape("type annotations", "", "val x: @A(fun() { ", "}) Int = 1"),
        shape("generic type annotations", "val x: ", "@A<", "B> C"),
        shape("generic projection annotations", "val x: L<", "@A<", "B> C"),
        shape("generic supertype annotations", "class X : ", "@A<", "B> C"),
        shape("generic receiver annotations", "fun ", "(@A<", "B> C).f"),
        shape("generic declaration annotations", "", "@A<", "B> C"),
        shape("function type annotations", "val x: ", "(@A<", "B> C) -> D"),
    ];
    assert_nesting_is_bounded(
        SHAPES,
        5_000,
        DiagnosticKind::KInternalLimit,
        kotlin_text_and_errors,
    );
}

/// A prefix, such as a label, nests to the right with no closing token. A
/// chain nests to the left, one node per link, with no nesting in the parser.
#[test]
fn kotlin_prefixes_and_chains_are_bounded_on_default_stack() {
    static SHAPES: &[Shape] = &[
        shape("labels", "fun f() { ", "l@ ", ""),
        shape("annotated labels", "fun f() { ", "@A l@ ", ""),
        shape("assignments", "fun f() { ", "a = ", ""),
        shape("member accesses", "val x = a", ".b", ""),
        shape("operators", "val x = a", " + a", ""),
        shape("postfix operators", "val x = a", "!!", ""),
        shape("casts", "val x = a", " as A", ""),
    ];
    assert_nesting_is_bounded(
        SHAPES,
        13_000,
        DiagnosticKind::KInternalLimit,
        kotlin_text_and_errors,
    );
}

#[test]
fn java_nested_declarations_and_chains_are_bounded_on_default_stack() {
    static SHAPES: &[Shape] = &[
        shape("classes", "", "class A { ", "}"),
        shape(
            "anonymous classes",
            "class A { Object x = ",
            "new Object() { Object y = ",
            "; }",
        ),
        shape(
            "local classes",
            "class A { void f() { ",
            "class B { void f() { ",
            "} }",
        ),
        shape("enum constants", "", "enum E { A { ", "} }"),
        shape("annotation arrays", "@A(", "{", "}"),
        shape("annotations", "", "@A(", ")"),
        shape("member accesses", "class A { int x = a", ".b", ""),
        shape("operators", "class A { int x = a", " + a", ""),
    ];
    assert_nesting_is_bounded(
        SHAPES,
        13_000,
        DiagnosticKind::JInternalLimit,
        java_text_and_errors,
    );
}
