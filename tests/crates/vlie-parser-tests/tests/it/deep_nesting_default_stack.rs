// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Default-stack (2 MiB) deep-nesting regressions for the Java and Kotlin
//! parsers (`REQ-9889`).

use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_java, parse_kotlin};
use vlie_runtime::depth;
use vlie_syntax_kind::SyntaxKind;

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
            "bodies_without_braces_within",
            format!(
                "fun f(c: Boolean) {{\n{}g()\n}}\n",
                "for (i in x) ".repeat(n - 1)
            ),
            false,
        ),
        (
            "do_loops_within",
            format!(
                "fun f(c: Boolean) {{\n{}g(){}\n}}\n",
                "do ".repeat(n - 1),
                " while (c)".repeat(n - 1)
            ),
            false,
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
    // The body of the class around each case takes one level.
    let n = depth::MAX_DEPTH as usize - 1;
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
            "casts_within",
            format!("class C {{ int x = {}1; }}", "(int) ".repeat(n - 1)),
            false,
        ),
        (
            "lambdas_within",
            format!("class C {{ R r = {}1; }}", "(x) -> ".repeat(n - 1)),
            false,
        ),
        (
            "array_initializers_past_limit",
            format!(
                "class C {{ Object x = {}1{}; int after = 1; }}",
                "{ ".repeat(n + 100),
                " }".repeat(n + 100)
            ),
            true,
        ),
        (
            "switch_expressions_past_limit",
            format!(
                "class C {{ int x = {}1{}; int after = 1; }}",
                "switch (0) { default -> ".repeat(n + 100),
                "; }".repeat(n + 100)
            ),
            true,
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
        (
            "ifs_within",
            format!(
                "class C {{ void f(boolean c) {{ {}; }} }}",
                "if (c) ".repeat(n - 2)
            ),
            false,
        ),
        (
            "labels_within",
            format!("class C {{ void f() {{ {}; }} }}", "a: ".repeat(n - 2)),
            false,
        ),
        (
            "switches_past_limit",
            format!(
                "class C {{ void f(int x) {{ {};{} }} void after() {{}} }}",
                "switch (x) { default: ".repeat(n + 100),
                " }".repeat(n + 100)
            ),
            true,
        ),
        (
            "tries_past_limit",
            format!(
                "class C {{ void f() {{ {};{} }} void after() {{}} }}",
                "try { ".repeat(n + 100),
                " } finally { }".repeat(n + 100)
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

/// Class bodies and annotations must also report the nesting limit.
#[test]
fn java_bodies_and_annotations_nested_past_the_limit_report_it() {
    let n = depth::MAX_DEPTH as usize;
    let nest = |open: &str, middle: &str, close: &str| {
        format!("{}{middle}{}", open.repeat(n + 100), close.repeat(n + 100))
    };
    let sources = [
        nest("class C { ", "", "}"),
        nest("interface C { ", "", "}"),
        nest("record C() { ", "", "}"),
        nest("enum C { ; ", "", "}"),
        nest("enum C { A { ", "", "} }"),
        nest("class C { void f() { ", "", "} }"),
        nest("class C { Object x = new C() { ", "", "}; }"),
        format!("{} class C {{ }}", nest("@A(", "1", ")")),
        format!("@A({}) class C {{ }}", nest("{ ", "1", " }")),
        format!("@A({}) class C {{ }}", nest("(@A(", "1", ") int) ")),
    ];
    on_default_stack(move || {
        for source in sources {
            let parse = parse_java(&source, ParseMode::Full);
            let start = &source[..20];
            assert_eq!(parse.tree().syntax().text().to_string(), source, "{start}");
            assert!(
                parse
                    .errors()
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::JInternalLimit),
                "{start}: {:?}",
                parse.errors()
            );
        }
    });
}
