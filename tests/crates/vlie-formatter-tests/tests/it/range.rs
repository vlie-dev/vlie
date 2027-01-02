// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Range formatting (`REQ-1424`, `REQ-8206`, `REQ-8200`) and line indentation
//! (`REQ-9860`): the whole file is printed once and the edit is trimmed to the
//! enclosing statement or declaration.

use std::fmt::Write as _;

use crate::support::{Code, fixture_dir, fixtures, format_lossless, language, parse};
use text_size::{TextRange, TextSize};
use vlie_core::Language;
use vlie_formatter::range::format_ranges;
use vlie_formatter::{FormatOptions, IndentStyle, TextEdit, format_range, line_indentation};
use vlie_syntax_kind::SyntaxKind;

fn size(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("test input is small")
}

/// The empty range at the first `needle` in `source`.
fn at(source: &str, needle: &str) -> TextRange {
    TextRange::empty(size(source.find(needle).expect("the needle is there")))
}

/// Formats `range` of `source`, the text of the file `name`.
fn format(name: &str, source: &str, range: TextRange) -> Option<TextEdit> {
    let root = parse(name, source);
    format_range(
        &root,
        source,
        range,
        language(name),
        &FormatOptions::default(),
    )
    .expect("range formatting supports the language")
}

fn replaced<'a>(source: &'a str, edit: &TextEdit) -> &'a str {
    &source[std::ops::Range::<usize>::from(edit.range)]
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
                ranges.push(TextRange::new(size(start), size(source.len())));
            }
            _ => source.push(ch),
        }
    }
    (source, ranges)
}

/// Formats each marked range of `fixture` alone and renders every patched
/// text under a `=== range N ===` header. Each edit must leave the text
/// outside it untouched, keep the code, and be a fixed point when the same
/// range is requested again.
fn render_ranges(name: &str, fixture: &str) -> String {
    let (source, ranges) = marked(fixture);
    let mut out = String::new();
    for (index, range) in ranges.iter().enumerate() {
        let edit = format(name, &source, *range)
            .unwrap_or_else(|| panic!("range {index} needs formatting"));
        assert!(edit.range.contains_range(*range), "range {index}");
        let patched = apply(&source, &edit);
        assert_eq!(Code::of(name, &source), Code::of(name, &patched));

        let again = TextRange::at(edit.range.start(), TextSize::of(edit.new_text.as_str()));
        assert_eq!(
            format(name, &patched, again),
            None,
            "range {index} is idempotent"
        );
        let _ = writeln!(out, "=== range {index} ===\n{patched}");
    }
    out
}

fn assert_ranges_match_gold(name: &str) {
    let path = fixture_dir().join("range").join(name);
    let gold = path.with_file_name(format!("{name}.gold"));
    let source = std::fs::read_to_string(&path).expect("the fixture is readable");
    let rendered = render_ranges(name, &source);
    if std::env::var_os("UPDATE_EXPECT").is_some() {
        std::fs::write(&gold, rendered).expect("the gold is writable");
        return;
    }
    let expected = std::fs::read_to_string(&gold).expect("the gold is readable");
    assert_eq!(rendered, expected);
}

/// `REQ-1424`, `REQ-8206`: every marked range of the Java fixture formats
/// only its statement and the comments attached to it, also when a boundary
/// lies inside a comment.
#[test]
fn java_range_fixture_matches_gold() {
    assert_ranges_match_gold("Range.java");
}

/// `REQ-1424`, `REQ-8206`: the same for Kotlin.
#[test]
fn kotlin_range_fixture_matches_gold() {
    assert_ranges_match_gold("Range.kt");
}

/// `REQ-1421`, `REQ-1424`: a request at any token of any fixture, also inside
/// broken code, keeps every token and comment of the file.
#[test]
fn a_request_at_any_token_keeps_the_code() {
    for fixture in fixtures() {
        let name = fixture.name.as_str();
        let root = parse(name, &fixture.source);
        let code = Code::of(name, &fixture.source);
        let mut edits = Vec::new();
        for token in root
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
        {
            // Whitespace selects what the token after it selects.
            if token.kind().is_trivia() && !token.text().starts_with('/') {
                continue;
            }
            let edit = format(name, &fixture.source, token.text_range());
            edits.extend(edit.filter(|edit| !edits.contains(edit)));
        }
        for edit in edits {
            let patched = apply(&fixture.source, &edit);
            let mut after = Code::of(name, &patched);
            if code.shape.is_empty() {
                after.shape.clear();
            }
            assert_eq!(code, after, "{name}: {edit:?}");
        }
    }
}

