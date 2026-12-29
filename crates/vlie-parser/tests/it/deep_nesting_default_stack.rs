// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Default-stack (2 MiB) deep-nesting regressions for the Java and Kotlin
//! parsers (`REQ-9889`).

use vlie_common::{DiagnosticKind, SyntaxKind, depth};
use vlie_parser::{AstNode, ParseMode, SyntaxNode, parse_java, parse_kotlin};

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

/// Iteratively check whether `root` contains a declaration of `kind` whose
/// direct `name_kind` child has text `"after"` (confirming parser recovery
/// kept a following sibling declaration intact after hitting the limit).
fn has_intact_decl_named(
    root: &SyntaxNode,
    decl_kind: SyntaxKind,
    name_kind: SyntaxKind,
    expected: &str,
) -> bool {
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if node.kind() == decl_kind {
            let matches_name = node.children().any(|c| {
                (c.kind() == name_kind && c.text().to_string().trim() == expected)
                    || (c.kind() == SyntaxKind::DECLARATOR
                        && c.children().any(|n| {
                            n.kind() == name_kind && n.text().to_string().trim() == expected
                        }))
            });
            if matches_name {
                return true;
            }
        }
        stack.extend(node.children());
    }
    false
}

#[test]
fn kotlin_parser_survives_max_depth_nested_expressions_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let cases = [
        // Parenthesized expression within budget (fun = 1, n - 2 parens, literal = 1 => n)
        // and past budget with an intact following declaration.
        (
            "parens_within",
            format!("fun f() = {}1{}\n", "(".repeat(n - 2), ")".repeat(n - 2)),
            false,
        ),
        (
            "parens_at_limit",
            format!(
                "fun f() = {}1{}\nfun after() = 1\n",
                "(".repeat(n),
                ")".repeat(n)
            ),
            true,
        ),
        (
            "unary_within",
            format!("fun f(x: Boolean) = {}x\n", "!".repeat(n - 2)),
            false,
        ),
        (
            "elvis_within",
            format!("fun f(a: Int?) = {}1\n", "a ?: ".repeat(n - 2)),
            false,
        ),
        (
            "calls_within",
            format!("fun f() = {}1{}\n", "g(".repeat(n - 2), ")".repeat(n - 2)),
            false,
        ),
        (
            "indices_within",
            format!(
                "fun f(a: Any) = {}0{}\n",
                "a[".repeat(n - 2),
                "]".repeat(n - 2)
            ),
            false,
        ),
        (
            "assignments_within",
            format!("fun f(a: Int) {{ {}1 }}\n", "a = ".repeat((n - 4) / 2)),
            false,
        ),
        (
            "assignments_past_limit",
            format!(
                "fun f(a: Int) {{ {}1 }}\nfun after() = 1\n",
                "a = ".repeat(n + 50)
            ),
            true,
        ),
        (
            "labels_within",
            format!("fun f() = {}1\n", "l@ ".repeat(n - 3)),
            false,
        ),
        (
            "labels_past_limit",
            format!("fun f() = {}1\nfun after() = 1\n", "l@ ".repeat(n + 50)),
            true,
        ),
        (
            "lambdas_within",
            format!("fun f() = {}1{}\n", "{ ".repeat(n - 2), " }".repeat(n - 2)),
            false,
        ),
        (
            "generic_types_within",
            format!(
                "val x: {}Int{} = TODO()\n",
                "L<".repeat(n - 2),
                ">".repeat(n - 2)
            ),
            false,
        ),
        (
            "generic_types_past_limit",
            format!(
                "val x: {}Int{} = TODO()\nfun after() = 1\n",
                "L<".repeat(n + 100),
                ">".repeat(n + 100)
            ),
            true,
        ),
        (
            "paren_types_within",
            format!(
                "val x: {}Int{} = TODO()\n",
                "(".repeat(n - 2),
                ")".repeat(n - 2)
            ),
            false,
        ),
        (
            "function_types_within",
            format!("val x: {}Int = TODO()\n", "() -> ".repeat(n - 2)),
            false,
        ),
        (
            "annotated_types_within",
            format!(
                "val x: {}Int{} = TODO()\n",
                "@A(1) (".repeat((n - 4) / 2),
                ")".repeat((n - 4) / 2)
            ),
            false,
        ),
        (
            "object_literals_within",
            format!(
                "fun f() = {}1{}\n",
                "object { val x = ".repeat((n - 6) / 3),
                " }".repeat((n - 6) / 3)
            ),
            false,
        ),
        (
            "object_literals_past_limit",
            format!(
                "fun f() = {}1{}\nfun after() = 1\n",
                "object { val x = ".repeat(n),
                " }".repeat(n)
            ),
            true,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_kotlin(&source, ParseMode::Full);
            let root = parse.tree().syntax().clone();
            assert_eq!(
                root.text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::KInternalLimit),
                    "{label}: expected KInternalLimit, got {kinds:?}"
                );
                assert!(
                    has_intact_decl_named(
                        &root,
                        SyntaxKind::KT_FUN_DECL,
                        SyntaxKind::KT_NAME,
                        "after"
                    ),
                    "{label}: recovery must preserve following `fun after()`"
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
                "while (c) { ".repeat(n - 3),
                " }".repeat(n - 3)
            ),
            false,
        ),
        (
            "while_blocks_past_limit",
            format!(
                "fun f(c: Boolean) {{\n{}val x = 1{}\n}}\nfun after() = 1\n",
                "while (c) { ".repeat(n + 100),
                " }".repeat(n + 100)
            ),
            true,
        ),
        (
            "if_else_chain_within",
            format!(
                "fun f(c: Boolean) {{\n{}{{ val x = 1 }}\n}}\n",
                "if (c) 1 else ".repeat(n - 3)
            ),
            false,
        ),
        (
            "for_within",
            format!(
                "fun f(xs: List<Int>) {{\n{}val x = 1{}\n}}\n",
                "for (i in xs) { ".repeat(n - 3),
                " }".repeat(n - 3)
            ),
            false,
        ),
        (
            "do_while_within",
            format!(
                "fun f(c: Boolean) {{\n{}val x = 1{}\n}}\n",
                "do { ".repeat(n - 3),
                " } while (c)".repeat(n - 3)
            ),
            false,
        ),
        (
            "try_within",
            format!(
                "fun f() {{\n{}val x = 1{}\n}}\n",
                "try { ".repeat(n - 3),
                " } finally { }".repeat(n - 3)
            ),
            false,
        ),
        (
            "when_within",
            format!(
                "fun f(x: Int) = {}1{}\n",
                "when (x) { else -> ".repeat((n - 4) / 2),
                " }".repeat((n - 4) / 2)
            ),
            false,
        ),
        (
            "local_funs_within",
            format!(
                "fun f() {{ {}val x = 1{} }}\n",
                "fun g() { ".repeat(n - 4),
                " }".repeat(n - 4)
            ),
            false,
        ),
        (
            "local_funs_past_limit",
            format!(
                "fun f() {{ {}val x = 1{} }}\nfun after() = 1\n",
                "fun g() { ".repeat(n + 100),
                " }".repeat(n + 100)
            ),
            true,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_kotlin(&source, ParseMode::Full);
            let root = parse.tree().syntax().clone();
            assert_eq!(
                root.text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::KInternalLimit),
                    "{label}: expected KInternalLimit, got {kinds:?}"
                );
                assert!(
                    has_intact_decl_named(
                        &root,
                        SyntaxKind::KT_FUN_DECL,
                        SyntaxKind::KT_NAME,
                        "after"
                    ),
                    "{label}: recovery must preserve following `fun after()`"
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
                "(".repeat(n - 2),
                ")".repeat(n - 2)
            ),
            false,
        ),
        (
            "parens_at_limit",
            format!(
                "class C {{ int x = {}1{}; int after = 1; }}",
                "(".repeat(n),
                ")".repeat(n)
            ),
            true,
        ),
        (
            "unary_within",
            format!("class C {{ boolean x = {}true; }}", "!".repeat(n - 2)),
            false,
        ),
        (
            "ternary_within",
            format!(
                "class C {{ int f(boolean c) {{ return {}1; }} }}",
                "c ? 0 : ".repeat(n - 3)
            ),
            false,
        ),
        (
            "calls_within",
            format!(
                "class C {{ int x = {}1{}; }}",
                "g(".repeat(n - 2),
                ")".repeat(n - 2)
            ),
            false,
        ),
        (
            "lambdas_within",
            format!("class C {{ Object x = {}1; }}", "() -> ".repeat(n - 2)),
            false,
        ),
        (
            "indices_within",
            format!(
                "class C {{ int x = {}0{}; }}",
                "a[".repeat(n - 2),
                "]".repeat(n - 2)
            ),
            false,
        ),
        (
            "assignments_within",
            format!(
                "class C {{ void f(int a) {{ {}1; }} }}",
                "a = ".repeat(n - 3)
            ),
            false,
        ),
        (
            "generic_types_within",
            format!(
                "class C {{ {}String{} x; }}",
                "L<".repeat(n - 2),
                ">".repeat(n - 2)
            ),
            false,
        ),
        (
            "generic_types_past_limit",
            format!(
                "class C {{ {}String{} x; int after = 1; }}",
                "L<".repeat(n + 100),
                ">".repeat(n + 100)
            ),
            true,
        ),
        (
            "annotated_types_within",
            format!(
                "class C {{ {}String{} x; }}",
                "L<@A(1) ".repeat((n - 4) / 2),
                ">".repeat((n - 4) / 2)
            ),
            false,
        ),
        (
            "record_patterns_within",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}int x{}; }} }}",
                "R(".repeat(n - 3),
                ")".repeat(n - 3)
            ),
            false,
        ),
        (
            "record_patterns_past_limit",
            format!(
                "class C {{ boolean f(Object o) {{ return o instanceof {}int x{}; }} int after = 1; }}",
                "R(".repeat(n + 100),
                ")".repeat(n + 100)
            ),
            true,
        ),
        (
            "anonymous_classes_within",
            format!(
                "class C {{ Object x = {}null{}; }}",
                "new Object() { Object y = ".repeat((n - 4) / 2),
                "; }".repeat((n - 4) / 2)
            ),
            false,
        ),
        (
            "anonymous_classes_past_limit",
            format!(
                "class C {{ Object x = {}null{}; }} class After {{ int after = 1; }}",
                "new Object() { Object y = ".repeat(n),
                "; }".repeat(n)
            ),
            true,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_java(&source, ParseMode::Full);
            let root = parse.tree().syntax().clone();
            assert_eq!(
                root.text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::JInternalLimit),
                    "{label}: expected JInternalLimit, got {kinds:?}"
                );
                assert!(
                    has_intact_decl_named(&root, SyntaxKind::FIELD_DECL, SyntaxKind::NAME, "after"),
                    "{label}: recovery must preserve following `int after = 1;`"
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
    let multi_decl = (0..n + 200)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let many_cases = (0..n + 200)
        .map(|i| format!("case {i}: "))
        .collect::<String>();
    let cases = [
        (
            "while_within",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "while (c) ".repeat(n - 2)
            ),
            false,
        ),
        (
            "while_past_limit",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} void after() {{}} }}",
                "while (c) ".repeat(n + 100)
            ),
            true,
        ),
        (
            "blocks_within",
            format!(
                "class C {{ void f() {{ {};{} }} }}",
                "{ ".repeat(n - 2),
                " }".repeat(n - 2)
            ),
            false,
        ),
        (
            "if_else_chain_within",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "if (c) ; else ".repeat(n - 2)
            ),
            false,
        ),
        (
            "for_within",
            format!(
                "class C {{ void f() {{ {}; }} }}",
                "for (;;) ".repeat(n - 2)
            ),
            false,
        ),
        (
            "do_while_within",
            format!(
                "class C {{ void f(boolean c) {{ {};{} }} }}",
                "do ".repeat(n - 2),
                " while (c);".repeat(n - 2)
            ),
            false,
        ),
        (
            "try_within",
            format!(
                "class C {{ void f() {{ {};{} }} }}",
                "try { ".repeat((n - 4) / 2),
                " } finally { }".repeat((n - 4) / 2)
            ),
            false,
        ),
        (
            "switch_within",
            format!(
                "class C {{ void f(int x) {{ {};{} }} }}",
                "switch (x) { default: ".repeat(n - 2),
                " }".repeat(n - 2)
            ),
            false,
        ),
        (
            "local_classes_within",
            format!(
                "class C {{ void f() {{ {};{} }} }}",
                "class L { void g() { ".repeat((n - 4) / 2),
                " } }".repeat((n - 4) / 2)
            ),
            false,
        ),
        (
            "multi_declarator_flat",
            format!("class C {{ void f() {{ int {multi_decl}; }} }}"),
            false,
        ),
        (
            "many_colon_cases_flat",
            format!("class C {{ void f(int x) {{ switch (x) {{ {many_cases}break; }} }} }}"),
            false,
        ),
    ];

    on_default_stack(move || {
        for (label, source, expect_limit) in cases {
            let parse = parse_java(&source, ParseMode::Full);
            let root = parse.tree().syntax().clone();
            assert_eq!(
                root.text().to_string(),
                source,
                "{label}: tree must stay lossless"
            );
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            if expect_limit {
                assert!(
                    kinds.contains(&DiagnosticKind::JInternalLimit),
                    "{label}: expected JInternalLimit, got {kinds:?}"
                );
                assert!(
                    has_intact_decl_named(
                        &root,
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::NAME,
                        "after"
                    ),
                    "{label}: recovery must preserve following `void after() {{}}`"
                );
            } else {
                assert!(kinds.is_empty(), "{label}: unexpected errors {kinds:?}");
            }
        }
    });
}

