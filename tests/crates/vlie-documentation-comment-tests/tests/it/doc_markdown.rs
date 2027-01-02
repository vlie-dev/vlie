// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_documentation_comment::{
    DocComment, DocNode, MarkdownCodeKind, is_markdown_line, parse_markdown,
};
use vlie_parser_java::parse_java_raw;
use vlie_syntax::parser::{ParseMode, SyntaxNode};

fn read(lines: &[&str]) -> DocComment {
    let source: String = lines.iter().map(|line| format!("/// {line}\n")).collect();
    let tree = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
    let tokens: Vec<_> = tree
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(is_markdown_line)
        .collect();
    parse_markdown(&tokens).unwrap()
}

fn references(doc: &DocComment) -> Vec<&str> {
    doc.items()
        .into_iter()
        .filter_map(|item| match item {
            vlie_documentation_comment::DocItem::Reference { reference, .. } => {
                reference.type_text.as_deref()
            }
            _ => None,
        })
        .collect()
}

fn assert_code(lines: &[&str], expected: &[(MarkdownCodeKind, &str)]) {
    let doc = read(lines);
    assert!(doc.problems.is_empty(), "{lines:?}: {:?}", doc.problems);
    assert!(references(&doc).is_empty(), "{lines:?}: {:?}", doc.items());
    let code: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|node| match node {
            DocNode::MarkdownCode { kind, text, .. } => Some((*kind, text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(code, expected, "{lines:?}");
}

fn assert_visible(lines: &[&str]) {
    let doc = read(lines);
    assert!(doc.problems.is_empty(), "{lines:?}: {:?}", doc.problems);
    assert_eq!(references(&doc), ["Visible"], "{lines:?}");
}

fn assert_nonparagraph_leaf(line: &str) {
    // The opening text anchors common indentation and starts a paragraph.
    // A heading, underline, thematic break or blank line must end it.
    assert_code(
        &["Start", line, "    {@link Hidden}"],
        &[(MarkdownCodeKind::IndentedBlock, "{@link Hidden}")],
    );
}

fn assert_fence(line: &str) {
    // Unindented content could never be an indented code block.
    let text = format!("{line}\n{{@link Hidden}}");
    assert_code(
        &[line, "{@link Hidden}"],
        &[(MarkdownCodeKind::FencedBlock, &text)],
    );
}

fn assert_other(line: &str, list_indent: usize) {
    // An ordinary line starts a paragraph, so indentation alone cannot
    // start a code block. After a blank, it has no container to continue.
    assert_visible(&[line, "    {@link Visible}"]);
    let indented = format!("{}{{@link Hidden}}", " ".repeat(list_indent));
    assert_code(
        &[line, "", &indented],
        &[(MarkdownCodeKind::IndentedBlock, "{@link Hidden}")],
    );
}

fn assert_list_item(line: &str, item_indent: usize) {
    // A list's continuation after a blank is indented to its content
    // column, and code starts four columns further in.
    let continuation = format!("{}{{@link Visible}}", " ".repeat(item_indent.max(4)));
    assert_visible(&[line, "", &continuation]);
    let just_below = format!("{}{{@link Visible}}", " ".repeat(item_indent + 3));
    assert_visible(&[line, "", &just_below]);
    let code = format!("{}{{@link Hidden}}", " ".repeat(item_indent + 4));
    assert_code(
        &[line, "", &code],
        &[(MarkdownCodeKind::IndentedBlock, "{@link Hidden}")],
    );
}

#[test]
fn a_line_is_classified_by_its_start() {
    for line in ["   ", "## Title", "---", "* * *"] {
        assert_nonparagraph_leaf(line);
    }
    for line in ["```java", "~~~ x"] {
        assert_fence(line);
    }
    for line in ["#######", "text"] {
        assert_other(line, 4);
    }
    // A backtick in the info string disqualifies a fence. The unmatched
    // opening run still permits a shorter literal span on that same line.
    assert_visible(&["```a`b", "    {@link Visible}"]);
    assert_code(
        &["```a`b", "", "    {@link Hidden}"],
        &[
            (MarkdownCodeKind::Span, "`a`"),
            (MarkdownCodeKind::IndentedBlock, "{@link Hidden}"),
        ],
    );
    for (line, indent) in [("- item", 2), ("12. item", 4)] {
        assert_list_item(line, indent);
    }
    // Opening a quote changes blocks, so a span from the preceding
    // paragraph cannot hide the reference on the quoted line.
    assert_visible(&["Start `", "> quote", "{@link Visible}`"]);
    assert_code(
        &["> `code", "> {@link Hidden}`"],
        &[(MarkdownCodeKind::Span, "`code\n> {@link Hidden}`")],
    );
}

#[test]
fn markdown_block_marker_boundaries() {
    for line in ["", "#", "###### h", "=", "-- \t", "_ _ _", "- - -"] {
        assert_nonparagraph_leaf(line);
    }
    for line in ["````rust", "~~~a~b"] {
        assert_fence(line);
    }
    for line in ["####### h", "#word", "_ _", "-list", "``", "1.no space"] {
        assert_other(line, 4);
    }
    assert_other("1234567890. item", 12);
    for (line, indent) in [
        ("+ list", 2),
        ("*\tlist", 4),
        ("123456789) item", 11),
        ("1)\titem", 4),
        ("0) item", 3),
    ] {
        assert_list_item(line, indent);
    }
    assert_code(
        &[">", "    {@link Hidden}"],
        &[(MarkdownCodeKind::IndentedBlock, "{@link Hidden}")],
    );
    assert_visible(&["Start `", ">quote {@link Visible}`"]);
}

#[test]
fn fences_and_unclosed_spans_respect_container_boundaries() {
    for (lines, expected) in [
        (
            &[
                "> > ~~~",
                "> > {@link Hidden}",
                "> > ~~~",
                "{@link Visible}",
            ][..],
            &["Visible"][..],
        ),
        (
            &["> ```", "> {@link Hidden}", "{@link Visible}"][..],
            &["Visible"][..],
        ),
        (
            &[
                "- item",
                "  continuation",
                "",
                "      {@link Hidden}",
                "{@link Visible}",
            ][..],
            &["Visible"][..],
        ),
        (
            &["> paragraph", "lazy {@link Visible}"][..],
            &["Visible"][..],
        ),
        (&["~~~", "{@link Hidden}"][..], &[][..]),
        (
            &["`` {@link Hidden} ` x `` then {@link Visible}"][..],
            &["Visible"][..],
        ),
        (
            &[
                "` unclosed",
                "",
                "> ~~~",
                "> {@link Hidden}",
                "> ~~~",
                "{@link Visible}",
            ][..],
            &["Visible"][..],
        ),
    ] {
        let doc = read(lines);
        assert!(doc.problems.is_empty(), "{lines:?}: {:?}", doc.problems);
        assert_eq!(references(&doc), expected, "{lines:?}");
    }
    let doc = read(&["`` literal ` inside ``"]);
    assert!(doc.main_description.iter().any(|node| matches!(node, DocNode::MarkdownCode { kind: MarkdownCodeKind::Span, text, .. } if text == "`` literal ` inside ``")));
}

#[test]
fn common_indentation_unicode_and_markdown_escapes_remain_source_mapped() {
    let doc = read(&[
        "  Intro & < \\{@link Escaped}",
        "  {@link \\u0043}",
        "",
        "      {@link Code}",
    ]);
    assert_eq!(references(&doc), ["C"]);
    assert!(doc.problems.is_empty(), "{:?}", doc.problems);
    assert!(doc.main_description.iter().any(|node| matches!(
        node,
        DocNode::MarkdownCode {
            kind: MarkdownCodeKind::IndentedBlock,
            ..
        }
    )));
    let doc = read(&[
        "> [C]: https://example.test",
        "> [C]",
        "",
        "text",
        "[D]: https://example.test",
        "[D]",
    ]);
    assert!(references(&doc).contains(&"D"));
    assert!(!references(&doc).contains(&"C"));
}

#[test]
fn matching_fence_lengths_and_quote_depths_protect_only_literal_code() {
    for marker in ['`', '~'] {
        for length in 3..=5 {
            let opening = marker.to_string().repeat(length);
            let shorter = marker.to_string().repeat(length - 1);
            let closing = marker.to_string().repeat(length + 1);
            for quote_prefix in ["", "> ", "> > ", ">\t", ">\t>\t"] {
                let lines = [
                    format!("{quote_prefix}{opening}lang"),
                    format!("{quote_prefix}{shorter}"),
                    format!("{quote_prefix}{{@link Hidden}}"),
                    format!("{quote_prefix}{closing}"),
                    format!("{quote_prefix}{{@link Visible}}"),
                ];
                let borrowed: Vec<_> = lines.iter().map(String::as_str).collect();
                let comment = read(&borrowed);
                assert!(
                    comment.problems.is_empty(),
                    "{lines:?}: {:?}",
                    comment.problems
                );
                assert_eq!(references(&comment), ["Visible"], "{lines:?}");
                let code = comment
                    .main_description
                    .iter()
                    .find(|node| {
                        matches!(
                            node,
                            DocNode::MarkdownCode {
                                kind: MarkdownCodeKind::FencedBlock,
                                ..
                            }
                        )
                    })
                    .unwrap();
                assert!(!code.range().is_empty());
            }
        }
    }
}
