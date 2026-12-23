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
            ..FormatOptions::default()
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

/// Source text of every outermost `ERROR` region, trimmed of trivia. Adjacent
/// `ERROR` siblings form one region, as the formatter emits them as one span.
fn error_regions(source: &str, language: Language) -> Vec<String> {
    let root = parse_root(source, language);
    let comments = Comments::from_root(&root);
    let is_error = |node: &SyntaxNode| node.kind() == SyntaxKind::ERROR;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for node in root.descendants().filter(is_error) {
        if node.ancestors().skip(1).any(|a| is_error(&a)) {
            continue;
        }
        let Some(range) = comments.trimmed_range(&node) else {
            continue;
        };
        let end = usize::from(range.end());
        match spans.last_mut() {
            Some(last) if node.prev_sibling().is_some_and(|prev| is_error(&prev)) => last.1 = end,
            _ => spans.push((usize::from(range.start()), end)),
        }
    }
    spans
        .into_iter()
        .map(|(start, end)| source[start..end].to_owned())
        .collect()
}

/// A broken top-level declaration and the multi-token `ERROR` region it holds.
#[derive(Clone, Debug)]
struct Broken {
    source: String,
    region: String,
}

fn gap_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["  ", "   ", "     ", " \t ", "\t\t"])
}

fn java_broken_strategy() -> impl Strategy<Value = Broken> {
    (0..3u8, gap_strategy()).prop_map(|(shape, gap)| {
        let (source, region) = match shape {
            0 => (
                format!("class B extends   $  C{gap}implements D{{}}"),
                format!("C{gap}implements D"),
            ),
            1 => (
                format!("class B implements C   D{gap}E{{}}"),
                format!("D{gap}E"),
            ),
            _ => (
                format!("class B {{\n    int x = 1   2{gap}3;\n}}"),
                format!("2{gap}3;"),
            ),
        };
        Broken { source, region }
    })
}

fn kotlin_broken_strategy() -> impl Strategy<Value = Broken> {
    (0..3u8, gap_strategy()).prop_map(|(shape, gap)| {
        let (source, region) = match shape {
            0 => (format!("class B<T,  ${gap}U>"), format!("${gap}U")),
            1 => (format!("val v: List<A   ${gap}B> = x"), format!("${gap}B")),
            // Top-level recovery, one `ERROR` node per token.
            _ => (format!("val x = 1   2{gap}3"), format!("2{gap}3")),
        };
        Broken { source, region }
    })
}

/// Asserts that `src` holds exactly the expected regions and that formatting
/// reproduces each of them, in order.
fn assert_regions_preserved(
    src: &str,
    language: Language,
    broken: &[Broken],
    opts: &FormatOptions,
) -> Result<(), TestCaseError> {
    let expected: Vec<&str> = broken.iter().map(|b| b.region.as_str()).collect();
    prop_assert_eq!(
        error_regions(src, language),
        expected.clone(),
        "source:\n{}",
        src
    );
    let out = format_source(src, language, opts)
        .map_err(|error| TestCaseError::fail(error.to_string()))?
        .code;
    let mut rest = out.as_str();
    for region in expected {
        let at = rest.find(region);
        prop_assert!(
            at.is_some(),
            "ERROR {:?} altered:\n{}\n->\n{}",
            region,
            src,
            out
        );
        rest = &rest[at.unwrap_or_default() + region.len()..];
    }
    Ok(())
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
        first in java_broken_strategy(),
        second in java_broken_strategy(),
        opts in options_strategy(),
    ) {
        let src = format!(
            "{}\nclass A {{\n    void f() {{\n        {stmt}\n    }}\n}}\n{}\n",
            first.source, second.source,
        );
        assert_regions_preserved(&src, Language::Java, &[first, second], &opts)?;
    }

    /// REQ-1422: every Kotlin and Kotlin script `ERROR` region survives
    /// formatting byte-identical.
    #[test]
    fn kotlin_error_regions_are_preserved_verbatim(
        stmt in kotlin_stmt_strategy(),
        first in kotlin_broken_strategy(),
        second in kotlin_broken_strategy(),
        script in any::<bool>(),
        opts in options_strategy(),
    ) {
        let language = if script { Language::KotlinScript } else { Language::Kotlin };
        let src = format!(
            "{}\nfun f() {{\n    {stmt}\n}}\n{}\n",
            first.source, second.source,
        );
        assert_regions_preserved(&src, language, &[first, second], &opts)?;
    }
}
