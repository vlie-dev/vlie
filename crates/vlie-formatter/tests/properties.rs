// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests proving formatter idempotency (`REQ-1420`) and lossless
//! comment preservation (`REQ-1421`, `REQ-8203`) across generated Java and
//! Kotlin programs, and byte-identical `ERROR` region preservation on broken
//! sources (`REQ-1422`).

use proptest::prelude::*;
use vlie_common::{Language, SyntaxKind};
use vlie_formatter::comments::Comments;
use vlie_formatter::{FormatOptions, IndentStyle, format_source};
use vlie_parser::{ParseMode, SyntaxNode};

fn comment_texts(source: &str, language: Language) -> Vec<String> {
    let green = match language {
        Language::Java => vlie_parser::parse_java(source, ParseMode::Full)
            .green()
            .clone(),
        _ => vlie_parser::parse_kotlin(source, ParseMode::Full)
            .green()
            .clone(),
    };
    let root = SyntaxNode::new_root(green);
    root.descendants_with_tokens()
        .filter_map(|el| el.into_token())
        .filter(|tok| {
            matches!(
                tok.kind(),
                SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
            )
        })
        .map(|tok| tok.text().replace("\r\n", "\n"))
        .collect()
}

fn java_stmt_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("int x=1+2*3;".to_owned()),
        Just("int y = a + b + c + d; // trailing".to_owned()),
        Just("/* lead */ x = (a > 0) ? 1 : 2;".to_owned()),
        Just("if(x>0){foo(1,2,3);}else{bar();}".to_owned()),
        Just("for(int i=0;i<10;i++){sum+=i;}".to_owned()),
        Just("while(ok){/* inner */}".to_owned()),
        Just("return a.b().c().d();".to_owned()),
        Just("// standalone comment\nint z = 0;".to_owned()),
        Just("try { work(); } catch (Exception e) { /* ignore */ }".to_owned()),
        Just("switch(x){case 1->a();default->b();}".to_owned()),
    ]
}

fn java_program_strategy() -> impl Strategy<Value = String> {
    (
        prop::bool::ANY,
        prop::collection::vec(java_stmt_strategy(), 0..6),
        prop::bool::ANY,
    )
        .prop_map(|(has_pkg, stmts, trailing_comment)| {
            let mut out = String::new();
            if has_pkg {
                out.push_str("package p.q;\nimport java.util.List;\n");
            }
            out.push_str("public class Gen {\n    void run(int a, int b, int c, int d) {\n");
            for stmt in stmts {
                out.push_str("        ");
                out.push_str(&stmt);
                out.push('\n');
            }
            out.push_str("    }\n}");
            if trailing_comment {
                out.push_str("\n// eof\n");
            }
            out
        })
}

fn kotlin_stmt_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("val x=1+2*3".to_owned()),
        Just("val y = a + b + c // trailing".to_owned()),
        Just("/* lead */ val z = if (a > 0) 1 else 2".to_owned()),
        Just("for (i in 0..10) { sum += i }".to_owned()),
        Just("while (ok) { /* inner */ }".to_owned()),
        Just("val r = xs.filter { it > 0 }.map { it * 2 }".to_owned()),
        Just("// standalone comment\nval k = \"hello $a\"".to_owned()),
        Just("when (a) { 1 -> foo(); else -> bar() }".to_owned()),
    ]
}

fn kotlin_program_strategy() -> impl Strategy<Value = String> {
    (
        prop::bool::ANY,
        prop::collection::vec(kotlin_stmt_strategy(), 0..6),
        prop::bool::ANY,
    )
        .prop_map(|(has_pkg, stmts, trailing_comment)| {
            let mut out = String::new();
            if has_pkg {
                out.push_str("package p.q\nimport a.B\n");
            }
            out.push_str("class Gen(val a: Int, val b: Int) {\n    fun run(c: Int) {\n");
            for stmt in stmts {
                out.push_str("        ");
                out.push_str(&stmt);
                out.push('\n');
            }
            out.push_str("    }\n}");
            if trailing_comment {
                out.push_str("\n// eof\n");
            }
            out
        })
}

