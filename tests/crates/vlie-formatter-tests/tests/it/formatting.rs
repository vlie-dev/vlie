// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whole-file formatting: the fixture pairs of `tests/fixtures/`, and the few
//! inputs that a fixture file can't hold.

use std::fmt::Write as _;

use crate::support::{fixture_dir, fixtures, format_lossless, language, parse};
use vlie_core::Language;
use vlie_formatter::{
    FormatError, FormatOptions, IndentStyle, format_node_with_source, format_source,
};
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

fn width(line_width: u16) -> FormatOptions {
    FormatOptions {
        line_width,
        ..FormatOptions::default()
    }
}

/// `REQ-1420`, `REQ-1421`, `REQ-1422`, `REQ-8203`: each `Name.java`, `Name.kt`
/// or `Name.kts` formats to its `.gold`, which holds the same code and formats
/// to itself. `UPDATE_EXPECT=1` writes the golds.
#[test]
fn fixtures_match_their_golds() {
    let update = std::env::var_os("UPDATE_EXPECT").is_some();
    let mut differing = String::new();
    for fixture in fixtures() {
        let gold = fixture_dir().join(format!("{}.gold", fixture.name));
        let actual = format_lossless(&fixture.name, &fixture.source, &FormatOptions::default());
        if update {
            std::fs::write(&gold, actual).expect("the gold is writable");
            continue;
        }
        let expected = std::fs::read_to_string(&gold)
            .unwrap_or_else(|error| panic!("{}: {error}", gold.display()));
        if actual != expected {
            let _ = writeln!(
                differing,
                "=== {} ===\n{actual}--- expected ---\n{expected}",
                fixture.name
            );
        }
    }
    assert!(differing.is_empty(), "{differing}");
}

/// `REQ-1420`, `REQ-8207`: where lines break never changes what the code says.
#[test]
fn fixtures_keep_their_code_at_every_width() {
    for fixture in fixtures() {
        for line_width in [1, 20, 40, 80] {
            format_lossless(&fixture.name, &fixture.source, &width(line_width));
        }
        let tabs = FormatOptions {
            indent_style: IndentStyle::Tabs,
            ..width(60)
        };
        format_lossless(&fixture.name, &fixture.source, &tabs);
    }
}

/// `REQ-1420`, `REQ-1421`: realistic files keep every token and comment.
#[test]
fn realistic_files_keep_their_code() {
    let options = FormatOptions::default();
    for (name, source) in [
        (
            "Shapes.java",
            include_str!("../../../vlie-ide-tests/tests/sweep/Shapes.java"),
        ),
        (
            "Model.kt",
            include_str!("../../../vlie-ide-tests/tests/sweep/Model.kt"),
        ),
    ] {
        format_lossless(name, source, &options);
    }
}

/// A byte order mark stays the first character, against what follows it. An
/// editor hides the mark, so the case isn't a fixture.
#[test]
fn byte_order_marks_stay_against_the_first_token_or_comment() {
    for name in ["A.java", "A.kt"] {
        for prefix in ["\u{feff}", "\u{feff}// header\n"] {
            let source = format!("{prefix}class A{{}}");
            assert_eq!(
                format_lossless(name, &source, &FormatOptions::default()),
                format!("{prefix}class A {{}}\n")
            );
        }
    }
}

