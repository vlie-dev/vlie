// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use vlie_documentation_comment::{
    AttributeValueKind, BlockTagKind, DeclarationKind, DeclarationKinds, DocNode, DocTag,
    MarkdownCodeKind, STANDARD_TAGS, StandardTag, TagContent, TagForm, attached_comment,
    lookup_tag, parse, parse_markdown,
};
use vlie_parser_java::parse_java_raw as parse_java;
use vlie_syntax::parser::{ParseMode, SyntaxNode};

fn slice(source: &str, range: TextRange) -> &str {
    &source[usize::from(range.start())..usize::from(range.end())]
}

#[test]
fn traditional_comment_builds_tree_with_ranges() {
    let raw = concat!(
        "/**\n",
        " * Summary with &amp; &#64; &#x41;\n",
        " * <a href=\"https://example.com\" title='hi' data-id=42 hidden>link</a>\n",
        " * <br/>\n",
        " * <!-- note -->\n",
        " * <![CDATA[raw]]>\n",
        " * {@code x + 1}\n",
        " * {@link java.base/java.util.List#add(int idx, Object... items) add items}\n",
        " * {@snippet lang=\"java\" class='Demo' :\n",
        " *   int a = 1;\n",
        " * }\n",
        " * @param <T> type param\n",
        " * @param x value param\n",
        " * @throws java.io.IOException on error\n",
        " * @see \"The Book\"\n",
        " * @serialField count int the count\n",
        " * @spec https://example.com/spec Example Spec\n",
        " * @deprecated use replacement\n",
        " */\n",
    );
    let trimmed = raw.trim_end();
    let doc = parse(trimmed).expect("valid block doc comment");
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );
    assert!(doc.has_main_description());
    assert!(!doc.inherits_doc());

    // Text runs have exact ranges
    let first_text = match &doc.main_description[0] {
        DocNode::Text { text, range } => (text.as_str(), slice(trimmed, *range)),
        other => panic!("expected leading text, got {other:?}"),
    };
    assert_eq!(first_text.0, "Summary with ");
    assert_eq!(first_text.1, "Summary with ");

    // Entities
    let entities: Vec<(&str, &str)> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::Entity { name, range } => Some((name.as_str(), slice(trimmed, *range))),
            _ => None,
        })
        .collect();
    assert_eq!(
        entities,
        vec![("amp", "&amp;"), ("#64", "&#64;"), ("#x41", "&#x41;")]
    );

    // HTML start tags
    let start_tags: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::HtmlStartTag(tag) => Some(tag),
            _ => None,
        })
        .collect();
    assert_eq!(start_tags.len(), 2);
    let a_tag = start_tags[0];
    assert_eq!(a_tag.name, "a");
    assert_eq!(slice(trimmed, a_tag.name_range), "a");
    assert_eq!(
        slice(trimmed, a_tag.range),
        "<a href=\"https://example.com\" title='hi' data-id=42 hidden>"
    );
    assert!(!a_tag.self_closing);
    assert_eq!(a_tag.attributes.len(), 4);
    assert_eq!(a_tag.attributes[0].name, "href");
    assert_eq!(slice(trimmed, a_tag.attributes[0].name_range), "href");
    assert_eq!(
        slice(trimmed, a_tag.attributes[0].range),
        "href=\"https://example.com\""
    );
    assert_eq!(
        a_tag.attributes[0].value_kind,
        AttributeValueKind::DoubleQuoted
    );
    assert_eq!(
        a_tag.attributes[0].value.as_deref(),
        Some("https://example.com")
    );
    assert_eq!(
        slice(trimmed, a_tag.attributes[0].value_range.unwrap()),
        "https://example.com"
    );
    assert!(matches!(
        a_tag.attributes[0].value_nodes.as_slice(),
        [DocNode::Text { text, .. }] if text == "https://example.com"
    ));
    assert_eq!(a_tag.attributes[1].name, "title");
    assert_eq!(
        a_tag.attributes[1].value_kind,
        AttributeValueKind::SingleQuoted
    );
    assert_eq!(a_tag.attributes[1].value.as_deref(), Some("hi"));
    assert_eq!(
        slice(trimmed, a_tag.attributes[1].value_range.unwrap()),
        "hi"
    );
    assert_eq!(a_tag.attributes[2].name, "data-id");
    assert_eq!(a_tag.attributes[2].value_kind, AttributeValueKind::Unquoted);
    assert_eq!(a_tag.attributes[2].value.as_deref(), Some("42"));
    assert_eq!(
        slice(trimmed, a_tag.attributes[2].value_range.unwrap()),
        "42"
    );
    assert_eq!(a_tag.attributes[3].name, "hidden");
    assert_eq!(a_tag.attributes[3].value_kind, AttributeValueKind::Empty);
    assert_eq!(a_tag.attributes[3].value, None);
    assert_eq!(a_tag.attributes[3].value_range, None);
    assert!(a_tag.attributes[3].value_nodes.is_empty());

    let br_tag = start_tags[1];
    assert_eq!(br_tag.name, "br");
    assert!(br_tag.self_closing);
    assert_eq!(slice(trimmed, br_tag.range), "<br/>");

    // HTML end tag, comment, and CDATA
    assert!(doc.main_description.iter().any(|n| matches!(
        n,
        DocNode::HtmlEndTag { name, range } if name == "a" && slice(trimmed, *range) == "</a>"
    )));
    assert!(doc.main_description.iter().any(|n| matches!(
        n,
        DocNode::HtmlComment { text, range }
            if text == "<!-- note -->" && slice(trimmed, *range) == "<!-- note -->"
    )));
    assert!(doc.main_description.iter().any(|n| matches!(
        n,
        DocNode::HtmlRaw { text, range }
            if text == "<![CDATA[raw]]>" && slice(trimmed, *range) == "<![CDATA[raw]]>"
    )));

    // Inline tags: {@code}, {@link}, {@snippet}
    let inlines: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::InlineTag(tag) => Some(tag.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(inlines.len(), 3);

    // {@code x + 1}
    assert_eq!(inlines[0].name, "code");
    assert!(inlines[0].closed);
    assert_eq!(slice(trimmed, inlines[0].name_range), "code");
    assert_eq!(slice(trimmed, inlines[0].range), "{@code x + 1}");
    assert!(matches!(
        inlines[0].content.as_slice(),
        [DocNode::Text { text, range }] if text == "x + 1" && slice(trimmed, *range) == "x + 1"
    ));

    // {@link java.base/java.util.List#add(int idx, Object... items) add items}
    assert_eq!(inlines[1].name, "link");
    assert!(inlines[1].closed);
    let link_ref = inlines[1].reference.as_ref().expect("link reference");
    assert_eq!(
        slice(trimmed, link_ref.range),
        "java.base/java.util.List#add(int idx, Object... items)"
    );
    assert_eq!(link_ref.module.as_deref(), Some("java.base"));
    assert_eq!(slice(trimmed, link_ref.module_range.unwrap()), "java.base");
    assert_eq!(link_ref.type_text.as_deref(), Some("java.util.List"));
    assert_eq!(
        slice(trimmed, link_ref.type_range.unwrap()),
        "java.util.List"
    );
    assert_eq!(link_ref.member.as_deref(), Some("add"));
    assert_eq!(slice(trimmed, link_ref.member_range.unwrap()), "add");
    let params = link_ref.params.as_ref().expect("param list");
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].type_text, "int");
    assert_eq!(slice(trimmed, params[0].type_range), "int");
    assert_eq!(params[0].name.as_deref(), Some("idx"));
    assert_eq!(slice(trimmed, params[0].name_range.unwrap()), "idx");
    assert_eq!(slice(trimmed, params[0].range), "int idx");
    assert_eq!(params[1].type_text, "Object...");
    assert_eq!(slice(trimmed, params[1].type_range), "Object...");
    assert_eq!(params[1].name.as_deref(), Some("items"));
    assert_eq!(slice(trimmed, params[1].name_range.unwrap()), "items");
    assert_eq!(slice(trimmed, params[1].range), "Object... items");
    assert!(matches!(
        inlines[1].content.as_slice(),
        [DocNode::Text { text, range }] if text == "add items" && slice(trimmed, *range) == "add items"
    ));

    // {@snippet ...}
    assert_eq!(inlines[2].name, "snippet");
    assert!(inlines[2].closed);
    let snippet = inlines[2].snippet.as_ref().expect("snippet payload");
    assert_eq!(snippet.attributes.len(), 2);
    assert_eq!(snippet.attributes[0].name, "lang");
    assert_eq!(snippet.attributes[0].value.as_deref(), Some("java"));
    assert_eq!(
        slice(trimmed, snippet.attributes[0].value_range.unwrap()),
        "java"
    );
    assert_eq!(snippet.attributes[1].name, "class");
    assert_eq!(snippet.attributes[1].value.as_deref(), Some("Demo"));
    assert!(snippet.body.as_deref().unwrap().contains("int a = 1;"));
    assert!(slice(trimmed, snippet.body_range.unwrap()).contains("int a = 1;"));

    // Block tags
    assert_eq!(doc.block_tags.len(), 7);
    assert_eq!(doc.block_tags[0].name, "param");
    assert_eq!(slice(trimmed, doc.block_tags[0].name_range), "@param");
    assert_eq!(
        slice(trimmed, doc.block_tags[0].content_range),
        "<T> type param"
    );
    assert_eq!(
        slice(trimmed, doc.block_tags[0].range),
        "@param <T> type param"
    );
    assert!(matches!(
        &doc.block_tags[0].kind,
        BlockTagKind::Param { type_parameter: true, param_name, param_range, .. }
            if param_name == "T" && slice(trimmed, *param_range) == "<T>"
    ));

    assert!(matches!(
        &doc.block_tags[1].kind,
        BlockTagKind::Param { type_parameter: false, param_name, param_range, .. }
            if param_name == "x" && slice(trimmed, *param_range) == "x"
    ));

    assert_eq!(doc.block_tags[2].name, "throws");
    assert!(matches!(
        &doc.block_tags[2].kind,
        BlockTagKind::Reference(Some(r)) if r.type_text.as_deref() == Some("java.io.IOException")
    ));

    assert_eq!(doc.block_tags[3].name, "see");
    assert!(matches!(
        doc.block_tags[3].content.as_slice(),
        [DocNode::Text { text, .. }] if text == "\"The Book\""
    ));

    assert_eq!(doc.block_tags[4].name, "serialField");
    assert!(matches!(
        &doc.block_tags[4].kind,
        BlockTagKind::SerialField { field_name, field_type: Some(ft), .. }
            if field_name == "count" && ft.type_text.as_deref() == Some("int")
    ));

    assert_eq!(doc.block_tags[5].name, "spec");
    assert!(matches!(
        &doc.block_tags[5].kind,
        BlockTagKind::Spec { url, url_range }
            if url == "https://example.com/spec"
                && slice(trimmed, *url_range) == "https://example.com/spec"
    ));

    assert_eq!(doc.block_tags[6].name, "deprecated");
    assert_eq!(
        slice(trimmed, doc.block_tags[6].content_range),
        "use replacement"
    );

    // DocTag accessor
    let doc_tags = doc.doc_tags();
    assert_eq!(doc_tags.len(), 7);
    assert_eq!(
        doc_tags[0].0,
        DocTag::Param {
            type_parameter: true,
            name: "T".into(),
        }
    );
    assert_eq!(
        doc_tags[1].0,
        DocTag::Param {
            type_parameter: false,
            name: "x".into(),
        }
    );
    assert_eq!(doc_tags[6].0, DocTag::Deprecated);
    assert_eq!(doc_tags[0].1, doc.block_tags[0].range.start());
}

