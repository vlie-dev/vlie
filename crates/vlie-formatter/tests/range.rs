// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Range formatting confinement and large-file behavior (`REQ-1424`,
//! `REQ-8206`, `REQ-8200`): the whole file is printed once and the edit is
//! trimmed to the enclosing statement or declaration.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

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

/// Requests a range inside every marked statement of `source` in turn and
/// checks that each edit stays between the neighboring statements, leaves
/// every other line byte-identical and is a fixed point once applied.
fn assert_confined(source: &str, language: Language, statements: &[&str]) {
    let root = parse(source, language);
    let options = FormatOptions::default();
    for (index, statement) in statements.iter().enumerate() {
        let start = source.find(statement).expect("test input is valid");
        let end = start + statement.len();
        let lower = index.checked_sub(1).map_or(0, |i| {
            source.find(statements[i]).expect("test input is valid") + statements[i].len()
        });
        let upper = statements.get(index + 1).map_or(source.len(), |next| {
            source.find(next).expect("test input is valid")
        });
        let edit = format_range(
            &root,
            source,
            at(start + statement.len() / 2),
            language,
            &options,
        )
        .expect("test input is valid")
        .unwrap_or_else(|| panic!("`{statement}` needs formatting"));
        let range = std::ops::Range::<usize>::from(edit.range);
        assert!(
            lower <= range.start && range.end <= upper,
            "edit {range:?} for `{statement}` escapes ({lower}..{upper})"
        );
        assert!(range.start <= start && end <= range.end, "{statement}");

        let patched = apply(source, &edit);
        assert_eq!(&patched[..range.start], &source[..range.start]);
        assert_eq!(
            &patched[patched.len() - (source.len() - range.end)..],
            &source[range.end..]
        );
        for other in statements.iter().filter(|other| *other != statement) {
            assert!(patched.contains(other), "`{other}` changed:\n{patched}");
        }
        let again = parse(&patched, language);
        let target = at(range.start + edit.new_text.trim_end().len().saturating_sub(2));
        assert_eq!(
            format_range(&again, &patched, target, language, &options)
                .expect("test input is valid"),
            None,
            "range formatting is idempotent"
        );
    }
}

#[test]
fn java_statements_are_formatted_one_at_a_time() {
    let source = concat!(
        "class A {\n",
        "    void f() {\n",
        "        int   a=1;\n",
        "        int   b=2+3;\n",
        "        foo( a,b );\n",
        "    }\n",
        "}\n",
    );
    assert_confined(
        source,
        Language::Java,
        &["int   a=1;", "int   b=2+3;", "foo( a,b );"],
    );
}

#[test]
fn kotlin_statements_are_formatted_one_at_a_time() {
    let source = concat!(
        "fun f() {\n",
        "    val   a=1\n",
        "    val   b=2+3\n",
        "    println( a,b )\n",
        "}\n",
    );
    assert_confined(
        source,
        Language::Kotlin,
        &["val   a=1", "val   b=2+3", "println( a,b )"],
    );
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

/// `REQ-1424`, `REQ-8200`: on a file of about 10,000 lines a range request
/// edits only the requested statement, and the whole-file pass behind it
/// stays far inside a generous wall-clock bound. The 100 ms figure for 1,000
/// lines is reported by `vlie-bench`; this bound only catches a pass that
/// stops being linear.
#[test]
fn a_large_file_range_edit_is_confined_and_fast() {
    let source = large_java(1_400);
    assert!(source.lines().count() >= 9_800);
    let root = parse(&source, Language::Java);
    let options = FormatOptions::default();
    let target = source.find("a  +  b + 700;").unwrap();

    let started = Instant::now();
    let edit = format_range(&root, &source, at(target), Language::Java, &options)
        .unwrap()
        .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(
        &source[std::ops::Range::<usize>::from(edit.range)],
        "        int sum = a  +  b + 700;"
    );
    assert_eq!(edit.new_text, "        int sum = a + b + 700;");
    assert!(
        elapsed < Duration::from_secs(30),
        "range formatting took {elapsed:?}"
    );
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