/// `REQ-1421`, `REQ-1422`: a file that ends inside a comment or a literal gets
/// no final line break, which would become part of it. `.editorconfig` gives
/// every fixture a final line break, so the cases aren't fixtures.
#[test]
fn a_file_that_ends_inside_a_token_gets_no_final_line_break() {
    for (name, source) in [
        ("A.java", "class A {\n/* still editing"),
        ("A.java", "class A { int  a; /** doc *"),
        ("A.java", "class A { char  c='"),
        ("A.java", "class A { String s=\"\"\""),
        ("A.java", "class A { String s=\"\"\"\n  a"),
        ("A.java", "class A { String s=\"\"\"\n  a\\\"\"\""),
        ("A.java", "class A { String s=\"\"\"\n\\\\\\\"\"\""),
        ("A.kt", "fun f() {\n/* still editing"),
        ("A.kt", "fun f() {\n/* outer /* inner */"),
        ("A.kt", "/** doc /* inner */ *"),
        ("A.kt", "val  a = \""),
        ("A.kt", "val  a = \"abc"),
        ("A.kt", "val  a = \"\"\"abc"),
        ("A.kt", "val  a = \"abc $b"),
        ("A.kt", "val  a = \"abc ${b}"),
    ] {
        let formatted = format_lossless(name, source, &FormatOptions::default());
        assert!(!formatted.ends_with('\n'), "{source:?} -> {formatted:?}");
    }
    for (name, source) in [
        ("A.java", "class A { /* done */"),
        ("A.java", "class A { /* outer /* done */"),
        ("A.java", "class A { String s=\"abc\""),
        ("A.java", "class A { String s=\"abc"),
        ("A.java", "class A { String s=\"abc\\\""),
        ("A.java", "class A { String s=\"\"\"\n  a\\\\\"\"\""),
        ("A.kt", "fun f() {\n/* outer /* inner */ */"),
        ("A.kt", "val  a = \"abc\""),
        ("A.kt", "val  a = 'x"),
        ("A.kt", "val  a = \"${b"),
    ] {
        let formatted = format_lossless(name, source, &FormatOptions::default());
        assert!(formatted.ends_with('\n'), "{source:?} -> {formatted:?}");
    }
}

/// Windows line endings are line breaks in code and in comments, and the output
/// has none. Git can rewrite them in a fixture.
#[test]
fn windows_line_endings_become_line_feeds() {
    for (name, source, expected) in [
        (
            "A.java",
            "class A {\r\n  /* a\r\n   b */\r\n\r\n\r\n  int  x; // c\r\n}\r\n",
            "class A {\n    /* a\n   b */\n\n    int x; // c\n}\n",
        ),
        (
            "A.kt",
            "class A {\r\n  val  x = 1 // c\r\n\r\n\r\n  val y = 2\r\n}\r\n",
            "class A {\n    val x = 1 // c\n\n    val y = 2\n}\n",
        ),
    ] {
        let formatted = format_lossless(name, source, &FormatOptions::default());
        assert_eq!(formatted, expected);
    }
}

/// `REQ-1424`: a comment that prints behind a separator keeps its own place in
/// the source map, and the entries follow the source.
#[test]
fn source_map_follows_source_order_across_deferred_comments() {
    let source = "class A { int a = 1 // first\n, b = 2 // second\n; }";
    let printed = format_source(source, Language::Java, &FormatOptions::default()).unwrap();
    assert!(
        printed
            .source_map
            .is_sorted_by_key(|entry| entry.source_offset)
    );
    for comment in ["// first", "// second"] {
        let start = source.find(comment).unwrap();
        let out = printed.code.find(comment).unwrap();
        for offset in [0, comment.len()] {
            assert!(
                printed.source_map.iter().any(|entry| {
                    usize::from(entry.source_offset) == start + offset
                        && usize::from(entry.output_offset) == out + offset
                }),
                "{comment} at {offset}"
            );
        }
    }
}

/// A 1,000-line file is formatted in every method, and formatting the result
/// again changes nothing (`REQ-1420`). `cargo xtask bench format` times the
/// same pass against its 100 ms budget (`REQ-3902`, `REQ-8200`).
#[test]
fn formats_every_method_of_thousand_line_java_and_kotlin_files() {
    let mut java = String::from("package perf;\n\npublic class Large {\n");
    for i in 0..165 {
        let _ = write!(
            java,
            "    public int method{i}(int a, int b) {{\n        int sum = a + b + {i};\n        if (sum > 10) {{\n            return sum * 2;\n        }}\n        return sum;\n    }}\n"
        );
    }
    java.push_str("}\n");

    let mut kotlin = String::from("package perf\n\nclass Large {\n");
    for i in 0..165 {
        let _ = write!(
            kotlin,
            "    fun method{i}(a: Int, b: Int): Int {{\n        val sum = a + b + {i}\n        if (sum > 10) {{\n            return sum * 2\n        }}\n        return sum\n    }}\n"
        );
    }
    kotlin.push_str("}\n");

    for (name, expected) in [("Large.java", java), ("Large.kt", kotlin)] {
        assert!(expected.lines().count() >= 1_000);
        // Require an edit in every method so returning the input cannot pass.
        let source = expected.replace("a + b", "a  +  b");
        let formatted = format_lossless(name, &source, &FormatOptions::default());
        assert_eq!(formatted, expected, "{name} must format every method");
    }
}

