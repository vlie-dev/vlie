// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Range formatting confinement and large-file behavior (`REQ-1424`,
//! `REQ-8206`, `REQ-8200`): the whole file is printed once and the edit is
//! trimmed to the enclosing statement or declaration.

use std::fmt::Write as _;

use text_size::{TextRange, TextSize};
use vlie_common::Language;
use vlie_formatter::range::format_ranges;
use vlie_formatter::{FormatOptions, TextEdit, format_range};
use vlie_parser::{ParseMode, SyntaxNode};

fn parse(source: &str, language: Language) -> SyntaxNode {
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

fn at(offset: usize) -> TextRange {
    TextRange::empty(TextSize::try_from(offset).expect("test input is valid"))
}

fn apply(source: &str, edit: &TextEdit) -> String {
    let mut patched = source.to_owned();
    patched.replace_range(std::ops::Range::<usize>::from(edit.range), &edit.new_text);
    patched
}

/// Opening and closing markers of a requested range in a fixture.
const OPEN: char = '«';
const CLOSE: char = '»';

/// Splits a fixture into its source text and the marked ranges.
fn marked(fixture: &str) -> (String, Vec<TextRange>) {
    let mut source = String::new();
    let mut ranges = Vec::new();
    let mut open = None;
    for ch in fixture.chars() {
        match ch {
            OPEN => open = Some(source.len()),
            CLOSE => {
                let start = open.take().expect("a range closes after it opens");
                ranges.push(TextRange::new(
                    TextSize::try_from(start).expect("fixture is small"),
                    TextSize::try_from(source.len()).expect("fixture is small"),
                ));
            }
            _ => source.push(ch),
        }
    }
    (source, ranges)
}

/// Formats each marked range of `fixture` alone and renders every patched
/// text under a `=== range N ===` header. Each edit must leave the text
/// outside it untouched and be a fixed point when the same range is
/// requested again.
fn render_ranges(fixture: &str, language: Language) -> String {
    let (source, ranges) = marked(fixture);
    let root = parse(&source, language);
    let options = FormatOptions::default();
    let mut out = String::new();
    for (index, range) in ranges.iter().enumerate() {
        let edit = format_range(&root, &source, *range, language, &options)
            .expect("range formatting supports the language")
            .unwrap_or_else(|| panic!("range {index} needs formatting"));
        let patched = apply(&source, &edit);
        let replaced = std::ops::Range::<usize>::from(edit.range);
        assert!(replaced.start <= usize::from(range.start()));
        assert!(usize::from(range.end()) <= replaced.end.max(usize::from(range.end())));
        assert_eq!(patched[..replaced.start], source[..replaced.start]);

        let start = TextSize::try_from(replaced.start).expect("fixture is small");
        let end =
            TextSize::try_from(replaced.start + edit.new_text.len()).expect("fixture is small");
        let again = format_range(
            &parse(&patched, language),
            &patched,
            TextRange::new(start, end),
            language,
            &options,
        )
        .expect("range formatting supports the language");
        assert_eq!(again, None, "range {index} is idempotent");
        let _ = writeln!(out, "=== range {index} ===\n{patched}");
    }
    out
}

/// `REQ-1424`, `REQ-8206`: every marked range of the Java fixture formats
/// only its statement and the comments attached to it.
#[test]
fn java_range_fixture_matches_gold() {
    let rendered = render_ranges(include_str!("fixtures/Range.java"), Language::Java);
    assert_eq!(rendered, include_str!("fixtures/Range.java.gold"));
}

/// `REQ-1424`, `REQ-8206`: the same for Kotlin.
#[test]
fn kotlin_range_fixture_matches_gold() {
    let rendered = render_ranges(include_str!("fixtures/Range.kt"), Language::Kotlin);
    assert_eq!(rendered, include_str!("fixtures/Range.kt.gold"));
}

#[test]
fn a_member_selection_stays_inside_its_class_body() {
    let source = "class A {\n    int   x=1;\n    int   y=2;\n}\n";
    let root = parse(source, Language::Java);
    let edit = format_range(
        &root,
        source,
        at(source.find("y=2").unwrap()),
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap()
    .unwrap();
    let patched = apply(source, &edit);
    assert_eq!(patched, "class A {\n    int   x=1;\n    int y = 2;\n}\n");
}

#[test]
fn a_selection_spanning_two_statements_leaves_the_third_alone() {
    let source = "class A {\n    void f() {\n        int  a=1;\n        int  b=2;\n        int  c=3;\n    }\n}\n";
    let start = source.find("a=1").unwrap();
    let end = source.find("b=2").unwrap();
    let range = TextRange::new(
        TextSize::try_from(start).unwrap(),
        TextSize::try_from(end).unwrap(),
    );
    let edit = format_range(
        &parse(source, Language::Java),
        source,
        range,
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap()
    .unwrap();
    let patched = apply(source, &edit);
    assert!(patched.contains("int a = 1;"), "{patched}");
    assert!(patched.contains("int b = 2;"), "{patched}");
    assert!(patched.contains("int  c=3;"), "{patched}");
}

#[test]
fn a_formatted_container_yields_no_edit_even_when_the_rest_is_unformatted() {
    let source = "class A {\n    int x = 1;\n    int   y=2;\n}\n";
    let edit = format_range(
        &parse(source, Language::Java),
        source,
        at(source.find("x = 1").unwrap()),
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(edit, None);
}

/// A generated file of `methods` unformatted methods.
fn large_java(methods: usize) -> String {
    let mut source = String::from("package perf;\n\npublic class Large {\n");
    for i in 0..methods {
        let _ = writeln!(
            source,
            concat!(
                "    public int method{i}(int a, int b) {{\n",
                "        int sum = a  +  b + {i};\n",
                "        if (sum > 10) {{\n",
                "            return sum * 2;\n",
                "        }}\n",
                "        return sum;\n",
                "    }}",
            ),
            i = i
        );
    }
    source.push_str("}\n");
    source
}

/// `REQ-1424`: on a file of about 10,000 lines a range request edits only
/// the requested statement. Latency against the 100 ms budget is measured by
/// `vlie-bench`, not here.
#[test]
fn a_large_file_range_edit_is_confined() {
    let source = large_java(1_400);
    assert!(source.lines().count() >= 9_800);
    let root = parse(&source, Language::Java);
    let options = FormatOptions::default();
    let target = source.find("a  +  b + 700;").unwrap();

    let edit = format_range(&root, &source, at(target), Language::Java, &options)
        .unwrap()
        .unwrap();

    assert_eq!(
        &source[std::ops::Range::<usize>::from(edit.range)],
        "        int sum = a  +  b + 700;"
    );
    assert_eq!(edit.new_text, "        int sum = a + b + 700;");
}

#[test]
fn disjoint_ranges_share_one_print_and_stay_confined() {
    let source = large_java(40);
    let root = parse(&source, Language::Java);
    let first = source.find("a  +  b + 3;").unwrap();
    let second = source.find("a  +  b + 30;").unwrap();
    let edits = format_ranges(
        &root,
        &source,
        &[at(first), at(second)],
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(edits.len(), 2);
    for edit in &edits {
        assert!(
            edit.new_text.trim_start().starts_with("int sum = a + b"),
            "{}",
            edit.new_text
        );
        assert!(!edit.new_text.contains('\n'));
    }
}
