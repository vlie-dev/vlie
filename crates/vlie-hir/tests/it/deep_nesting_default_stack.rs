// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Default-stack (2 MiB) deep-nesting regressions for Java and Kotlin HIR
//! lowering (`REQ-9889`).

use vlie_common::depth;
use vlie_hir::{Expr, file_functions, function_body};
use vlie_salsa::TestDb;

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
fn java_lowering_survives_max_depth_nested_expressions_and_statements_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        (
            "parens",
            format!(
                "class C {{ int f() {{ return {}1{}; }} }}",
                "(".repeat(n - 2),
                ")".repeat(n - 2)
            ),
        ),
        (
            "unary",
            format!(
                "class C {{ boolean f(boolean x) {{ return {}x; }} }}",
                "!".repeat(n - 2)
            ),
        ),
        (
            "ternary",
            format!(
                "class C {{ int f(boolean c) {{ return {}1; }} }}",
                "c ? 0 : ".repeat(n - 2)
            ),
        ),
        (
            "while_stmts",
            format!(
                "class C {{ void f(boolean c) {{ {}int x = 1; }} }}",
                "while (c) ".repeat(n - 2)
            ),
        ),
        (
            "blocks",
            format!(
                "class C {{ void f() {{ {}int x = 1;{} }} }}",
                "{ ".repeat(n - 2),
                " }".repeat(n - 2)
            ),
        ),
        (
            "if_else",
            format!(
                "class C {{ void f(boolean c) {{ {}int x = 1; }} }}",
                "if (c) ; else ".repeat(n - 2)
            ),
        ),
        (
            "record_patterns",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}int x{}; }} }}",
                "R(".repeat(n - 3),
                ")".repeat(n - 3)
            ),
        ),
    ];

    on_default_stack(move || {
        for (label, source) in cases {
            let (mut db, file) = TestDb::single_java(&source);
            db.seal_workspace();
            let funcs = file_functions(db.db(), file);
            assert!(!funcs.is_empty(), "{label}");
            for func in funcs {
                let body = function_body(db.db(), func);
                assert!(
                    body.source_map.diagnostics.is_empty(),
                    "{label}: unexpected lowering diagnostics {:?}",
                    body.source_map.diagnostics
                );
                assert!(
                    !body
                        .body
                        .exprs
                        .iter()
                        .any(|(_, e)| matches!(e, Expr::Missing)),
                    "{label}: lowering dropped an expression as Missing"
                );
            }
        }
    });
}

#[test]
fn kotlin_lowering_survives_max_depth_nested_expressions_and_statements_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        (
            "parens",
            format!("fun f() = {}1{}\n", "(".repeat(n - 1), ")".repeat(n - 1)),
        ),
        (
            "unary",
            format!("fun f(x: Boolean) = {}x\n", "!".repeat(n - 1)),
        ),
        (
            "elvis",
            format!("fun f(a: Int?) = {}1\n", "a ?: ".repeat(n - 1)),
        ),
        (
            "while_blocks",
            format!(
                "fun f(c: Boolean) {{\n{}val x = 1{}\n}}\n",
                "while (c) { ".repeat(n - 2),
                " }".repeat(n - 2)
            ),
        ),
        (
            "if_else",
            format!(
                "fun f(c: Boolean): Int = {}1\n",
                "if (c) 0 else ".repeat(n - 2)
            ),
        ),
        (
            "lambdas",
            format!("fun f() = {}1{}\n", "{ ".repeat(n - 2), " }".repeat(n - 2)),
        ),
    ];

    on_default_stack(move || {
        for (label, source) in cases {
            let (mut db, file) = TestDb::single_kotlin(&source);
            db.seal_workspace();
            let funcs = file_functions(db.db(), file);
            assert!(!funcs.is_empty(), "{label}");
            for func in funcs {
                let body = function_body(db.db(), func);
                assert!(
                    body.source_map.diagnostics.is_empty(),
                    "{label}: unexpected lowering diagnostics {:?}",
                    body.source_map.diagnostics
                );
                assert!(
                    !body
                        .body
                        .exprs
                        .iter()
                        .any(|(_, e)| matches!(e, Expr::Missing)),
                    "{label}: lowering dropped an expression as Missing"
                );
            }
        }
    });
}