/// `REQ-9889`: nesting far beyond the depth the formatter lays out, and chains
/// that nest once per link, format without overflowing the stack that the
/// server's threads have.
#[test]
fn deep_nesting_formats_without_overflowing_the_stack() {
    const DEPTH: usize = 4_000;
    let nested = |head: &str, open: &str, middle: &str, close: &str, tail: &str| {
        format!(
            "{head}{}{middle}{}{tail}",
            open.repeat(DEPTH),
            close.repeat(DEPTH)
        )
    };
    let java = |open: &str, middle: &str, close: &str| {
        let source = nested(
            "class A {{ void f() {{ x = ",
            open,
            middle,
            close,
            "; }} }}",
        );
        ("A.java", source.replace("{{", "{").replace("}}", "}"))
    };
    let kotlin = |open: &str, middle: &str, close: &str| {
        ("A.kt", nested("val x = ", open, middle, close, "\n"))
    };
    let cases = [
        java("(", "1", ")"),
        java("f(a -> ", "1", ")"),
        java("a + ", "1", ""),
        java("a ? b : ", "1", ""),
        java("", "a", ".b()"),
        ("A.java", nested("", "class A { ", "", "}", "\n")),
        (
            "A.java",
            nested("class A { void f() { ", "if (a) {} else ", "{}", "", "} }"),
        ),
        ("A.java", nested("class A { ", "L<", "X", ">", " f; }")),
        kotlin("(", "1", ")"),
        kotlin("f { ", "1", " }"),
        kotlin("f({ ", "1", " })"),
        kotlin("a ?: ", "1", ""),
        kotlin("", "a", "?.b { it }"),
        kotlin("if (a) b else ", "1", ""),
        kotlin("\"${", "1", "}\""),
    ];
    std::thread::Builder::new()
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(move || {
            for (name, source) in cases {
                let formatted =
                    format_source(&source, language(name), &FormatOptions::default()).unwrap();
                let code = |text: &str| -> String {
                    text.chars().filter(|c| !c.is_whitespace()).collect()
                };
                assert_eq!(code(&formatted.code), code(&source), "{name}");
            }
        })
        .expect("the thread starts")
        .join()
        .expect("no case overflows the stack");
}

/// `REQ-1421`: the parser puts a recovery region inside the block of a lambda.
/// A tree that has it beside the block still prints each comment once.
#[test]
fn a_region_beside_the_block_of_a_lambda_prints_each_comment_once() {
    let source = "val a = { /* before */ g() /* after */ ) }\n";
    let block = parse("A.kt", source)
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_BLOCK)
        .unwrap();
    let region = block.last_child().unwrap();
    assert_eq!(region.kind(), SyntaxKind::ERROR);
    let lambda = block.parent().unwrap();
    let green = lambda
        .green()
        .replace_child(
            block.index(),
            block.green().remove_child(region.index()).into(),
        )
        .insert_child(block.index() + 1, region.green().to_owned().into());
    let root = SyntaxNode::new_root(lambda.replace_with(green));

    let options = FormatOptions::default();
    let printed = format_node_with_source(&root, source, Language::Kotlin, &options).unwrap();
    for text in ["/* before */", "g()", "/* after */ )"] {
        assert_eq!(printed.code.matches(text).count(), 1, "{}", printed.code);
    }
}

/// Any other language is an error that names it, not text in some layout.
#[test]
fn other_languages_are_an_error() {
    let options = FormatOptions::default();
    let error = FormatError::UnsupportedLanguage(Language::Scala);
    assert_eq!(
        format_source("object A", Language::Scala, &options),
        Err(error.clone())
    );
    let root = parse("A.java", "class A {}");
    assert_eq!(
        format_node_with_source(&root, "class A {}", Language::Scala, &options),
        Err(error.clone())
    );
    assert_eq!(
        error.to_string(),
        "Vlie formats Java and Kotlin files, not Scala"
    );
}

