// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Properties of whole-file formatting (`REQ-1420`, `REQ-1421`, `REQ-1422`,
//! `REQ-8203`): the code and comments stay, and formatting is idempotent, for
//! generated programs and for every fixture with a comment, other whitespace
//! or a cut at each of its token boundaries.

use crate::support::{fixtures, format_lossless, language, parse};
use proptest::prelude::*;
use vlie_core::Language;
use vlie_formatter::{FormatOptions, IndentStyle, format_source};
use vlie_syntax::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

/// The tokens of `source` that code can be inserted before: all but trivia and
/// the parts of Kotlin strings.
fn code_tokens(name: &str, source: &str) -> Vec<SyntaxToken> {
    parse(name, source)
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia() && token.kind() != SyntaxKind::EOF)
        .filter(|token| {
            !token
                .parent_ancestors()
                .any(|node| node.kind() == SyntaxKind::KT_STRING_TEMPLATE_EXPR)
        })
        .collect()
}

fn is_valid(name: &str, source: &str) -> bool {
    !parse(name, source)
        .descendants()
        .any(|node| node.kind() == SyntaxKind::ERROR)
}

fn narrow() -> FormatOptions {
    FormatOptions {
        line_width: 40,
        ..FormatOptions::default()
    }
}

/// Puts a comment at every other token boundary of the valid fixtures that
/// `selected` accepts. The forms take turns, so nearby boundaries cover all.
fn assert_comments_survive(selected: fn(Language) -> bool) {
    const FORMS: [&str; 7] = [
        "/* c */",
        " // c\n",
        " /* c */\n",
        "\n/* c */\n",
        "\n\n// c\n\n",
        " /* c */ // d\n",
        "\n// c\n/* d */ ",
    ];
    let mut forms = FORMS.iter().cycle();
    for fixture in fixtures() {
        let name = fixture.name.as_str();
        if !selected(language(name)) || !is_valid(name, &fixture.source) {
            continue;
        }
        for token in code_tokens(name, &fixture.source).iter().step_by(2) {
            let at = usize::from(token.text_range().start());
            let (before, after) = fixture.source.split_at(at);
            let form = forms.next().expect("the forms repeat");
            format_lossless(name, &format!("{before}{form}{after}"), &narrow());
        }
    }
}

/// `REQ-1421`, `REQ-8203`: a comment at any token boundary stays, in order,
/// and doesn't change the code around it.
#[test]
fn a_comment_at_any_java_token_boundary_survives() {
    assert_comments_survive(|language| language == Language::Java);
}

/// `REQ-1421`, `REQ-8203`: the same for Kotlin.
#[test]
fn a_comment_at_any_kotlin_token_boundary_survives() {
    assert_comments_survive(|language| language.is_kotlin());
}

/// `REQ-1420`: the whitespace between the tokens of a valid fixture never
/// decides what the code says.
#[test]
fn other_whitespace_between_tokens_keeps_the_code() {
    for fixture in fixtures() {
        let name = fixture.name.as_str();
        if !is_valid(name, &fixture.source) {
            continue;
        }
        for (blank, line) in [("\t \t", "\n"), (" ", "\r\n"), ("   ", "\n\n\n")] {
            let mut source = String::new();
            for token in parse(name, &fixture.source)
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
            {
                source.push_str(match token.kind() {
                    SyntaxKind::WHITESPACE => blank,
                    SyntaxKind::NEWLINE => line,
                    _ => token.text(),
                });
            }
            format_lossless(name, &source, &narrow());
        }
    }
}

/// Ends each fixture that `selected` accepts at every other token, as a file
/// does while its author types.
fn assert_cut_files_keep_their_code(selected: fn(Language) -> bool) {
    for fixture in fixtures() {
        let name = fixture.name.as_str();
        if !selected(language(name)) {
            continue;
        }
        for token in code_tokens(name, &fixture.source).iter().step_by(2) {
            let end = usize::from(token.text_range().end());
            format_lossless(name, &fixture.source[..end], &narrow());
        }
    }
}

/// `REQ-1420`, `REQ-1421`, `REQ-1422`: an unfinished file loses nothing.
#[test]
fn an_unfinished_java_file_keeps_its_code() {
    assert_cut_files_keep_their_code(|language| language == Language::Java);
}

/// `REQ-1420`, `REQ-1421`, `REQ-1422`: the same for Kotlin.
#[test]
fn an_unfinished_kotlin_file_keeps_its_code() {
    assert_cut_files_keep_their_code(|language| language.is_kotlin());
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
        format_lossless("Gen.java", &src, &opts);
    }

    /// REQ-1420, REQ-1421: Kotlin formatting is idempotent and lossless on
    /// comments across varying line widths and indent styles.
    #[test]
    fn kotlin_formatting_is_idempotent_and_preserves_comments(
        src in kotlin_program_strategy(),
        opts in options_strategy(),
    ) {
        format_lossless("Gen.kt", &src, &opts);
    }
}

fn file_name(language: Language) -> &'static str {
    match language {
        Language::Java => "Gen.java",
        Language::KotlinScript => "Gen.kts",
        _ => "Gen.kt",
    }
}

/// Source text of every outermost `ERROR` region, trimmed of trivia. Adjacent
/// `ERROR` siblings form one region, as the formatter emits them as one span.
fn error_regions(source: &str, language: Language) -> Vec<String> {
    let root = parse(file_name(language), source);
    let is_error = |node: &SyntaxNode| node.kind() == SyntaxKind::ERROR;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for node in root.descendants().filter(is_error) {
        if node.ancestors().skip(1).any(|a| is_error(&a)) {
            continue;
        }
        let mut tokens = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia() && token.kind() != SyntaxKind::EOF);
        let Some(first) = tokens.next() else { continue };
        let last = tokens.last().unwrap_or_else(|| first.clone());
        let range = first.text_range().cover(last.text_range());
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
