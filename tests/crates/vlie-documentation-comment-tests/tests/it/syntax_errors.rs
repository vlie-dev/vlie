// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind::{self, *};
use vlie_documentation_comment::{DocComment, DocNode, parse};

fn assert_problem(text: &str, expected: DiagnosticKind, offset: usize) -> DocComment {
    let source = format!("/** {text} */");
    let doc = parse(&source).unwrap();
    assert_eq!(
        doc.problems
            .iter()
            .map(|problem| problem.kind)
            .collect::<Vec<_>>(),
        [expected],
        "{text}"
    );
    let range = doc.problems[0].range;
    assert_eq!(usize::from(range.start()), 4 + offset, "{text}: {range:?}");
    assert_eq!(usize::from(range.end()), 5 + offset, "{text}: {range:?}");
    doc
}

#[test]
fn malformed_entities_and_html_report_their_own_problem() {
    for (text, expected, offset) in [
        ("&?", DocBadEntity, 0),
        ("&#x;", DocBadEntity, 2),
        ("&word", DocMissingSemicolon, 4),
        ("&#123", DocMissingSemicolon, 4),
        ("<", DocMalformedHtml, 0),
        ("</p", DocMalformedHtml, 0),
        ("<p attr='unfinished", DocMalformedHtml, 0),
        ("<!wrong>", DocInvalidHtml, 1),
        ("<![CDATA[unfinished", DocInvalidHtml, 18),
        ("<!-- unfinished", DocMalformedHtml, 0),
        ("<!doctype>", DocMalformedHtml, 0),
    ] {
        let doc = assert_problem(text, expected, offset);
        assert!(
            doc.main_description
                .iter()
                .any(|node| matches!(node, DocNode::Erroneous { .. })),
            "{text}"
        );
    }
}

#[test]
fn malformed_tag_bodies_report_their_own_problem() {
    for (text, expected, offset) in [
        ("{@}", DocNoTagName, 2),
        ("@", DocNoTagName, 1),
        ("@code text", DocBadInlineTag, 4),
        ("@param <T", DocGtExpected, 9),
        ("@param 3name", DocIdentifierExpected, 11),
        ("@serialField 3name int", DocIdentifierExpected, 21),
        ("@see", DocNoContent, 3),
        ("{@index}", DocNoContent, 6),
        ("{@systemProperty}", DocNoContent, 15),
        ("@spec https://example.test", DocNoTitle, 25),
        ("@spec", DocNoUrl, 4),
        ("{@docRoot extra}", DocUnexpectedContent, 10),
        ("{@code unfinished", DocUnterminatedInlineTag, 16),
        ("{@link Foo#method(int", DocUnterminatedSignature, 20),
        (
            "{@link Foo#method(@A int)}",
            DocRefAnnotationsNotAllowed,
            18,
        ),
        ("{@link Foo#method()x}", DocRefBadParens, 18),
        ("{@link /Foo}", DocRefSyntaxError, 7),
        ("@throws Foo#method", DocRefUnexpectedInput, 11),
    ] {
        assert_problem(text, expected, offset);
    }
}

#[test]
fn block_comment_delimiters_and_line_endings_preserve_ranges() {
    for text in [
        "",
        "/",
        "/* ordinary */",
        "/**",
        "/** unclosed",
        "/// line",
        " /** text */",
    ] {
        assert!(parse(text).is_none(), "{text}");
    }
    for text in ["/***/", "/****/", "/**    */", "/**\r\n * \r\n */"] {
        let doc = parse(text).unwrap();
        assert!(!doc.has_main_description(), "{text}");
        assert!(doc.problems.is_empty(), "{text}");
    }
    for ending in ["\n", "\r", "\r\n"] {
        let text = format!("/**{ending} * é{ending} * {{@code 𐐀}}{ending} */");
        let doc = parse(&text).unwrap();
        assert!(doc.problems.is_empty());
        let inline = doc
            .main_description
            .iter()
            .find(|node| matches!(node, DocNode::InlineTag(_)))
            .unwrap();
        let range = inline.range();
        assert_eq!(
            &text[usize::from(range.start())..usize::from(range.end())],
            "{@code 𐐀}"
        );
    }
}

#[test]
fn node_range_accessor_returns_each_nodes_full_source_span() {
    let constructs = [
        "text",
        "&amp;",
        "<p>",
        "</p>",
        "<!-- comment -->",
        "<![CDATA[value]]>",
        "{@code text}",
        "&bad",
    ];
    for construct in constructs {
        let source = format!("/** {construct} */");
        let doc = parse(&source).unwrap();
        let node = doc.main_description.first().unwrap();
        let range = node.range();
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            construct
        );
    }
}