#[test]
fn whole_document_whitespace_options_preserve_layout_trivia() {
    for language in [Language::Java, Language::Kotlin] {
        let options = FormatOptions {
            trim_trailing_whitespace: false,
            insert_final_newline: false,
            trim_final_newlines: false,
            ..FormatOptions::default()
        };
        for (source, expected) in [
            ("class A {}  \n", "class A {}  \n"),
            ("class A {}  \n\n", "class A {}  \n\n"),
            ("class A {}  ", "class A {}  "),
        ] {
            let actual = format_source(source, language, &options).unwrap();
            assert_eq!(actual.code, expected, "{language:?}");
        }
        let members = match language {
            Language::Java => ("int x;", "int y;"),
            _ => ("val x = 1", "val y = 2"),
        };
        let source = format!(
            "class A {{\n    {}\n  \n\t\n    {}\n}}  \n \t\n",
            members.0, members.1
        );
        let expected = format!(
            "class A {{\n    {}\n  \n    {}\n}}  \n \t\n",
            members.0, members.1
        );
        assert_eq!(
            format_source(&source, language, &options).unwrap().code,
            expected,
            "{language:?}"
        );
        for (source, expected) in [
            ("\n\n", "\n\n"),
            (" \r\n\t\r  \n", " \n\t\n  \n"),
            ("class A {}  \r", "class A {}  \n"),
            ("class A {}  \r\n \r\n", "class A {}  \n \n"),
            ("class A {}\n \t", "class A {}\n \t"),
            ("", ""),
        ] {
            let actual = format_source(source, language, &options).unwrap();
            assert_eq!(
                actual.code, expected,
                "{language:?}: {source:?}, map {:?}",
                actual.source_map
            );
        }
        let insert = FormatOptions {
            insert_final_newline: true,
            ..options
        };
        assert_eq!(
            format_source("class A {}\n \t", language, &insert)
                .unwrap()
                .code,
            "class A {}\n \t\n"
        );
        let trim = FormatOptions {
            trim_final_newlines: true,
            ..insert
        };
        assert_eq!(
            format_source("class A {}\n \t", language, &trim)
                .unwrap()
                .code,
            "class A {}\n"
        );
        let source = "class A {}  \nclass B {}";
        let printed = format_source(source, language, &options).unwrap();
        assert!(printed.code.contains("{}  \n"));
        let start = source.find("class B").unwrap();
        let out = printed.code.find("class B").unwrap();
        assert!(printed.source_map.iter().any(|entry| {
            usize::from(entry.source_offset) == start && usize::from(entry.output_offset) == out
        }));
        let source = "class A {}\n\n";
        let options = FormatOptions {
            insert_final_newline: false,
            ..FormatOptions::default()
        };
        assert_eq!(
            format_source(source, language, &options).unwrap().code,
            "class A {}\n"
        );
    }
}

#[test]
fn scoped_whitespace_options_keep_range_and_splice_layout() {
    use text_size::{TextRange, TextSize};
    use vlie_formatter::splice::{SplicedRegion, format_splices};

    let source = "class  A {}  \n\n";
    let span = TextRange::up_to(TextSize::of("class  A {}"));
    let whole = TextRange::up_to(TextSize::of(source));
    let defaults = FormatOptions::default();
    let disabled = FormatOptions {
        trim_trailing_whitespace: false,
        insert_final_newline: false,
        trim_final_newlines: false,
        ..defaults
    };
    for name in ["A.java", "A.kt"] {
        let root = parse(name, source);
        let lang = language(name);
        let range =
            |options| vlie_formatter::format_range(&root, source, whole, lang, options).unwrap();
        let default_edit = range(&defaults);
        assert!(default_edit.is_some());
        assert_eq!(range(&disabled), default_edit);

        let regions = [SplicedRegion {
            range: span,
            insertion: false,
        }];
        let splice = |options| format_splices(&root, source, &regions, lang, options).unwrap();
        let default_edits = splice(&defaults);
        assert!(default_edits[0].is_some());
        assert_eq!(splice(&disabled), default_edits);
    }
}