#[test]
fn html_attribute_value_nodes_retained_while_suppressing_diagnostics() {
    let raw = concat!(
        "/**\n",
        " * <a href=\"{@docRoot}/guide.html?a=1&amp;b=2\" title='x&lt;y' data-ref={@docRoot}/p>\n",
        " * <img src=\"&bad;\" alt=\"{@docRoot extra}\"/>\n",
        " */\n",
    );
    let trimmed = raw.trim_end();
    let doc = parse(trimmed).expect("parse");
    // javac suppresses all diagnostics inside HTML attribute values.
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );

    let tags: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::HtmlStartTag(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(tags.len(), 2);

    // Double-quoted attribute with inline tag, text, entity, text.
    let href = &tags[0].attributes[0];
    assert_eq!(href.name, "href");
    assert_eq!(href.value_kind, AttributeValueKind::DoubleQuoted);
    assert_eq!(href.value_nodes.len(), 4);
    assert!(matches!(
        &href.value_nodes[0],
        DocNode::InlineTag(t) if t.name == "docRoot" && t.closed && slice(trimmed, t.range) == "{@docRoot}"
    ));
    assert!(matches!(
        &href.value_nodes[1],
        DocNode::Text { text, range } if text == "/guide.html?a=1" && slice(trimmed, *range) == "/guide.html?a=1"
    ));
    assert!(matches!(
        &href.value_nodes[2],
        DocNode::Entity { name, range } if name == "amp" && slice(trimmed, *range) == "&amp;"
    ));
    assert!(matches!(
        &href.value_nodes[3],
        DocNode::Text { text, range } if text == "b=2" && slice(trimmed, *range) == "b=2"
    ));

    // Single-quoted attribute with entity.
    let title = &tags[0].attributes[1];
    assert_eq!(title.value_kind, AttributeValueKind::SingleQuoted);
    assert_eq!(title.value_nodes.len(), 3);
    assert!(matches!(
        &title.value_nodes[1],
        DocNode::Entity { name, range } if name == "lt" && slice(trimmed, *range) == "&lt;"
    ));

    // Unquoted attribute with inline tag.
    let data_ref = &tags[0].attributes[2];
    assert_eq!(data_ref.value_kind, AttributeValueKind::Unquoted);
    assert_eq!(data_ref.value_nodes.len(), 2);
    assert!(matches!(
        &data_ref.value_nodes[0],
        DocNode::InlineTag(t) if t.name == "docRoot"
    ));
    assert!(matches!(
        &data_ref.value_nodes[1],
        DocNode::Text { text, .. } if text == "/p"
    ));

    // Malformed entity and malformed inline tag inside attributes yield
    // recovered erroneous value nodes and zero diagnostics.
    let src = &tags[1].attributes[0];
    assert_eq!(src.value.as_deref(), Some("&bad;"));
    assert!(matches!(
        src.value_nodes.as_slice(),
        [DocNode::Entity { name, .. }] if name == "bad"
    ));
    let alt = &tags[1].attributes[1];
    assert!(matches!(
        alt.value_nodes.as_slice(),
        [DocNode::Erroneous { range }] if slice(trimmed, *range) == "{@docRoot extra}"
    ));

    // An invalid entity syntax (`&` with no name) inside an attribute also
    // suppresses diagnostics and records an erroneous value node.
    let bad_ent = parse("/** <a href=\"a & b\">x</a> */").expect("parse");
    assert!(bad_ent.problems.is_empty());
    let a = match &bad_ent.main_description[0] {
        DocNode::HtmlStartTag(t) => t,
        other => panic!("expected start tag, got {other:?}"),
    };
    assert!(
        a.attributes[0]
            .value_nodes
            .iter()
            .any(|n| matches!(n, DocNode::Erroneous { .. }))
    );
}