/// `REQ-1422`, `REQ-1424`: recovery splits a broken region into one node per
/// token. A request at one of them selects the region, which keeps its text,
/// and leaves the declarations around it alone.
#[test]
fn a_request_in_a_broken_region_stays_in_the_region() {
    for (name, source, expected) in [
        (
            "A.java",
            "class  A{}\n// why\n  pkgb  x.y  ;\nclass  B{}\n",
            "class  A{}\n// why\npkgb  x.y  ;\nclass  B{}\n",
        ),
        (
            "A.kts",
            "val  a=1\n// why\n  ) x  y )\nval  b=2\n",
            "val  a=1\n// why\n) x  y )\nval  b=2\n",
        ),
    ] {
        for needle in ["// why", "x", "y"] {
            let edit = format(name, source, at(source, needle)).expect("the region is indented");
            assert_eq!(apply(source, &edit), expected, "{name} at {needle}");
        }
    }
}

/// `REQ-1421`, `REQ-1424`: broken enum entries print as one text. A request
/// that covers one of them and a member can't take its part of that text, so
/// it changes nothing instead of dropping the entry.
#[test]
fn a_request_across_the_edge_of_a_broken_region_drops_nothing() {
    for (name, source, first, last) in [
        ("A.java", "enum E { A, $ B; int  x; }", "B;", "x;"),
        ("A.kt", "enum class E { A, $ B; val  x=1 }", "B;", "x="),
    ] {
        let range = at(source, first).cover(at(source, last));
        assert_eq!(format(name, source, range), None, "{name}");
    }
}

/// `REQ-8206`: blank space belongs to the declaration after it. After the last
/// one it belongs to nothing, so a request there changes nothing.
#[test]
fn a_request_in_blank_space_formats_at_most_the_next_declaration() {
    for name in ["A.java", "A.kt"] {
        let source = "class  A{}\n\n\n\nclass  B{}\n\n\n";
        let between = TextRange::empty(size(source.find("\n\n\n").unwrap() + 2));
        let edit = format(name, source, between).expect("the next declaration needs formatting");
        assert_eq!(
            apply(source, &edit),
            "class  A{}\n\n\n\nclass B {}\n\n\n",
            "{name}"
        );
        let end = TextRange::empty(size(source.len() - 1));
        assert_eq!(format(name, source, end), None, "{name}");
    }
}

/// A file without a declaration has only its comments to format.
#[test]
fn a_request_in_a_file_of_comments_formats_the_file() {
    let source = "\n\n  // a\n";
    let edit = format("A.java", source, at(source, "// a")).unwrap();
    assert_eq!(apply(source, &edit), "// a\n");
}

/// `REQ-8206`: a request for the whole file gives what formatting it gives.
#[test]
fn a_request_for_the_whole_file_formats_the_file() {
    let source = "class  A{}\n\n\nclass  B{}";
    let range = TextRange::up_to(TextSize::of(source));
    let edit = format("A.java", source, range).unwrap();
    let formatted = format_lossless("A.java", source, &FormatOptions::default());
    assert_eq!(apply(source, &edit), formatted);
}

/// No range is no edit, and any other language is an error.
#[test]
fn an_empty_request_and_another_language_give_no_edit() {
    let source = "class  A{}";
    let root = parse("A.java", source);
    let options = FormatOptions::default();
    assert_eq!(
        format_ranges(&root, source, &[], Language::Java, &options),
        Ok(Vec::new())
    );
    let range = at(source, "A");
    assert!(format_range(&root, source, range, Language::Scala, &options).is_err());
    let line = line_indentation(&root, source, range.start(), Language::Scala, &options);
    assert_eq!(line, None);
}

#[test]
fn a_member_selection_stays_inside_its_class_body() {
    let source = "class A {\n    int   x=1;\n    int   y=2;\n}\n";
    let edit = format("A.java", source, at(source, "y=2")).unwrap();
    assert_eq!(
        apply(source, &edit),
        "class A {\n    int   x=1;\n    int y = 2;\n}\n"
    );
}

#[test]
fn a_selection_spanning_two_statements_leaves_the_third_alone() {
    let source = "class A {\n    void f() {\n        int  a=1;\n        int  b=2;\n        int  c=3;\n    }\n}\n";
    let range = at(source, "a=1").cover(at(source, "b=2"));
    let edit = format("A.java", source, range).unwrap();
    assert_eq!(
        apply(source, &edit),
        "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n        int  c=3;\n    }\n}\n"
    );
}

#[test]
fn a_formatted_container_yields_no_edit_even_when_the_rest_is_unformatted() {
    let source = "class A {\n    int x = 1;\n    int   y=2;\n}\n";
    assert_eq!(format("A.java", source, at(source, "x = 1")), None);
}