#[test]
fn whitespace_options_preserve_literal_comment_and_recovery_spans() {
    let options = FormatOptions {
        trim_trailing_whitespace: false,
        insert_final_newline: false,
        trim_final_newlines: false,
        ..FormatOptions::default()
    };
    for (language, source, protected) in [
        (
            Language::Java,
            "class A { String s = \"\"\"\n  x  \n  \"\"\"; /* keep  \n  comment */ }\r\n",
            "\"\"\"\n  x  \n  \"\"\"",
        ),
        (
            Language::Kotlin,
            "val s = \"\"\"\n  x  \n  \"\"\" /* keep  \n  comment */\r\n",
            "\"\"\"\n  x  \n  \"\"\"",
        ),
        (
            Language::Java,
            "class A { String s = \"\"\"\r\n  x  \r\n  \"\"\"; }\r\n",
            "\"\"\"\r\n  x  \r\n  \"\"\"",
        ),
        (
            Language::Kotlin,
            "val s = \"\"\"\r\n  x  \r\n  \"\"\"\r\n",
            "\"\"\"\r\n  x  \r\n  \"\"\"",
        ),
        (Language::Java, "class B implements C   D  E{}\n", "D  E"),
        (Language::Kotlin, "val x = 1   2  3\n", "2  3"),
        (
            Language::Java,
            "class A { String s = \"\"\"\n  x  ",
            "\"\"\"\n  x  ",
        ),
        (Language::Kotlin, "val s = \"\"\"\n  x  ", "\"\"\"\n  x  "),
    ] {
        let printed = format_source(source, language, &options).unwrap();
        assert!(
            printed.code.contains(protected),
            "{language:?}: {source:?} -> {:?}",
            printed.code
        );
        if source.contains("/* keep") {
            assert!(printed.code.contains("/* keep  \n  comment */"));
        }
        if source.ends_with("x  ") {
            assert!(printed.code.ends_with(protected), "{:?}", printed.code);
        }
    }
}

#[test]
fn empty_input_has_no_text_or_mapping_in_both_languages() {
    for language in [Language::Java, Language::Kotlin, Language::KotlinScript] {
        let printed =
            vlie_formatter::format_source("", language, &FormatOptions::default()).unwrap();
        assert_eq!(printed.code, "");
        assert!(printed.source_map.is_empty());
    }
}

#[test]
fn whitespace_only_input_keeps_unterminated_trivia_when_configured() {
    let options = FormatOptions {
        trim_trailing_whitespace: false,
        insert_final_newline: false,
        trim_final_newlines: false,
        ..FormatOptions::default()
    };
    for language in [Language::Java, Language::Kotlin] {
        assert_eq!(
            vlie_formatter::format_source(" \t\r\n\t ", language, &options)
                .unwrap()
                .code,
            " \t\n\t "
        );
        assert_eq!(
            vlie_formatter::format_source(" \t\r\n\t ", language, &FormatOptions::default())
                .unwrap()
                .code,
            ""
        );
    }
}

#[test]
fn line_ending_detection_and_conversion_use_crlf_when_present() {
    use vlie_formatter::{line_ending, with_line_ending};

    assert_eq!(line_ending(""), "\n");
    assert_eq!(line_ending("a\rb\nc"), "\n");
    assert_eq!(line_ending("a\nb\r\nc"), "\r\n");
    assert_eq!(
        with_line_ending("a\nb\r\nc\r".into(), "\r\n"),
        "a\r\nb\r\nc\r"
    );
    assert_eq!(with_line_ending("a\r\nb\n".into(), "\n"), "a\r\nb\n");
}

#[test]
fn parser_entry_point_rejects_unsupported_language() {
    let source = "class A {}";
    let options = FormatOptions::default();
    assert_eq!(
        vlie_formatter::format_source_at("A.scala", source, Language::Scala, &options),
        Err(FormatError::UnsupportedLanguage(Language::Scala))
    );
    assert_eq!(
        vlie_formatter::format_source_at("A.java", source, Language::Java, &options)
            .unwrap()
            .code,
        "class A {}\n"
    );
}