#[test]
fn snippet_empty_multiline_and_external_forms() {
    let raw = concat!(
        "/**\n",
        " * {@snippet :\n",
        " * }\n",
        " * {@snippet lang=java :\n",
        " *   int x = 1;\n",
        " *   int y = 2;\n",
        " * }\n",
        " * {@snippet class=\"ExternalDemo\" region='main'}\n",
        " */\n",
    );
    let trimmed = raw.trim_end();
    let doc = parse(trimmed).expect("parse");
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );

    let snippets: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::InlineTag(t) => t.snippet.as_ref(),
            _ => None,
        })
        .collect();
    assert_eq!(snippets.len(), 3);

    // Empty inline body: Some("") with a valid empty body_range at the body offset.
    assert_eq!(snippets[0].body.as_deref(), Some(" "));
    let empty_body_raw = "/** {@snippet :\n} */";
    let empty_doc = parse(empty_body_raw).expect("parse");
    assert!(empty_doc.problems.is_empty());
    let empty_snip = match &empty_doc.main_description[0] {
        DocNode::InlineTag(t) => t.snippet.as_ref().expect("snippet"),
        other => panic!("expected inline tag, got {other:?}"),
    };
    assert_eq!(empty_snip.body.as_deref(), Some(""));
    let empty_range = empty_snip
        .body_range
        .expect("empty body must have body_range");
    assert!(empty_range.is_empty());
    assert_eq!(
        usize::from(empty_range.start()),
        empty_body_raw.find('}').unwrap()
    );

    // Nonempty multiline body
    assert_eq!(snippets[1].attributes[0].name, "lang");
    assert_eq!(snippets[1].attributes[0].value.as_deref(), Some("java"));
    let multi_body = snippets[1].body.as_deref().unwrap();
    assert!(multi_body.contains("int x = 1;"));
    assert!(multi_body.contains("int y = 2;"));
    let multi_slice = slice(trimmed, snippets[1].body_range.unwrap());
    assert!(multi_slice.contains("int x = 1;"));
    assert!(multi_slice.contains("int y = 2;"));

    // External snippet: no body and no body_range
    assert_eq!(snippets[2].attributes.len(), 2);
    assert_eq!(snippets[2].body, None);
    assert_eq!(snippets[2].body_range, None);
}