#[test]
fn java_orphaned_switch_groups_wrap_all_groups_in_one_error() {
    let source = "class C { void f() { case 1: int a = 1; case 2: int b = 2; default: break; } void after() {} }";
    let parse = parse_java(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    assert_eq!(root.text().to_string(), source);

    let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        vec![DiagnosticKind::JOrphanedCaseOrDefault],
        "multiple orphaned switch groups in one block report JOrphanedCaseOrDefault once"
    );

    // Find f()'s BLOCK and verify all orphaned groups live inside one ERROR child.
    let mut f_block = None;
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if node.kind() == SyntaxKind::METHOD_DECL
            && node
                .children()
                .any(|c| c.kind() == SyntaxKind::NAME && c.text().to_string().trim() == "f")
        {
            f_block = node.children().find(|c| c.kind() == SyntaxKind::BLOCK);
            break;
        }
        stack.extend(node.children());
    }
    let f_block = f_block.expect("method f block");
    let block_children: Vec<_> = f_block.children().map(|c| c.kind()).collect();
    assert_eq!(
        block_children,
        vec![SyntaxKind::ERROR],
        "all orphaned switch groups until `}}` must be wrapped in one ERROR node"
    );
    assert!(
        has_intact_decl_named(&root, SyntaxKind::METHOD_DECL, SyntaxKind::NAME, "after"),
        "following method `after` must remain intact"
    );
}