#[test]
fn range_formatting_includes_comment_printed_after_semicolon() {
    let source = "class A {\n    int a = 1 // keep me\n;\n}\n";
    let edit = format("A.java", source, at(source, "a =")).unwrap();
    assert_eq!(replaced(source, &edit), "    int a = 1 // keep me\n;");
    assert_eq!(edit.new_text, "    int a = 1; // keep me");
}

#[test]
fn range_formatting_keeps_code_after_a_moved_line_comment() {
    for (source, expected) in [
        (
            "class A {int a=1 // keep\n;}",
            "class A {int a = 1; // keep\n}",
        ),
        ("enum E {A // keep\n,B}", "enum E {A, // keep\nB}"),
    ] {
        let start = TextRange::empty(size(source.find('{').unwrap() + 1));
        let edit = format("A.java", source, start).unwrap();
        assert_eq!(apply(source, &edit), expected, "{source}");
    }
}

#[test]
fn range_inside_a_verbatim_template_never_copies_the_whole_string() {
    let source = "val text=\"${run { val x=1; x }}\"\n";
    assert_eq!(format("A.kt", source, at(source, "x=1")), None);
}

#[test]
fn adjacent_statements_do_not_borrow_each_others_line_breaks() {
    let source = "class A{void f(){int x=1;int y=2;int z=3;}}";
    let edit = format("A.java", source, at(source, "int y")).unwrap();
    assert_eq!(replaced(source, &edit), "int y=2;");
    assert_eq!(edit.new_text, "int y = 2;");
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
    let edit = format("A.java", &source, at(&source, "a  +  b + 700;")).unwrap();
    assert_eq!(replaced(&source, &edit), "        int sum = a  +  b + 700;");
    assert_eq!(edit.new_text, "        int sum = a + b + 700;");
}