#[test]
fn reference_parameter_type_and_name_ranges() {
    let raw = concat!(
        "/**\n",
        " * {@link Foo#m(int, String[] arr, java.util.Map<String, Integer> map,\n",
        " *   Object... rest)}\n",
        " */\n",
    );
    let trimmed = raw.trim_end();
    let doc = parse(trimmed).expect("parse");
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );

    let Some(r) = doc.main_description.iter().find_map(|n| match n {
        DocNode::InlineTag(t) => t.reference.as_deref(),
        _ => None,
    }) else {
        panic!("expected link reference");
    };
    let params = r.params.as_ref().expect("params");
    assert_eq!(params.len(), 4);

    // Unnamed primitive
    assert_eq!(params[0].type_text, "int");
    assert_eq!(slice(trimmed, params[0].type_range), "int");
    assert_eq!(params[0].name, None);
    assert_eq!(params[0].name_range, None);
    assert_eq!(slice(trimmed, params[0].range), "int");

    // Named array
    assert_eq!(params[1].type_text, "String[]");
    assert_eq!(slice(trimmed, params[1].type_range), "String[]");
    assert_eq!(params[1].name.as_deref(), Some("arr"));
    assert_eq!(slice(trimmed, params[1].name_range.unwrap()), "arr");
    assert_eq!(slice(trimmed, params[1].range), "String[] arr");

    // Named generic
    assert_eq!(params[2].type_text, "java.util.Map<String, Integer>");
    assert_eq!(
        slice(trimmed, params[2].type_range),
        "java.util.Map<String, Integer>"
    );
    assert_eq!(params[2].name.as_deref(), Some("map"));
    assert_eq!(slice(trimmed, params[2].name_range.unwrap()), "map");
    assert_eq!(
        slice(trimmed, params[2].range),
        "java.util.Map<String, Integer> map"
    );

    // Named varargs on next line
    assert_eq!(params[3].type_text, "Object...");
    assert_eq!(slice(trimmed, params[3].type_range), "Object...");
    assert_eq!(params[3].name.as_deref(), Some("rest"));
    assert_eq!(slice(trimmed, params[3].name_range.unwrap()), "rest");
    assert_eq!(slice(trimmed, params[3].range), "Object... rest");
}

