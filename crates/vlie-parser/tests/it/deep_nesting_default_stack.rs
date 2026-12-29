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
