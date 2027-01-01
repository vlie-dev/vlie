// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated-input properties of the budgets that bound parser recovery
//! (`SPC-0440`), including error caps, bounded skips, speculation, and
//! losslessness under exhausted fuel and recursion guards.

use vlie_lexing::lexer::{Lexed, java, kotlin};
use vlie_parse_queries::{
    AstNode, DiagnosticKind, ParseMode, SyntaxNode, parse_java, parse_java_module, parse_kotlin,
    parse_kotlin_script,
};
use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::token_source::TokenSource;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn unclosed_group_skip_retains_full_meaningful_length() {
    let source = "head ( a /* gap */ b";
    for (language, lexed) in [
        ("Java", Lexed::from(java::token_stream(source))),
        ("Kotlin", Lexed::from(kotlin::token_stream(source))),
    ] {
        for (construction, tokens) in [
            ("raw", TokenSource::new(&lexed.tokens, source)),
            ("lexed", TokenSource::from_lexed(&lexed, source)),
        ] {
            let mut parser = Parser::new(tokens, ParseMode::Full);
            let case = format!("{language}, {construction}");
            assert_eq!(parser.tokens_left(), 4, "{case}");
            parser.bump();
            let limit = parser.enter_token_limit(2, None);
            assert_eq!(parser.tokens_left(), 1, "{case}");
            assert_eq!(parser.nth(1), SyntaxKind::EOF, "{case}");
            // Lookahead for a group without a closer falls back to the
            // end of the full meaningful stream, even during recovery.
            assert_eq!(parser.skip_group(0), 3, "{case}");
            parser.leave_token_limit(&limit);
            assert_eq!(parser.tokens_left(), 3, "{case}");
            assert_eq!(parser.skip_group(0), 3, "{case}");
        }
    }
}