#[test]
fn requested_final_newline_does_not_trim_existing_blank_lines() {
    let options = FormatOptions {
        trim_final_newlines: false,
        ..FormatOptions::default()
    };
    for language in [Language::Java, Language::Kotlin] {
        for (source, expected) in [
            ("class A{}", "class A {}\n"),
            ("class A{}\n\n", "class A {}\n\n"),
            ("", ""),
        ] {
            assert_eq!(
                format_source(source, language, &options).unwrap().code,
                expected,
                "{language:?}: {source:?}"
            );
        }
        let preserve = FormatOptions {
            trim_trailing_whitespace: false,
            ..options
        };
        assert_eq!(
            format_source("class A{}\n \t", language, &preserve)
                .unwrap()
                .code,
            "class A {}\n \t\n",
            "{language:?}"
        );
    }
}

#[test]
fn untrimmed_whitespace_remains_attached_to_a_deferred_comment() {
    let options = FormatOptions {
        trim_trailing_whitespace: false,
        ..FormatOptions::default()
    };
    for (source, expected) in [
        (
            "class A { void f() { g(a // why  \n, b); \t\nc(); } }",
            concat!(
                "class A {\n    void f() {\n        g(\n            a, // why  \n",
                "            b\n        ); \t\n        c();\n    }\n}\n"
            ),
        ),
        (
            "class A { void f() { g(a, // why  \nb); \t\nc(); } }",
            concat!(
                "class A {\n    void f() {\n        g(\n            a, // why  \n",
                "            b\n        ); \t\n        c();\n    }\n}\n"
            ),
        ),
    ] {
        let printed = format_source(source, Language::Java, &options).unwrap();
        assert_eq!(printed.code, expected, "{source:?}");
    }
}

#[test]
fn a_leading_byte_order_mark_has_its_own_span_and_no_separator() {
    for language in [Language::Java, Language::Kotlin] {
        let source = "\u{feff}class A{}";
        let printed = format_source(source, language, &FormatOptions::default()).unwrap();
        assert_eq!(printed.code, "\u{feff}class A {}\n", "{language:?}");
        let [first, last] = &printed.spans()[0];
        assert_eq!(usize::from(first.source_offset), 0, "{language:?}");
        assert_eq!(usize::from(first.output_offset), 0, "{language:?}");
        assert_eq!(
            usize::from(last.source_offset),
            '\u{feff}'.len_utf8(),
            "{language:?}"
        );
        assert_eq!(
            usize::from(last.output_offset),
            '\u{feff}'.len_utf8(),
            "{language:?}"
        );
    }
}

#[test]
fn retaining_trailing_whitespace_skips_form_feed_gaps() {
    let options = FormatOptions {
        trim_trailing_whitespace: false,
        ..FormatOptions::default()
    };
    for (gap, expected) in [(" \t\n", " \t"), (" \x0c\n", "")] {
        let source = format!("class A {{ int x;{gap}int y; }}");
        assert_eq!(
            format_source(&source, Language::Java, &options)
                .unwrap()
                .code,
            format!("class A {{\n    int x;{expected}\n    int y;\n}}\n"),
            "{source:?}"
        );
    }
}

#[test]
fn deferred_comment_past_the_final_token_keeps_its_text() {
    let options = FormatOptions {
        trim_trailing_whitespace: false,
        ..FormatOptions::default()
    };
    for (source, expected) in [
        ("package p // c  \n;", "package p; // c  \n"),
        ("package p; // c  \n", "package p; // c  \n"),
        ("package p // c  \n; \t\n", "package p; // c   \t\n"),
    ] {
        let printed = format_source(source, Language::Java, &options).unwrap();
        assert_eq!(printed.code, expected, "{source:?}");
        for [start, end] in printed.spans() {
            assert_eq!(
                &source[usize::from(start.source_offset)..usize::from(end.source_offset)],
                &printed.code[usize::from(start.output_offset)..usize::from(end.output_offset)],
                "{source:?}"
            );
        }
    }
}
