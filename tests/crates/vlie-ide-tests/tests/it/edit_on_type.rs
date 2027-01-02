// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_formatter::FormatOptions;
use vlie_ide_edit::on_type::indent_edit;
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_test_mocks::TestDb;

fn edit(java: bool, text: &str, cursor: &str, typed: &str) -> Option<(TextRange, String)> {
    let mut db = TestDb::new();
    let file = if java {
        db.add_java(text).0
    } else {
        db.add_kotlin(text).0
    };
    let offset = TextSize::from((text.find(cursor).unwrap() + cursor.len()) as u32);
    indent_edit(
        db.db(),
        &SyntaxDocument::File(file),
        offset,
        typed,
        &FormatOptions::default(),
    )
}

/// REQ-9972: a newline after an opening brace indents the new line one
/// level deeper, in Java and in Kotlin.
#[test]
fn a_newline_after_a_brace_indents_one_level() {
    let java = "class A {\n    void run() {\n\n    }\n}\n";
    assert_eq!(
        edit(true, java, "void run() {\n", "\n"),
        Some((
            TextRange::new(TextSize::from(27), TextSize::from(27)),
            "        ".to_owned()
        ))
    );
    let kotlin = "class A {\n    fun run() {\n\n    }\n}\n";
    assert_eq!(
        edit(false, kotlin, "fun run() {\n", "\n").map(|(_, indent)| indent),
        Some("        ".to_owned())
    );
}

/// REQ-9972: a `}` typed first on its line dedents it to its `{`'s
/// level, and one typed after other text changes nothing.
#[test]
fn a_closing_brace_dedents_its_line() {
    let java = "class A {\n    void run() {\n        }\n}\n";
    assert_eq!(
        edit(true, java, "        }", "}"),
        Some((
            TextRange::new(TextSize::from(27), TextSize::from(35)),
            "    ".to_owned()
        ))
    );
    let after_text = "class A { void run() { int x = 1; } }\n";
    assert_eq!(edit(true, after_text, "1; }", "}"), None);
}

/// A bracket inside a string or a comment opens nothing.
#[test]
fn brackets_in_strings_and_comments_count_for_nothing() {
    let java = "class A {\n    String s = \"{{\"; // (\n\n}\n";
    assert_eq!(
        edit(true, java, "// (\n", "\n").map(|(_, indent)| indent),
        Some("    ".to_owned())
    );
}

/// A line inside a text block, a raw string or a doc comment keeps its
/// whitespace, which is the literal's or the comment's own text.
#[test]
fn a_line_inside_a_string_or_a_comment_gets_no_edit() {
    let block = "class A {\n    String s = \"\"\"\n\n        text\"\"\";\n}\n";
    assert_eq!(edit(true, block, "\"\"\"\n", "\n"), None);
    let doc = "class A {\n    /**\n     * \n     */\n    void run() {}\n}\n";
    assert_eq!(edit(true, doc, "/**\n", "\n"), None);
    let raw = "fun f() {\n    val s = \"\"\"\n\n    x\"\"\"\n}\n";
    assert_eq!(edit(false, raw, "\"\"\"\n", "\n"), None);
}

#[test]
fn newlines_continue_javadoc_and_kdoc_without_duplicating_stars() {
    for java in [true, false] {
        let text = "\t/** hello\n\n\t */";
        let (range, replacement) = edit(java, text, "hello\n", "\n").unwrap();
        assert!(range.is_empty());
        assert_eq!(replacement, "\t * ");
        let text = "/**\n   * hello\n  world\n */";
        let (range, replacement) = edit(java, text, "hello\n", "\n").unwrap();
        assert_eq!(&text[range], "  ");
        assert_eq!(replacement, "   * ");
        assert_eq!(edit(java, "/**\n */", "/**\n", "\n"), None);
        assert_eq!(edit(java, "/*\n\n */", "/*\n", "\n"), None);
    }
}

/// A line that already has its indentation gets no edit.
#[test]
fn a_line_already_indented_gets_no_edit() {
    let java = "class A {\n    \n}\n";
    assert_eq!(edit(true, java, "class A {\n", "\n"), None);
}

/// REQ-9860: typing `;` re-indents only the statement's line to match the
/// formatter without touching neighboring lines.
#[test]
fn typing_semicolon_indents_the_statement_line() {
    let java = "class A {\n    void run() {\nint x = 1;\n    }\n}\n";
    let result = edit(true, java, "int x = 1;", ";");
    assert_eq!(
        result,
        Some((
            TextRange::new(TextSize::from(27), TextSize::from(27)),
            "        ".to_owned(),
        ))
    );
}