#[test]
fn disjoint_ranges_share_one_print_and_stay_confined() {
    let source = large_java(40);
    let root = parse("A.java", &source);
    let requests = [
        at(&source, "a  +  b + 3;"),
        at(&source, "a  +  b + 30;"),
        // Two requests in one statement share its edit.
        at(&source, "sum = a  +  b + 30;"),
    ];
    let options = FormatOptions::default();
    let edits = format_ranges(&root, &source, &requests, Language::Java, &options).unwrap();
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

/// The indentation of the line after `line` in `source`.
fn indent_after(name: &str, source: &str, line: &str, options: &FormatOptions) -> Option<String> {
    let start = source.find(line).expect("the line is there") + line.len();
    line_indentation(
        &parse(name, source),
        source,
        size(start),
        language(name),
        options,
    )
}

/// `REQ-9860`: `line_indentation` computes the target indentation of blank
/// lines and closing braces from the formatter's IR and options.
#[test]
fn line_indentation_matches_formatter_indent_for_java_and_kotlin() {
    let spaces = FormatOptions::default();
    let java = "class A {\n    void run() {\n\n        }\n}\n";
    let indent = |line| indent_after("A.java", java, line, &spaces);
    assert_eq!(indent("run() {\n").as_deref(), Some("        "));
    assert_eq!(indent("run() {\n\n").as_deref(), Some("    "));

    let tabs = FormatOptions {
        indent_style: IndentStyle::Tabs,
        ..spaces
    };
    let kotlin = "class A {\n\tfun run() {\n\n\t\t}\n}\n";
    assert_eq!(
        indent_after("A.kt", kotlin, "run() {\n", &tabs).as_deref(),
        Some("\t\t")
    );
}

/// `REQ-9860`: the text around a blank line is parsed without its file name,
/// and a module descriptor still reads as one.
#[test]
fn a_blank_line_in_a_module_descriptor_is_indented() {
    let source = "module m {\n    requires a;\n\n    exports b;\n}\n";
    assert_eq!(
        indent_after(
            "module-info.java",
            source,
            "requires a;\n",
            &FormatOptions::default()
        )
        .as_deref(),
        Some("    ")
    );
}

/// `REQ-1422`, `REQ-9860`: a line inside broken code keeps its indentation.
#[test]
fn a_line_inside_an_error_region_has_no_target_indentation() {
    let source = "class A { }\n) (\n   ) x\n";
    let root = parse("A.java", source);
    assert!(
        root.descendants()
            .any(|node| node.kind() == SyntaxKind::ERROR)
    );
    assert_eq!(
        indent_after("A.java", source, ") (\n", &FormatOptions::default()),
        None
    );
}

#[test]
fn overlapping_range_requests_merge_to_one_edit() {
    let source = "class A {\nint  x;\nint  y;\n}";
    let root = parse("A.java", source);
    let requests = [at(source, "int  x"), at(source, "x;")];
    let edits = vlie_formatter::range::format_ranges(
        &root,
        source,
        &requests,
        Language::Java,
        &FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(edits.len(), 1);
    assert_eq!(replaced(source, &edits[0]), "int  x;");
    assert_eq!(edits[0].new_text, "    int x;");
}

#[test]
fn line_indentation_rejects_an_offset_inside_a_utf8_character() {
    let source = "class A { String s=\"é\"; }";
    let root = parse("A.java", source);
    let options = FormatOptions::default();
    let byte = source.find('é').unwrap();
    assert_eq!(
        vlie_formatter::line_indentation(&root, source, size(byte + 1), Language::Java, &options),
        None
    );
    assert_eq!(
        vlie_formatter::line_indentation(&root, source, size(byte), Language::Java, &options),
        Some(String::new())
    );
}

#[test]
fn a_cursor_at_a_token_boundary_prefers_the_next_token_and_at_eof_keeps_the_last() {
    for name in ["A.java", "A.kt"] {
        let source = "class  A{}class  B{}";
        let boundary = source.find("class  B").unwrap();
        for offset in [boundary, source.len()] {
            let edit = format(name, source, TextRange::empty(size(offset))).unwrap();
            assert_eq!(replaced(source, &edit), "class  B{}", "{name}: {offset}");
            assert_eq!(edit.new_text, "class B {}", "{name}: {offset}");
        }
    }
}

#[test]
fn a_line_without_any_token_has_zero_target_indentation() {
    for name in ["A.java", "A.kt"] {
        let source = "";
        let root = parse(name, source);
        assert_eq!(
            line_indentation(
                &root,
                source,
                size(0),
                language(name),
                &FormatOptions::default(),
            ),
            Some(String::new()),
            "{name}"
        );
    }
}

#[test]
fn indentation_inside_multiline_verbatim_text_uses_its_mapped_end() {
    for (name, source) in [
        ("A.java", "class A {String s=\"\"\"\n  body\n    \"\"\";}"),
        ("A.kt", "val s=\"\"\"\n  body\n    \"\"\""),
    ] {
        let root = parse(name, source);
        for needle in ["body", "    \"\"\""] {
            let offset = size(source.find(needle).unwrap());
            assert_eq!(
                line_indentation(
                    &root,
                    source,
                    offset,
                    language(name),
                    &FormatOptions::default()
                )
                .as_deref(),
                Some("    "),
                "{name}: {needle:?}"
            );
        }
    }
}

#[test]
fn a_blank_line_probe_that_reenters_recovery_has_no_indentation() {
    // A caller can supply a repaired tree before the formatter reparses the
    // same text with a blank-line comment inserted. The probe must refuse a
    // line that falls back into the parser's verbatim recovery region.
    let source = "class A { }\n) (\n\n   ) x\n";
    let original = parse("A.java", source);
    let tokens = original
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .map(|token| rowan::NodeOrToken::Token(token.green().to_owned()))
        .collect::<Vec<_>>();
    let root = vlie_syntax::SyntaxNode::new_root(rowan::GreenNode::new(
        rowan::SyntaxKind(SyntaxKind::SOURCE_FILE as u16),
        tokens,
    ));
    let offset = size(source.find("\n\n").unwrap() + 1);
    assert_eq!(
        line_indentation(
            &root,
            source,
            offset,
            Language::Java,
            &FormatOptions::default()
        ),
        None
    );
    let source = "class A {\n\n}";
    let root = parse("A.java", source);
    let offset = size(source.find("\n\n").unwrap() + 1);
    assert_eq!(
        line_indentation(
            &root,
            source,
            offset,
            Language::Java,
            &FormatOptions::default()
        )
        .as_deref(),
        Some("    ")
    );
}

#[test]
fn range_formatting_on_a_child_ignores_a_cursor_before_its_start() {
    let source = "class A { int  x; }";
    let root = parse("A.java", source);
    let field = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
        .unwrap();
    assert!(field.text_range().start() > size(0));
    assert_eq!(
        format_range(
            &field,
            source,
            TextRange::empty(size(0)),
            Language::Java,
            &FormatOptions::default()
        )
        .unwrap(),
        None
    );
    let edit = format("A.java", source, at(source, "int")).unwrap();
    assert_eq!(edit.new_text, "int x;");
}

#[test]
fn range_formatting_rejects_a_moved_separator_inside_a_mismatched_character() {
    let source = "enum E {A // keep\n,B}";
    let root = parse("A.java", source);
    let cursor = at(source, "A //");
    let options = FormatOptions::default();
    let edit = format_range(&root, source, cursor, Language::Java, &options)
        .unwrap()
        .unwrap();
    assert_eq!(apply(source, &edit), "enum E {A, // keep\nB}");
    let mismatched = source.replace(",B", "é");
    assert_eq!(
        format_range(&root, &mismatched, cursor, Language::Java, &options).unwrap(),
        None
    );
}