fn options_strategy() -> impl Strategy<Value = FormatOptions> {
    (
        prop_oneof![Just(IndentStyle::Spaces), Just(IndentStyle::Tabs)],
        prop_oneof![Just(2u8), Just(4u8)],
        prop_oneof![Just(30u16), Just(60u16), Just(120u16)],
    )
        .prop_map(|(indent_style, indent_width, line_width)| FormatOptions {
            indent_style,
            indent_width,
            line_width,
        })
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(597),
        ..ProptestConfig::with_cases(64)
    })]

    /// REQ-1420, REQ-1421: Java formatting is idempotent and lossless on
    /// comments across varying line widths and indent styles.
    #[test]
    fn java_formatting_is_idempotent_and_preserves_comments(
        src in java_program_strategy(),
        opts in options_strategy(),
    ) {
        let first = format_source(&src, Language::Java, &opts).unwrap().code;
        let second = format_source(&first, Language::Java, &opts).unwrap().code;
        prop_assert_eq!(&first, &second, "non-idempotent Java formatting for:\n{}", src);
        prop_assert_eq!(
            comment_texts(&src, Language::Java),
            comment_texts(&first, Language::Java),
            "comment loss/reorder for:\n{}",
            src
        );
    }

    /// REQ-1420, REQ-1421: Kotlin formatting is idempotent and lossless on
    /// comments across varying line widths and indent styles.
    #[test]
    fn kotlin_formatting_is_idempotent_and_preserves_comments(
        src in kotlin_program_strategy(),
        opts in options_strategy(),
    ) {
        let first = format_source(&src, Language::Kotlin, &opts).unwrap().code;
        let second = format_source(&first, Language::Kotlin, &opts).unwrap().code;
        prop_assert_eq!(&first, &second, "non-idempotent Kotlin formatting for:\n{}", src);
        prop_assert_eq!(
            comment_texts(&src, Language::Kotlin),
            comment_texts(&first, Language::Kotlin),
            "comment loss/reorder for:\n{}",
            src
        );
    }
}

fn parse_root(source: &str, language: Language) -> SyntaxNode {
    let green = match language {
        Language::Java => vlie_parser::parse_java(source, ParseMode::Full)
            .green()
            .clone(),
        _ => vlie_parser::parse_kotlin(source, ParseMode::Full)
            .green()
            .clone(),
    };
    SyntaxNode::new_root(green)
}

/// Source text of every outermost `ERROR` node, trimmed of trivia.
fn error_regions(source: &str, language: Language) -> Vec<String> {
    let root = parse_root(source, language);
    let comments = Comments::from_root(&root);
    root.descendants()
        .filter(|node| node.kind() == SyntaxKind::ERROR)
        .filter(|node| {
            !node
                .ancestors()
                .skip(1)
                .any(|a| a.kind() == SyntaxKind::ERROR)
        })
        .filter_map(|node| {
            let range = comments.trimmed_range(&node)?;
            Some(source[usize::from(range.start())..usize::from(range.end())].to_owned())
        })
        .collect()
}

fn junk_strategy() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "$",
        "???",
        "@@",
        "int = ;",
        "1 +   +   2",
        "}  }",
        "bad   tokens",
        "# #",
        "val = =",
    ])
    .prop_map(str::to_owned)
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(598),
        ..ProptestConfig::with_cases(64)
    })]

    /// REQ-1422: every Java `ERROR` region survives formatting byte-identical.
    #[test]
    fn java_error_regions_are_preserved_verbatim(
        stmt in java_stmt_strategy(),
        junk in junk_strategy(),
        opts in options_strategy(),
    ) {
        let src = format!("class A {{\n    void f() {{\n        {stmt}\n        {junk}\n        {stmt}\n    }}\n}}\n");
        let regions = error_regions(&src, Language::Java);
        prop_assume!(!regions.is_empty());
        let out = format_source(&src, Language::Java, &opts).unwrap().code;
        for region in &regions {
            prop_assert!(out.contains(region.as_str()), "ERROR {:?} altered:\n{}\n->\n{}", region, src, out);
        }
    }

    /// REQ-1422: every Kotlin and Kotlin script `ERROR` region survives
    /// formatting byte-identical.
    #[test]
    fn kotlin_error_regions_are_preserved_verbatim(
        stmt in kotlin_stmt_strategy(),
        junk in junk_strategy(),
        script in any::<bool>(),
        opts in options_strategy(),
    ) {
        let language = if script { Language::KotlinScript } else { Language::Kotlin };
        let src = format!("fun f() {{\n    {stmt}\n    {junk}\n    {stmt}\n}}\n");
        let regions = error_regions(&src, language);
        prop_assume!(!regions.is_empty());
        let out = format_source(&src, language, &opts).unwrap().code;
        for region in &regions {
            prop_assert!(out.contains(region.as_str()), "ERROR {:?} altered:\n{}\n->\n{}", region, src, out);
        }
    }
}