#[test]
fn generated_comment_fragments_keep_ranges_on_character_boundaries() {
    let alphabet = [
        'a', 'é', '𐐀', ' ', '\n', '&', '#', ';', '<', '>', '{', '}', '@', '[', ']', '"', '\'', '*',
        '/', '\\',
    ];
    for first in alphabet {
        for second in alphabet {
            for third in alphabet {
                let content = format!("{first}{second}{third}");
                // The input is one comment token. An embedded closing
                // delimiter belongs to a different tokenization contract.
                if content.contains("*/") {
                    continue;
                }
                let source = format!("/** {content} */");
                let doc = parse(&source).unwrap();
                let in_source = |range: rowan::TextRange| {
                    assert!(
                        source.is_char_boundary(usize::from(range.start())),
                        "{source:?}: {range:?}"
                    );
                    assert!(
                        source.is_char_boundary(usize::from(range.end())),
                        "{source:?}: {range:?}"
                    );
                };
                for problem in &doc.problems {
                    in_source(problem.range);
                }
                let mut nodes: Vec<_> = doc.main_description.iter().collect();
                for tag in &doc.block_tags {
                    in_source(tag.range);
                    in_source(tag.name_range);
                    nodes.extend(&tag.content);
                }
                while let Some(node) = nodes.pop() {
                    in_source(node.range());
                    match node {
                        DocNode::InlineTag(tag) => {
                            in_source(tag.name_range);
                            nodes.extend(&tag.content);
                        }
                        DocNode::HtmlStartTag(tag) => {
                            in_source(tag.name_range);
                            for attribute in &tag.attributes {
                                in_source(attribute.range);
                                in_source(attribute.name_range);
                                nodes.extend(&attribute.value_nodes);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

#[test]
fn diagnostic_spans_match_the_failing_character() {
    for (source, kind, marker) in [
        ("/** {@} */", DocNoTagName, "}"),
        ("/** @param <T x */", DocGtExpected, " x"),
        ("/** < broken */", DocMalformedHtml, "<"),
        ("/** {@docRoot x} */", DocUnexpectedContent, "x"),
        ("/** {@link /Foo} */", DocRefSyntaxError, "/Foo"),
    ] {
        let comment = parse(source).unwrap();
        let [problem] = comment.problems.as_slice() else {
            panic!("{source}: {:?}", comment.problems);
        };
        assert_eq!(problem.kind, kind);
        let start = source.find(marker).unwrap();
        assert_eq!(
            problem.range,
            rowan::TextRange::new(
                rowan::TextSize::try_from(start).unwrap(),
                rowan::TextSize::try_from(start + 1).unwrap()
            ),
            "{source}"
        );
    }
}

#[test]
fn block_decoration_and_unicode_whitespace_preserve_content() {
    for (source, expected) in [
        ("/**** text **/", "text"),
        (
            "/**\n  without star\n   ** next\n */",
            "without star\n next",
        ),
        ("/**\n *** first\n ** second\n */", "first\n second"),
    ] {
        let doc = parse(source).unwrap();
        let actual: String = doc
            .main_description
            .iter()
            .filter_map(|node| match node {
                DocNode::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(actual.trim(), expected, "{source:?}");
    }
    let doc = parse("/** @param\u{2003}n description */").unwrap();
    assert!(doc.problems.is_empty());
    assert!(
        matches!(doc.items().as_slice(), [vlie_documentation_comment::DocItem::Param { name, .. }] if name.as_str() == "n")
    );
}

#[test]
fn generated_markdown_fragments_keep_errors_inside_the_token() {
    use vlie_documentation_comment::parse_markdown;
    use vlie_syntax::parser::{SyntaxNode, VlieLang};
    use vlie_syntax_kind::SyntaxKind;
    let alphabet = [
        '@', '{', '}', '<', '>', '`', '~', '[', ']', 'é', '𐐀', ' ', '\\',
    ];
    for first in alphabet {
        for second in alphabet {
            for third in alphabet {
                let source = format!("/// {first}{second}{third}");
                let mut builder = rowan::GreenNodeBuilder::new();
                builder.start_node(VlieLang::kind_to_raw(SyntaxKind::SOURCE_FILE));
                builder.token(VlieLang::kind_to_raw(SyntaxKind::LINE_COMMENT), &source);
                builder.finish_node();
                let root = SyntaxNode::new_root(builder.finish());
                let token = root.first_token().unwrap();
                let doc = parse_markdown(&[token]).unwrap();
                let check = |range: rowan::TextRange| {
                    assert!(
                        source.is_char_boundary(usize::from(range.start())),
                        "{source:?}: {range:?}"
                    );
                    assert!(
                        source.is_char_boundary(usize::from(range.end())),
                        "{source:?}: {range:?}"
                    );
                };
                for problem in &doc.problems {
                    check(problem.range);
                }
                for node in &doc.main_description {
                    check(node.range());
                }
                for tag in &doc.block_tags {
                    check(tag.range);
                    check(tag.name_range);
                    check(tag.content_range);
                }
            }
        }
    }
}