#[test]
fn markdown_comment_builds_tree_with_code_spans_blocks_and_ranges() {
    let source = concat!(
        "/// Intro with `{@code literal}` and {@link Object}.\n",
        "///\n",
        "/// ```java\n",
        "/// {@link NotParsed}\n",
        "/// ```\n",
        "///\n",
        "///     {@code line1}\n",
        "///     {@code line2}\n",
        "///\n",
        "/// Nested {@return the {@code result}}.\n",
        "/// @param x the input\n",
        "/// @return the output\n",
        "class Demo {}\n",
    );
    let root = SyntaxNode::new_root(parse_java(source, ParseMode::Full).green().clone());
    let class_decl = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class decl");
    let attached = attached_comment(&class_decl).expect("attached markdown comment");
    let base = attached.first_token().text_range().start();
    let doc = match &attached {
        vlie_documentation_comment::AttachedComment::Markdown { first, rest } => {
            assert_eq!(first, attached.first_token());
            assert!(!rest.is_empty());
            attached.parse().expect("markdown parse")
        }
        vlie_documentation_comment::AttachedComment::Block(_) => {
            panic!("expected markdown comment")
        }
    };
    assert!(
        doc.problems.is_empty(),
        "unexpected problems: {:?}",
        doc.problems
    );
    assert!(doc.has_main_description());

    let slice_abs = |range: TextRange| slice(source, range + base);

    let code_nodes: Vec<(MarkdownCodeKind, &str, &str)> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::MarkdownCode { kind, text, range } => {
                assert_eq!(n.range(), *range);
                Some((*kind, text.as_str(), slice_abs(*range)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(code_nodes.len(), 4);
    assert_eq!(code_nodes[0].0, MarkdownCodeKind::Span);
    assert_eq!(code_nodes[0].1, "`{@code literal}`");
    assert_eq!(code_nodes[0].2, "`{@code literal}`");

    assert_eq!(code_nodes[1].0, MarkdownCodeKind::FencedBlock);
    assert!(code_nodes[1].1.contains("{@link NotParsed}"));
    assert!(code_nodes[1].2.starts_with("```java"));
    assert!(code_nodes[1].2.ends_with("```"));

    assert_eq!(code_nodes[2].0, MarkdownCodeKind::IndentedBlock);
    assert_eq!(code_nodes[2].1, "{@code line1}");
    assert_eq!(code_nodes[2].2, "{@code line1}");

    assert_eq!(code_nodes[3].0, MarkdownCodeKind::IndentedBlock);
    assert_eq!(code_nodes[3].1, "{@code line2}");
    assert_eq!(code_nodes[3].2, "{@code line2}");

    // Nested inline tag `{@return the {@code result}}`
    let inlines: Vec<_> = doc
        .main_description
        .iter()
        .filter_map(|n| match n {
            DocNode::InlineTag(tag) => Some(tag.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(inlines.len(), 2);
    assert_eq!(inlines[0].name, "link");
    assert_eq!(slice_abs(inlines[0].range), "{@link Object}");
    assert_eq!(inlines[1].name, "return");
    assert!(inlines[1].closed);
    assert_eq!(slice_abs(inlines[1].range), "{@return the {@code result}}");
    assert!(inlines[1].content.iter().any(|n| matches!(
        n,
        DocNode::InlineTag(inner) if inner.name == "code" && slice_abs(inner.range) == "{@code result}"
    )));

    assert_eq!(doc.block_tags.len(), 2);
    assert_eq!(doc.block_tags[0].name, "param");
    assert_eq!(slice_abs(doc.block_tags[0].name_range), "@param");
    assert_eq!(slice_abs(doc.block_tags[0].content_range), "x the input");
    assert_eq!(doc.block_tags[1].name, "return");
    assert_eq!(slice_abs(doc.block_tags[1].name_range), "@return");
    assert_eq!(slice_abs(doc.block_tags[1].content_range), "the output");

    // Malformed Markdown inline tag and unclosed code span
    let bad_md_src = "/// `unclosed {@code bad\nclass B {}\n";
    let bad_root = SyntaxNode::new_root(parse_java(bad_md_src, ParseMode::Full).green().clone());
    let b_decl = bad_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .expect("class B");
    let b_attached = attached_comment(&b_decl).expect("attached");
    let b_doc = b_attached.parse().expect("parse");
    assert_eq!(b_doc.problems.len(), 1);
    assert_eq!(
        b_doc.problems[0].kind,
        DiagnosticKind::DocUnterminatedInlineTag
    );
    assert!(b_doc.main_description.iter().any(
        |n| matches!(n, DocNode::Erroneous { range } if slice(bad_md_src, *range) == "{@code bad")
    ));
}

mod recovery;

#[test]
fn attribute_escape_retains_text_after_escape() {
    let doc = parse(r#"/** <a title="a {@@ b"> */"#).unwrap();
    let [DocNode::HtmlStartTag(tag)] = doc.main_description.as_slice() else {
        panic!("{:?}", doc.main_description);
    };
    let nodes = &tag.attributes[0].value_nodes;
    assert!(
        nodes
            .iter()
            .any(|node| matches!(node, DocNode::Text { text, .. } if text.contains(" b"))),
        "{nodes:?}"
    );
}

#[test]
fn html_raw_and_attribute_boundaries_preserve_exact_text() {
    for raw in ["<!doctype html>", "<!-- a-b -- c --->", "<![CDATA[a]b]]>"] {
        let source = format!("/** {raw} */");
        let doc = parse(&source).unwrap();
        assert!(doc.problems.is_empty(), "{raw}: {:?}", doc.problems);
        assert_eq!(slice(&source, doc.main_description[0].range()), raw);
    }
    let doc = parse("/** <!DOCTYPE html */").unwrap();
    assert_eq!(doc.problems[0].kind, DiagnosticKind::DocMalformedHtml);
    let source = r#"/** <a one="" two='' three= > */"#;
    let doc = parse(source).unwrap();
    let [DocNode::HtmlStartTag(tag)] = doc.main_description.as_slice() else {
        panic!("{:?}", doc.main_description);
    };
    assert_eq!(tag.attributes.len(), 3);
    for (attribute, kind) in tag.attributes.iter().zip([
        AttributeValueKind::DoubleQuoted,
        AttributeValueKind::SingleQuoted,
        AttributeValueKind::Unquoted,
    ]) {
        assert_eq!(attribute.value_kind, kind);
        assert_eq!(attribute.value.as_deref(), Some(""));
        assert!(attribute.value_nodes.is_empty());
        assert!(attribute.value_range.unwrap().is_empty());
    }
}

#[test]
fn single_markdown_line_starts_a_comment() {
    let source = "/// first\n/// second\n\n/// third\nclass Demo {}";
    let root = SyntaxNode::new_root(parse_java(source, ParseMode::Full).green().clone());
    let lines: Vec<_> = root
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(vlie_documentation_comment::is_markdown_line)
        .collect();
    assert_eq!(lines.len(), 3);
    let single = vlie_documentation_comment::comment_starting_at(&lines[2]).unwrap();
    assert_eq!(single.first_token(), &lines[2]);
    assert!(single.parse().is_some());
}