#[test]
fn java_error_cap_keeps_the_tree_lossless() {
    let source = format!("class A {{ {} }}", "int x = ) ; ".repeat(200));
    let parse = parse_java(&source, ParseMode::Full);
    assert_eq!(parse.errors().len(), 100);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_error_cap_keeps_the_tree_lossless() {
    let source = "val x = )\n".repeat(200);
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert_eq!(parse.errors().len(), 100);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_fuel_exhaustion_keeps_every_byte_in_the_tree() {
    // A run of `+` in lambda parameters stalls the parser until fuel runs out;
    // the tokens after that point must still land in the tree.
    let source = format!("val f = {{ a, {}-> 1 }}\n", "+ ".repeat(200));
    let parse = parse_kotlin(&source, ParseMode::Full);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_script_error_cap_and_fuel_keep_the_tree_lossless() {
    for source in [
        "val x = )\n".repeat(200),
        format!("val f = {{ a, {}-> 1 }}\n", "+ ".repeat(200)),
        "} ".repeat(300),
    ] {
        let parse = parse_kotlin_script(&source, ParseMode::Full);
        assert!(parse.errors().len() <= 100, "`{source}`");
        assert_eq!(parse.tree().syntax().text().to_string(), source);
    }
}

/// Reading a run of modifiers again from each of its tokens takes time in the
/// square of its length. One read gives one fault and skips nothing twice.
#[test]
fn kotlin_modifier_run_without_a_declaration_is_read_once() {
    let run = "public @A private ".repeat(2_000);
    for (before, after) in [("", "5\nval x = 1\n"), ("class C { ", "5\nval x = 1 }\n")] {
        let source = format!("{before}{run}{after}");
        let parse = parse_kotlin(&source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        assert_eq!(root.text().to_string(), source);
        assert_eq!(
            root.descendants()
                .filter(|n| n.kind() == SyntaxKind::KT_MODIFIER_LIST)
                .count(),
            1,
            "{before}"
        );
        assert_eq!(
            root.descendants()
                .filter(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
                .count(),
            1,
            "{before}"
        );
        assert_eq!(parse.errors().len(), 1, "{before}: {:?}", parse.errors());
    }
}

#[test]
fn java_long_valid_lists_and_chains_use_up_no_budget() {
    let n = 1000;
    let body = |statement: String| format!("class A {{ void f() {{ {statement} }} }}");
    for source in [
        format!("package a{};", ".a".repeat(n)),
        format!("import a{};", ".a".repeat(n)),
        format!("{} class A {{ }}", "@B".repeat(n)),
        format!("@B({{ 1{} }}) class A {{ }}", ", 1".repeat(n)),
        format!("@B(a = 1{}) class A {{ }}", ", a = 1".repeat(n)),
        format!("class A implements B{} {{ }}", ", B".repeat(n)),
        format!("class A<B{}> {{ }}", ", B".repeat(n)),
        format!("class A<B extends C{}> {{ }}", " & C".repeat(n)),
        format!("record A(int a{}) {{ }}", ", int a".repeat(n)),
        format!("enum A {{ B{} }}", ", B".repeat(n)),
        format!("class A {{ int a{}; }}", ", a".repeat(n)),
        format!("class A {{ int{} a; }}", "[]".repeat(n)),
        format!("class A {{ void f(int a{}) {{ }} }}", ", int a".repeat(n)),
        format!("class A {{ void f() throws B{} {{ }} }}", ", B".repeat(n)),
        format!("class A {{ B<C{}> b; }}", ", C".repeat(n)),
        body(format!("f(a{});", ", a".repeat(n))),
        body(format!("f(a < b{});", ", a < b".repeat(n))),
        body(format!("f((a){});", ", (a)".repeat(n))),
        body(format!("a{}();", ".a".repeat(n))),
        body(format!("a{};", ".a()".repeat(n))),
        body(format!("a = a{};", " + a".repeat(n))),
        body(format!("a = a{};", "[0]".repeat(n))),
        body(format!("a = new int{};", "[1]".repeat(n))),
        body(format!("a = (a{}) -> a;", ", a".repeat(n))),
        body(format!("a = (int a{}) -> a;", ", int a".repeat(n))),
        body(format!("a = (A{}) a;", " & A".repeat(n))),
        body(format!("for (a = 1{}; ; ) {{ }}", ", a = 1".repeat(n))),
        body(format!("try (A a = b{}) {{ }}", "; A a = b".repeat(n))),
        body(format!("try {{ }} catch (A{} a) {{ }}", " | A".repeat(n))),
        body(format!("try {{ }} {}", "catch (A a) { } ".repeat(n))),
        body(format!("switch (a) {{ case 1{}: }}", ", 1".repeat(n))),
        body(format!("switch (a) {{ {} }}", "case 1: ".repeat(n))),
        body(format!("switch (a) {{ {} }}", "case 1 -> f(); ".repeat(n))),
        body("int a; ".repeat(n)),
        "class A { } ".repeat(n),
        format!("class A {{ {} }}", ";".repeat(n)),
    ] {
        let parse = parse_java(&source, ParseMode::Full);
        let start: String = source.chars().take(60).collect();
        assert!(parse.errors().is_empty(), "`{start}`: {:?}", parse.errors());
        assert_eq!(parse.tree().syntax().text().to_string(), source);
    }
}

/// The most non-trivia tokens any one `ERROR` node of `root` holds directly or
/// below it.
fn largest_error(root: &SyntaxNode) -> usize {
    root.descendants()
        .filter(|n| n.kind() == SyntaxKind::ERROR)
        .map(|n| {
            n.descendants_with_tokens()
                .filter(|e| e.as_token().is_some_and(|t| !t.kind().is_trivia()))
                .count()
        })
        .max()
        .unwrap_or(0)
}

fn stray() -> String {
    "+ ".repeat(60)
}

/// Each case: a source whose fault is followed by more than 50 stray tokens.
/// One skip wraps at most 50 of them and the resumed loop reports nothing more.
#[test]
fn java_skips_stop_at_the_budget_without_a_second_report() {
    let stray = stray();
    let cases = [
        (format!("class A {{ void f(int a {stray}) {{}} }}"), 2),
        (format!("record R(int a {stray}) {{}}"), 1),
        (format!("import a.b {stray};\nclass A {{}}"), 1),
        (
            format!("class A {{ void f() {{ for (int i = 0 : {stray}) {{}} }} }}"),
            1,
        ),
        (format!("class A {{ int x = 1 2 {stray}; }}"), 1),
    ];
    for (source, errors) in cases {
        let parse = parse_java(&source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        assert_eq!(root.text().to_string(), source);
        assert!(largest_error(&root) <= 50, "`{source}`");
        assert_eq!(
            parse.errors().len(),
            errors,
            "`{source}`: {:?}",
            parse.errors()
        );
    }
}

#[test]
fn kotlin_skips_stop_at_the_budget_without_a_second_report() {
    let stray = stray();
    let sources = [
        format!("class A<T {stray}> {{}}\n"),
        format!("fun f(): List<Int {stray}> {{}}\n"),
        format!("fun f(): (Int {stray}) -> Unit {{}}\n"),
        format!("fun <T> f() where T : Any {stray} {{}}\n"),
        format!("class A {{ fun <T {stray}> f() {{}} }}\n"),
        format!("fun f() {{ a[1 {}] }}\n", "2 ".repeat(60)),
        format!("fun <T {stray}> f() {{}}\n"),
        format!("class A : B<Int {stray}> {{}}\n"),
        format!("val f: ({stray}) -> Unit = x\n"),
        format!("val x = a[{stray}]\n"),
        format!("val x = a[1 {stray}]\n"),
        format!("val x = [1 {stray}]\n"),
        format!("val x: A<B {stray}> = y\n"),
        format!("val f = {{ a, {stray}-> 1 }}\n"),
        format!("fun f() {{ val (a, {stray}) = p\n}}\n"),
        format!("fun f(a: Int, {stray}) {{}}\n"),
        format!("class A<T> where T : Any {stray} {{}}\n"),
        format!("val x = f(1 {stray})\n"),
        format!("val x: Map<Int {stray}> = y\n"),
        format!("val x: Int get() = 1\nvar y: Int set(a {stray}) {{}}\n"),
    ];
    for source in sources {
        let parse = parse_kotlin(&source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        assert_eq!(root.text().to_string(), source);
        assert!(largest_error(&root) <= 50, "`{source}`");
        assert_eq!(parse.errors().len(), 1, "`{source}`: {:?}", parse.errors());
    }
}

/// Skips over tokens that could each start an expression, in a statement, a
/// string's interpolation (nested strings included) and a `contract` clause.
#[test]
fn kotlin_statement_skips_stop_at_the_budget_without_a_second_report() {
    let numbers = "1 ".repeat(120);
    let strings = "\"s${n}\" ".repeat(30);
    let sources = [
        format!("fun f() {{ a() {numbers}\n}}\nval y = 1\n"),
        format!("val x = \"a${{n {numbers}}}b\"\nval y = 1\n"),
        format!("val x = \"a${{n {strings}}}b\"\nval y = 1\n"),
        format!("fun f() contract [a {numbers}] {{}}\nval y = 1\n"),
    ];
    for source in sources {
        for parse in [
            parse_kotlin(&source, ParseMode::Full),
            parse_kotlin_script(&source, ParseMode::Full),
        ] {
            let root = parse.tree().syntax().clone();
            assert_eq!(root.text().to_string(), source);
            assert!(largest_error(&root) <= 50, "`{source}`");
            assert_eq!(parse.errors().len(), 1, "`{source}`: {:?}", parse.errors());
            assert!(
                root.children()
                    .any(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL
                        && n.text().to_string().trim() == "val y = 1"),
                "`{source}`"
            );
        }
    }
}

#[test]
fn module_body_budget_stop_does_not_report_valid_directives() {
    let requires = "requires a.b.c;\n".repeat(20);
    let source = format!("module m {{ foo bar;\n{requires}}}\n");
    let parse = parse_java_module(&source);
    let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::JExpectedModuleDirective]);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
}

#[test]
fn kotlin_speculation_is_not_repeated_at_each_level_of_nesting() {
    // Annotation arguments hold expressions, so a speculative parse of one
    // holds more. Asked again on every re-read, 40 levels would never end.
    let nest = |open: &str, inner: &str, close: &str| {
        format!("{}{inner}{}", open.repeat(40), close.repeat(40))
    };
    let sources = [
        // An annotated expression where a statement may be a declaration.
        format!("fun f() {{\n{}\n}}\n", nest("@A({ ", "x", " }) x")),
        // The same before a class member.
        nest("class C { @A(object { ", "", " }) x }"),
        // Annotations after a property that open no accessor.
        format!(
            "fun f() {{\n{}\n}}\n",
            nest("var a = 0\n@A({ ", "x", " })\nfun g() {}\n")
        ),
        // Parentheses after a type's annotation that turn out to be the
        // parameters of a function type, under an annotated statement.
        format!(
            "fun f() {{\n{}\n}}\n",
            nest("@A({ val a: @A ({ ", "x", " }) -> Unit = b }) x\n")
        ),
    ];
    for source in sources {
        let parse = parse_kotlin(&source, ParseMode::Full);
        assert_eq!(parse.tree().syntax().text().to_string(), source);
    }
}

#[test]
fn java_speculation_is_not_repeated_at_each_level_of_nesting() {
    // An annotation after `?` is read ahead for a `::`, and its arguments
    // hold more of them.
    let source = format!(
        "class C {{ void m() {{ return {}x{}; }} }}",
        "c ? @A(".repeat(40),
        ") : y".repeat(40)
    );
    let parse = parse_java(&source, ParseMode::Full);
    assert_eq!(parse.tree().syntax().text().to_string(), source);
    assert!(!parse.errors().is_empty());
}

#[test]
fn a_used_up_depth_budget_skips_no_token_past_the_end() {
    // Recovery takes the rest of the file where the budget runs out, so the
    // statement that asked for an expression finds nothing left to skip.
    for left in 0..16 {
        let held: Vec<_> = (left..vlie_runtime::depth::MAX_DEPTH)
            .map(|_| vlie_runtime::depth::enter())
            .collect();
        for source in [
            "class C { void m() { x",
            "class C { void m() { { x + 1",
            "class C { void m() { return switch (a) { case 1: {{ x",
        ] {
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let java = parse_java(source, mode);
                assert_eq!(java.tree().syntax().text().to_string(), source);
            }
        }
        let source = "fun f() { { x + 1";
        let kotlin = parse_kotlin(source, ParseMode::Full);
        assert_eq!(kotlin.tree().syntax().text().to_string(), source);
        drop(held);
    }
}
